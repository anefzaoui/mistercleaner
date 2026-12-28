//! One running copy (#41), as Mister Download Manager's: a second launch hands its command line
//! (`/show <section>`, `/exit`, or nothing) to the running copy over mcl-ipc's channel and ends;
//! the running copy takes it at its next frame. `/show` selects the section and brings the window
//! forward; a plain second launch brings it forward only; `/exit` closes it.
//!
//! The copy that runs may not be the one that was started. Another version is said in its window
//! ([`other_version`], #270). A launch says it itself, in a message box, where that window can't
//! ([`Unsaid`]): it is in another Windows session (#178), or older than all this.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::nav;

/// How long a launch that lost the race to be the running copy keeps handing its command over
/// (the winner opens its channel within it), or waits for a copy that is ending to let go of the
/// lock. Longer than the slowest end (a disk that holds its writes): a launch that gave up before
/// it would leave the person with no window at all.
const HANDOVER_WAIT: Duration = Duration::from_secs(35);

/// Between two attempts.
const RETRY: Duration = Duration::from_millis(100);

/// What this launch is.
pub enum Claim {
    /// Another copy runs and was handed this launch's command (or `/exit` found none running):
    /// this launch ends.
    Ends,
    /// This copy is the running one.
    Runs(Instance),
}

/// The running copy: it holds the lock on `instance.lock` for as long as it lives.
pub struct Instance {
    /// None when there is no lock to take (no data folder, or the lock file can't be made): no
    /// channel either, the app runs on its own ([`Instance::alone`] says why).
    lock: Option<std::fs::File>,
    /// Why there is no lock, for the log (it starts after this).
    alone: Option<String>,
    /// There is none because this copy may not write in the data folder.
    denied: bool,
    /// This launch's own command (`/show <section>` or `--section`: where the window opens).
    cmd: Option<mcl_ipc::Command>,
}

/// Become the running copy, or hand this launch's command line to the one that runs.
pub fn claim() -> Claim {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = mcl_ipc::parse_args(&args);
    // Every attempt carries one id: the running copy takes the command once, however many
    // attempts reach it.
    let handover = mcl_ipc::Handover::new(cmd.clone().unwrap_or_default());
    let exit = cmd.as_ref().is_some_and(|c| c.exit);
    let unsaid = std::cell::Cell::new(None);
    let send = || {
        let taken = handover.send()?;
        if !exit {
            unsaid.set(Unsaid::after(&taken, own_session(), session_of));
        }
        // This launch's message is to be in front, not the window.
        if unsaid.get().is_some() {
            return Ok(());
        }
        // The copy that took it may come forward: this launch, just started by the user, passes
        // its right to the foreground on to it, so Windows lets its window come forward with no
        // trick. Only now, to the process that answered: ipc.json alone may be an old one.
        #[cfg(windows)]
        if foreground_allowed()
            && let Some(pid) = taken.pid
        {
            crate::win32::allow_foreground(pid);
        }
        #[cfg(not(windows))]
        let _ = taken;
        Ok(())
    };
    match settle(exit, send, mcl_ipc::instance_lock, HANDOVER_WAIT) {
        Settled::Ends => {
            if let Some(unsaid) = unsaid.get() {
                crate::say(&unsaid.words());
            }
            Claim::Ends
        }
        Settled::Elsewhere => {
            crate::startup::launch_gave_up("the copy that runs is in another Windows session");
            crate::say(&Unsaid::OtherSession.words());
            Claim::Ends
        }
        Settled::GaveUp(why) => {
            crate::startup::launch_gave_up(&why);
            Claim::Ends
        }
        Settled::Runs(lock) => {
            #[cfg(windows)]
            crate::win32::mark_running();
            Claim::Runs(Instance {
                lock: Some(lock),
                alone: None,
                denied: false,
                cmd,
            })
        }
        Settled::Alone(why) => Claim::Runs(Instance {
            lock: None,
            alone: Some(why.to_string()),
            denied: matches!(why, mcl_ipc::LockError::Denied(_)),
            cmd,
        }),
    }
}

/// What only the launch can tell the person of the copy that runs: that copy's window doesn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsaid {
    /// It is in another Windows session: its window isn't on this desktop.
    OtherSession,
    /// It is older than the notice of its window ([`other_version`]).
    Older,
    /// The same, and Windows doesn't say in which session it is.
    OlderSomewhere,
}

impl Unsaid {
    /// After a copy took the command: `ours` is this launch's session, `session_of` finds a
    /// process's. A copy that says its version in `ipc.json` tells the rest itself: it takes no
    /// command from another session.
    fn after(
        taken: &mcl_ipc::Taken,
        ours: Option<u32>,
        session_of: impl FnOnce(u32) -> Option<u32>,
    ) -> Option<Unsaid> {
        if taken.program.is_some() {
            return None;
        }
        let theirs = taken.pid.and_then(session_of);
        Some(match (ours, theirs) {
            (Some(ours), Some(theirs)) if ours == theirs => Unsaid::Older,
            (Some(_), Some(_)) => Unsaid::OtherSession,
            _ => Unsaid::OlderSomewhere,
        })
    }

    fn words(self) -> String {
        let this = shown(&mcl_ipc::Program::this()).unwrap_or_default();
        match self {
            Unsaid::OtherSession => {
                "Mister Cleaner is already open in another Windows session on this PC, for example \
                 over Remote Desktop, or where someone else is signed in.\n\n\
                 Only one can be open at a time, as both would keep the same options. Close it \
                 there, then start it again here."
                    .to_owned()
            }
            Unsaid::Older => format!(
                "An older version of Mister Cleaner is already open, and only one can be open at a \
                 time. The window you see is the older one's, not this version's ({this}).\n\n\
                 Close it, then start this version again."
            ),
            Unsaid::OlderSomewhere => format!(
                "An older version of Mister Cleaner is already open, perhaps in another Windows \
                 session on this PC, and only one can be open at a time. A window you see now is not \
                 this version's ({this}).\n\n\
                 Close the older one, then start this version again."
            ),
        }
    }
}

/// This process's Windows session, when Windows says.
fn own_session() -> Option<u32> {
    #[cfg(windows)]
    return crate::win32::session::own();
    #[cfg(not(windows))]
    None
}

/// The Windows session of the process `pid`.
fn session_of(pid: u32) -> Option<u32> {
    #[cfg(windows)]
    return crate::win32::session::of(pid);
    #[cfg(not(windows))]
    {
        let _ = pid;
        None
    }
}

/// `program` as people read it, "0.2.0 (64-bit)"; none when it isn't a version of ours (it comes
/// from another program).
fn shown(program: &mcl_ipc::Program) -> Option<String> {
    let version = mcl_version::Version::parse(&program.version).ok()?;
    matches!(program.bits, 32 | 64).then(|| format!("{version} ({}-bit)", program.bits))
}

/// What the window says when the program `from` was started while this one is open (#270); nothing
/// when it is the same. None: one that doesn't say what it is, so older than this.
pub fn other_version(from: Option<&mcl_ipc::Program>) -> Option<String> {
    let this = mcl_ipc::Program::this();
    if from == Some(&this) {
        return None;
    }
    let started = match from.map(shown) {
        None => "An older version of Mister Cleaner was started".to_owned(),
        Some(None) => "Another version of Mister Cleaner was started".to_owned(),
        Some(Some(other)) => format!("Another version of Mister Cleaner was started: {other}"),
    };
    Some(format!(
        "{started}. This window is {}, and only one can be open at a time. To use the other one, close \
         this window first, then start it again.",
        shown(&this).unwrap_or_default()
    ))
}

/// What [`settle`] found.
#[derive(Debug)]
enum Settled<L> {
    /// The command was handed over, or `/exit` found no copy running.
    Ends,
    /// The copy that runs is in another Windows session, and didn't take the command.
    Elsewhere,
    /// A copy holds the lock but didn't take the command in time (in words, why): this launch
    /// ends without it.
    GaveUp(String),
    /// This launch holds the lock: it is the running copy.
    Runs(L),
    /// There is no lock to take (why): this launch runs on its own.
    Alone(mcl_ipc::LockError),
}

/// Hand the command over (`send`) or take the lock (`lock`), whichever comes first, trying again
/// until `wait` passes:
///
/// - the command taken: this launch ends;
/// - the copy that runs is in another session: this launch ends at once, and says so;
/// - the lock taken: no copy runs (or the one that did has ended), and this launch is the
///   running copy, unless it is an `/exit`, which ends (nothing to close);
/// - the lock held: a copy is starting (its channel not open yet) or ending (it answers `gone`
///   while it lets go of the lock): tried again;
/// - no lock to take: this launch runs on its own at once. With no data folder, or a lock file
///   nobody can make, no other copy can hold it either; in a folder this copy may not write in,
///   one that may can hold it unseen, so this copy saves nothing;
/// - still held when `wait` has passed: the copy that holds it doesn't take commands (hung, or
///   not Mister Cleaner's channel): this launch gives up, saying why.
fn settle<L>(
    exit: bool,
    mut send: impl FnMut() -> Result<(), mcl_ipc::SendError>,
    mut lock: impl FnMut() -> Result<L, mcl_ipc::LockError>,
    wait: Duration,
) -> Settled<L> {
    let start = Instant::now();
    loop {
        let answer = match send() {
            Ok(()) => return Settled::Ends,
            Err(mcl_ipc::SendError::OtherSession) => return Settled::Elsewhere,
            Err(e) => e,
        };
        match lock() {
            Ok(_) if exit => return Settled::Ends,
            Ok(lock) => return Settled::Runs(lock),
            Err(mcl_ipc::LockError::Held) => {}
            Err(_) if exit => return Settled::Ends,
            Err(why) => return Settled::Alone(why),
        }
        if start.elapsed() >= wait {
            return Settled::GaveUp(format!(
                "another copy holds the lock but didn't take this launch's command in {} s (its \
                 channel's last answer: {answer})",
                wait.as_secs_f32()
            ));
        }
        std::thread::sleep(RETRY);
    }
}

impl Instance {
    /// Why this copy runs without single instance, if it does (for the log).
    pub fn alone(&self) -> Option<&str> {
        self.alone.as_deref()
    }

    /// Whether that is because this copy may not write in the data folder.
    pub fn denied(&self) -> bool {
        self.denied
    }

    /// The section this launch asked for (`/show <section>`, `--section <section>`), if known.
    pub fn start(&self) -> Option<(nav::Section, Option<String>)> {
        nav::target(self.cmd.as_ref()?.show.as_deref()?)
    }

    /// The command channel, opened before the window: what comes before the first frame waits in
    /// it. The window is woken for each command once it exists ([`Inbox::window_is`]). Without a
    /// channel the app still works; second launches just can't reach it.
    pub fn serve(&self) -> Inbox {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx: Arc<OnceLock<egui::Context>> = Arc::default();
        let mut gate = None;
        if self.lock.is_some() {
            let window = ctx.clone();
            let wake = move || {
                if let Some(ctx) = window.get() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            };
            match mcl_ipc::serve(tx, wake) {
                Ok(g) => gate = Some(g),
                Err(e) => tracing::warn!(
                    "command channel not opened ({e}): second launches can't reach it"
                ),
            }
        }
        Inbox { rx, gate, ctx }
    }
}

/// The commands second launches handed over, for the window.
pub struct Inbox {
    rx: Receiver<mcl_ipc::Incoming>,
    /// Closed as the window closes: a command sent then is answered `gone`, and its launch waits
    /// for the lock to start a new copy. None without a channel.
    gate: Option<mcl_ipc::Gate>,
    ctx: Arc<OnceLock<egui::Context>>,
}

impl Inbox {
    /// The window exists: each command from now on wakes it.
    pub fn window_is(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
    }

    /// The next command handed over, if any.
    fn next(&self) -> Option<mcl_ipc::Incoming> {
        self.rx.try_recv().ok()
    }

    /// The next command handed over, waited for up to `wait` (all of it when there is no channel
    /// to hear from): for the message shown when there is no window (nowindow.rs).
    pub fn wait(&self, wait: Duration) -> Option<mcl_ipc::Incoming> {
        use std::sync::mpsc::RecvTimeoutError;
        match self.rx.recv_timeout(wait) {
            Ok(inc) => Some(inc),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(wait);
                None
            }
        }
    }

    /// An inbox with no channel behind it, and the end commands are put in by.
    #[cfg(test)]
    pub fn fake() -> (std::sync::mpsc::Sender<mcl_ipc::Incoming>, Inbox) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (gate, ctx) = (None, Arc::default());
        (tx, Inbox { rx, gate, ctx })
    }

    /// No more commands from now on: the window is closing. Once this returns, the commands
    /// already handed over are all in the inbox.
    pub fn close(&self) {
        if let Some(gate) = &self.gate {
            gate.close();
        }
    }

    /// Commands again: the window stays open after all.
    pub fn open(&self) {
        if let Some(gate) = &self.gate {
            gate.open();
        }
    }
}

/// Whether the window may take the foreground for a second launch: always, except in a test
/// copy run with `MCL_NO_FOREGROUND=1` (read in debug builds and with the `dev` feature only),
/// whose hand-overs must not take the focus from the person at the computer.
pub fn foreground_allowed() -> bool {
    let test_switch = cfg!(any(debug_assertions, feature = "dev"))
        && std::env::var_os("MCL_NO_FOREGROUND").is_some_and(|v| v == "1");
    !test_switch
}

/// How long the window keeps trying to come forward for a second launch: the launch passes its
/// right to the foreground on once its command was taken, which may be just after the window
/// first tries.
pub const FORWARD_TRIES: Duration = Duration::from_secs(1);

/// The main window with the commands second launches hand over: drained at each frame, before
/// the window is drawn. Everything else is the window's own ([`crate::app::App`]).
pub struct Shell {
    app: crate::app::App,
    inbox: Inbox,
    /// Until when the window tries to come forward, after a second launch asked.
    forward_until: Option<Instant>,
}

impl Shell {
    pub fn new(app: crate::app::App, inbox: Inbox) -> Shell {
        Shell {
            app,
            inbox,
            forward_until: None,
        }
    }

    /// The commands handed over since the last frame, then the window closing (the user's or a
    /// second launch's `/exit`): the channel is closed first, so no command is taken any more
    /// (they are answered `gone`, and their launch starts a new copy once this one has let go of
    /// the lock), then what came before is taken. A launch that wants the window, whose command
    /// came as the window was closing, keeps it open (it was told its command was taken), and the
    /// channel opens again.
    fn take_all(&mut self, ctx: &egui::Context) {
        let mut wanted = false;
        while let Some(inc) = self.inbox.next() {
            wanted |= self.take(inc, ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.inbox.close();
            while let Some(inc) = self.inbox.next() {
                wanted |= self.take(inc, ctx);
            }
            if wanted {
                tracing::info!("a second launch came as the window was closing: it stays open");
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.inbox.open();
            }
        }
    }

    /// One command; whether it wants the window (anything but `/exit`).
    fn take(&mut self, inc: mcl_ipc::Incoming, ctx: &egui::Context) -> bool {
        let cmd = inc.cmd;
        if cmd.exit {
            // The settings are saved as the window closes (App::on_exit), before the lock goes.
            tracing::info!("a second launch asked to exit: closing");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return false;
        }
        match cmd.show.as_deref() {
            Some(asked) => match nav::target(asked) {
                Some((section, page)) => {
                    tracing::info!("a second launch asked for {asked}: shown");
                    self.app.select(section, page.as_deref());
                }
                None => tracing::warn!(
                    "a second launch asked for an unknown section ({:?}): the window comes \
                     forward only",
                    asked.chars().take(40).collect::<String>()
                ),
            },
            None => tracing::info!("a second launch: the window comes forward"),
        }
        if let Some(text) = other_version(inc.from.as_ref()) {
            self.app.say_other_version(text);
        }
        if foreground_allowed() {
            self.forward_until = Some(Instant::now() + FORWARD_TRIES);
        } else {
            tracing::info!("coming forward left out (MCL_NO_FOREGROUND, a test copy)");
        }
        true
    }

    /// The window brought forward, tried at each frame until Windows lets it (the second
    /// launch's right arrives) or [`FORWARD_TRIES`] passes; then its taskbar button flashes.
    fn come_forward(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let Some(until) = self.forward_until else {
            return;
        };
        #[cfg(windows)]
        {
            if crate::win32::come_forward(frame) {
                self.forward_until = None;
            } else if Instant::now() >= until {
                self.forward_until = None;
                tracing::info!(
                    "Windows kept the window in the background: its taskbar button flashes"
                );
                crate::win32::flash(frame);
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (until, ctx, frame);
            self.forward_until = None;
        }
    }
}

impl eframe::App for Shell {
    // Each part of a frame is timed for the freeze watchdog (crash.rs).
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        crate::crash::logic_begin();
        self.take_all(ctx);
        self.come_forward(ctx, frame);
        self.app.logic(ctx, frame);
        #[cfg(windows)]
        crate::crash::test_tick(ctx);
        #[cfg(windows)]
        crate::crash::logic_end();
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(windows)]
        crate::crash::frame_begin();
        self.app.ui(ui, frame);
        #[cfg(windows)]
        crate::crash::frame_end();
    }

    // The rest is the window's, as it says.

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.app.save(storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.inbox.close();
        self.app.on_exit(gl);
    }

    fn auto_save_interval(&self) -> Duration {
        self.app.auto_save_interval()
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }

    fn persist_egui_memory(&self) -> bool {
        self.app.persist_egui_memory()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.app.raw_input_hook(ctx, raw_input);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_ipc::{LockError, SendError};
    use std::cell::Cell;

    /// Longer than any of these tries takes on a busy machine.
    const WAIT: Duration = Duration::from_secs(60);

    fn not_running() -> Result<(), SendError> {
        Err(SendError::NotRunning("refused".into()))
    }

    /// A copy that runs without the lock may not be the only one: it opens no settings, shows the
    /// defaults, and says that nothing is kept.
    #[test]
    fn a_copy_without_the_lock_opens_no_settings() {
        let alone = Instance {
            lock: None,
            alone: Some("x can't be opened".into()),
            denied: false,
            cmd: None,
        };
        let mut prefs = crate::prefs::Prefs::open(&alone);
        assert_eq!(prefs.kept(), crate::prefs::Kept::No);
        assert_eq!((prefs.theme(), prefs.section(false)), (None, None));
        assert!(prefs.bar.waiting()[0].text.contains("aren't kept"));
    }

    /// No lock to take (a file where the data folder should be): this launch runs on its own at
    /// once, saying why, and never waits for a copy that isn't there. `/exit` just ends.
    #[test]
    fn no_lock_to_take_runs_alone_at_once() {
        let tries = Cell::new(0);
        let failed = || {
            tries.set(tries.get() + 1);
            Err::<(), _>(LockError::Failed("x can't be opened".into()))
        };
        match settle(false, not_running, failed, WAIT) {
            Settled::Alone(why) => assert_eq!(why.to_string(), "x can't be opened"),
            other => panic!("{other:?}"),
        }
        assert_eq!(tries.get(), 1, "at once: it never tried again");
        assert!(matches!(
            settle(true, not_running, failed, WAIT),
            Settled::Ends
        ));
        assert_eq!(tries.get(), 2);
        let denied = || {
            tries.set(tries.get() + 1);
            Err::<(), _>(LockError::Denied("not yours".into()))
        };
        assert!(matches!(
            settle(false, not_running, denied, WAIT),
            Settled::Alone(LockError::Denied(_))
        ));
        assert_eq!(tries.get(), 3, "at once: it never tried again");
        assert!(matches!(
            settle(true, not_running, denied, WAIT),
            Settled::Ends
        ));
        assert_eq!(tries.get(), 4);
    }

    /// The lock free: this launch is the running copy; `/exit` finds nothing to close.
    #[test]
    fn a_free_lock_makes_the_running_copy() {
        assert!(matches!(
            settle(false, not_running, || Ok(7), WAIT),
            Settled::Runs(7)
        ));
        assert!(matches!(
            settle(true, not_running, || Ok(7), WAIT),
            Settled::Ends
        ));
    }

    /// A copy that is starting: the lock held, its channel not open yet; the command goes once
    /// it is.
    #[test]
    fn a_starting_copy_is_handed_the_command_once_it_listens() {
        let tries = Cell::new(0);
        let send = || {
            tries.set(tries.get() + 1);
            if tries.get() < 4 {
                not_running()
            } else {
                Ok(())
            }
        };
        let held = || Err::<(), _>(LockError::Held);
        assert!(matches!(settle(false, send, held, WAIT), Settled::Ends));
        assert_eq!(tries.get(), 4);
    }

    /// A copy that is ending (its window closed, the user starting it again at once): it answers
    /// `gone` while it still holds the lock; this launch waits for the lock and becomes the
    /// running copy, never left with none.
    #[test]
    fn a_copy_that_is_ending_leaves_the_lock_to_the_next() {
        let tries = Cell::new(0);
        let gone = || Err(SendError::Refused("gone".into()));
        let lock = || {
            tries.set(tries.get() + 1);
            if tries.get() < 5 {
                Err(LockError::Held)
            } else {
                Ok("lock")
            }
        };
        assert!(matches!(
            settle(false, gone, lock, WAIT),
            Settled::Runs("lock")
        ));
        assert_eq!(tries.get(), 5);
    }

    /// Its end is over before the next one gives up, however slow the disk (#352): the settings
    /// and a change at work while the window closes, the crash monitor's answer to the goodbye and
    /// the settings again once it is gone, then the log's last lines.
    #[test]
    fn a_new_start_waits_longer_than_the_slowest_end() {
        let end = mcl_settings::CLOSING
            + crate::app::OWN_CHANGES_AT_THE_END
            + mcl_crash::loopback::PING_WITHIN
            + crate::prefs::AFTER_THE_WINDOW
            + crate::startup::LOG_AT_THE_END;
        let spare = Duration::from_secs(2);
        assert!(HANDOVER_WAIT >= end + spare, "{HANDOVER_WAIT:?}, {end:?}");
    }

    /// `/exit` to a copy that quits before its answer is out (#98): no answer while it still
    /// holds the lock, then nothing at its port. The launch ends once the lock is free, and
    /// doesn't report the command as not taken.
    #[test]
    fn an_exit_whose_answer_is_lost_ends_once_the_copy_has() {
        let tries = Cell::new(0);
        let send = || {
            tries.set(tries.get() + 1);
            if tries.get() == 1 {
                Err(SendError::Refused("no answer".into()))
            } else {
                not_running()
            }
        };
        let lock = || {
            if tries.get() < 3 {
                Err(LockError::Held)
            } else {
                Ok("lock")
            }
        };
        assert!(matches!(settle(true, send, lock, WAIT), Settled::Ends));
        assert_eq!(tries.get(), 3);
    }

    /// The copy that runs is in another session (#178): told at once, neither tried again nor a
    /// second copy beside it.
    #[test]
    fn a_copy_in_another_session_ends_the_launch_at_once() {
        let tries = Cell::new(0);
        let send = || {
            tries.set(tries.get() + 1);
            Err(SendError::OtherSession)
        };
        let lock = || -> Result<(), LockError> { panic!("the lock isn't asked for") };
        assert!(matches!(
            settle(false, send, lock, WAIT),
            Settled::Elsewhere
        ));
        assert_eq!(tries.get(), 1);
    }

    fn program(version: &str, bits: u32) -> mcl_ipc::Program {
        mcl_ipc::Program {
            version: version.into(),
            bits,
        }
    }

    /// The window names both versions (#270); the 32-bit and the 64-bit program of one version are
    /// two; the same program says nothing, and what isn't a version isn't shown.
    #[test]
    fn another_version_is_named_beside_this_one() {
        let this = mcl_ipc::Program::this();
        assert_eq!(other_version(Some(&this)), None);
        let own = format!("{} ({}-bit)", mcl_version::VERSION, usize::BITS);
        let says = |from: Option<&mcl_ipc::Program>| {
            let text = other_version(from).expect("another one");
            assert!(text.contains(&format!("This window is {own}")), "{text}");
            text
        };
        let text = says(Some(&program("9.8.7", 64)));
        assert!(text.contains("started: 9.8.7 (64-bit)."), "{text}");
        let twin = program(&this.version, 96 - this.bits);
        let text = says(Some(&twin));
        assert!(
            text.contains(&format!("({}-bit). This", twin.bits)),
            "{text}"
        );
        assert!(says(None).starts_with("An older version"));
        for odd in [program("call this number", 64), program("9.8.7", 7)] {
            let text = says(Some(&odd));
            assert!(
                text.starts_with("Another version of Mister Cleaner was started."),
                "{text}"
            );
        }
    }

    /// A copy older than the notice took the command: the launch says what that copy can't. One that
    /// isn't leaves nothing to say.
    #[test]
    fn the_launch_says_what_an_older_copy_cant() {
        let taken = |program| mcl_ipc::Taken {
            pid: Some(8),
            program,
        };
        let after = |ours, theirs| Unsaid::after(&taken(None), ours, |_| theirs);
        assert_eq!(after(Some(1), Some(1)), Some(Unsaid::Older));
        assert_eq!(after(Some(1), Some(2)), Some(Unsaid::OtherSession));
        assert_eq!(after(Some(1), None), Some(Unsaid::OlderSomewhere));
        assert_eq!(after(None, Some(2)), Some(Unsaid::OlderSomewhere));
        let told = taken(Some(program("9.8.7", 64)));
        assert_eq!(Unsaid::after(&told, Some(1), |_| Some(2)), None);
        for older in [Unsaid::Older, Unsaid::OlderSomewhere] {
            assert!(older.words().contains(mcl_version::VERSION));
        }
        assert!(Unsaid::OtherSession.words().contains("another session"));
    }

    /// The window's side, from the channel to the bar: another version is said, the same isn't, nor
    /// is an `/exit`.
    #[test]
    fn the_window_says_which_version_was_started() {
        let (tx, inbox) = Inbox::fake();
        let app = crate::app::App::new(None, crate::theme::Choice::Light);
        let mut shell = Shell::new(app, inbox);
        let ctx = egui::Context::default();
        let mut send = |exit, from| {
            let cmd = mcl_ipc::Command {
                exit,
                ..Default::default()
            };
            tx.send(mcl_ipc::Incoming { cmd, from }).unwrap();
            shell.take_all(&ctx);
            shell.app.said()
        };
        let other = program("9.8.7", 64);
        assert!(send(false, Some(mcl_ipc::Program::this())).is_empty());
        assert!(send(true, Some(other.clone())).is_empty());
        assert_eq!(
            send(false, Some(other.clone())),
            [other_version(Some(&other)).unwrap()]
        );
        assert_eq!(send(false, None), [other_version(None).unwrap()]);
    }

    /// The launch's side, for real: a process of its own finds the lock held and a copy that
    /// listens (this test), and says what that copy's answer means.
    #[test]
    fn a_launch_says_what_the_window_cant() {
        use std::io::{BufRead, BufReader, Write};
        let older = serde_json::json!(null);
        let newer = serde_json::json!({ "version": "9.8.7", "bits": 64 });
        for (program, answer, says) in [
            (&older, "ok", Some(Unsaid::Older)),
            (&newer, "ok", None),
            (&newer, "other-session", Some(Unsaid::OtherSession)),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let lock = std::fs::File::create(tmp.path().join("instance.lock")).unwrap();
            lock.lock().unwrap();
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let ipc = serde_json::json!({
                "port": listener.local_addr().unwrap().port(),
                "token": "t",
                "pid": std::process::id(),
                "program": program,
            });
            std::fs::write(tmp.path().join("ipc.json"), ipc.to_string()).unwrap();
            // Ends with the test's process; the launch may ask more than once on a slow machine.
            std::thread::spawn(move || {
                for conn in listener.incoming().flatten() {
                    let _ = BufReader::new(&conn).read_line(&mut String::new());
                    let _ = (&conn).write_all(format!("{answer}\n").as_bytes());
                }
            });
            let mut launch = std::process::Command::new(std::env::current_exe().unwrap());
            launch
                .args(["--exact", "instance::tests::a_launch", "--ignored"])
                .arg("--nocapture")
                .env("MCL_DATA_DIR", tmp.path())
                .env("MCL_NO_FOREGROUND", "1");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                launch.creation_flags(CREATE_NO_WINDOW);
            }
            let out = launch.output().unwrap();
            let out = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(out.contains("@@ENDS"), "{answer}: {out}");
            match says {
                Some(says) => {
                    let line = format!("@@SAYS:{:?}", says.words());
                    assert!(out.contains(&line), "{answer}: {out}");
                }
                None => assert!(!out.contains("@@SAYS"), "{answer}: {out}"),
            }
        }
    }

    /// [`a_launch_says_what_the_window_cant`]'s other process.
    #[test]
    #[ignore = "the test above runs it as a process of its own"]
    fn a_launch() {
        assert!(matches!(claim(), Claim::Ends), "it became the running copy");
        println!("@@ENDS");
    }

    /// A copy that holds the lock and never answers: this launch gives up after the wait, and
    /// says why (for the launch's own log).
    #[test]
    fn a_copy_that_never_answers_is_given_up_on() {
        let started = Instant::now();
        let held = || Err::<(), _>(LockError::Held);
        match settle(false, not_running, held, Duration::from_millis(300)) {
            Settled::GaveUp(why) => {
                assert!(why.contains("holds the lock"), "{why}");
                assert!(why.contains("not running: refused"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        assert!(started.elapsed() >= Duration::from_millis(300));
    }
}
