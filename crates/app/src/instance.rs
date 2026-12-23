//! One running copy (#41), as Mister Download Manager's: a second launch hands its command line
//! (`/show <section>`, `/exit`, or nothing) to the running copy over mcl-ipc's channel and ends;
//! the running copy takes it at its next frame. `/show` selects the section and brings the window
//! forward; a plain second launch brings it forward only; `/exit` closes it.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::nav;

/// How long a launch that lost the race to be the running copy keeps handing its command over
/// (the winner opens its channel within it), or waits for a copy that is ending to let go of the
/// lock.
const HANDOVER_WAIT: Duration = Duration::from_secs(10);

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
    let send = || {
        let taken = handover.send()?;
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
        Settled::Ends => Claim::Ends,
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

/// What [`settle`] found.
#[derive(Debug)]
enum Settled<L> {
    /// The command was handed over, or `/exit` found no copy running.
    Ends,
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
    pub fn wait(&self, wait: Duration) -> Option<mcl_ipc::Command> {
        use std::sync::mpsc::RecvTimeoutError;
        match self.rx.recv_timeout(wait) {
            Ok(inc) => Some(inc.cmd),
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
    /// channel opens again. So does it while a clean, an undo or a deletion ends before the window
    /// closes ([`crate::app::App::may_close`]): a launch that comes meanwhile keeps it open too.
    fn take_all(&mut self, ctx: &egui::Context) {
        let mut wanted = false;
        while let Some(inc) = self.inbox.next() {
            wanted |= self.take(inc.cmd, ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.inbox.close();
            while let Some(inc) = self.inbox.next() {
                wanted |= self.take(inc.cmd, ctx);
            }
            if wanted {
                tracing::info!("a second launch came as the window was closing: it stays open");
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.inbox.open();
            } else if !self.app.may_close() {
                tracing::info!("the window closes once the order under way has ended");
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.inbox.open();
            }
        }
        if wanted {
            self.app.stays_open();
        } else if self.app.closes() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// One command; whether it wants the window (anything but `/exit`).
    fn take(&mut self, cmd: mcl_ipc::Command, ctx: &egui::Context) -> bool {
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

    /// The window is closed in the middle of a clean, an undo or a deletion: that is stopped first, and
    /// the window closes when it has ended. A second launch that wants the window meanwhile keeps it.
    #[test]
    fn closing_waits_for_the_order_under_way() {
        use crate::cleaning::clean::demo::{Demo, Order, State};
        use egui::ViewportCommand::{CancelClose, Close};
        let frame = |shell: &mut Shell, close: bool| -> Vec<egui::ViewportCommand> {
            let ctx = egui::Context::default();
            let mut input = egui::RawInput::default();
            if close {
                let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
                window.events.push(egui::ViewportEvent::Close);
            }
            let mut out = ctx.run_ui(input, |ui| shell.take_all(ui.ctx()));
            out.textures_delta.clear();
            let all = out.viewport_output.into_values().flat_map(|v| v.commands);
            all.filter(|c| matches!(c, CancelClose | Close)).collect()
        };
        let order = |shell: &mut Shell, state| {
            let demo = std::rc::Rc::new(std::cell::RefCell::new(Demo::new(state, true)));
            let page = crate::pages::custom::Clean::with(Box::new(std::rc::Rc::clone(&demo)));
            shell.app.state.clean = page.offering(true);
            shell.app.state.clean.show_state(state);
            demo
        };
        for state in [State::Cleaning, State::PuttingBack, State::Deleting] {
            for wanted in [false, true] {
                let app = crate::app::App::new(None, crate::theme::Choice::Light);
                let (launch, inbox) = Inbox::fake();
                let mut shell = Shell::new(app, inbox);
                let demo = order(&mut shell, state);
                demo.borrow_mut().late = true;
                assert!(frame(&mut shell, false).is_empty());
                assert_eq!(frame(&mut shell, true), [CancelClose], "{state:?}");
                let last = demo.borrow().orders.clone();
                assert!(last.ends_with(&[Order::Closing, Order::Stop]), "{last:?}");
                assert_eq!(frame(&mut shell, true), [CancelClose], "it isn't over yet");
                assert_eq!(demo.borrow().orders, last, "stopped once");
                if wanted {
                    let cmd = mcl_ipc::Command::default();
                    launch.send(mcl_ipc::Incoming { cmd }).unwrap();
                    assert!(frame(&mut shell, false).is_empty());
                }
                demo.borrow_mut().late = false;
                demo.borrow_mut().answer(0);
                let closes: &[_] = if wanted { &[] } else { &[Close] };
                assert_eq!(frame(&mut shell, false), closes, "{state:?}: it has ended");
                assert!(frame(&mut shell, false).is_empty(), "said once");
                assert!(frame(&mut shell, true).is_empty(), "nothing is under way");
            }
        }
        // A look changes nothing: nobody waits for it.
        let app = crate::app::App::new(None, crate::theme::Choice::Light);
        let mut shell = Shell::new(app, Inbox::fake().1);
        order(&mut shell, State::Checking);
        assert!(frame(&mut shell, true).is_empty());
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
