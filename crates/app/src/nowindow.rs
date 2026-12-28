//! The window that can't be made (#99). Mister Cleaner draws with OpenGL 2.0 or later; on a PC
//! that has only Windows' own OpenGL 1.1 (no graphics driver, many virtual machines, some Remote
//! Desktop sessions) there is no window to say anything in, so a plain Windows message, which
//! needs no OpenGL, says what happened and what to do ([`tell`]).
//!
//! [`open`] runs the window and answers how it ended: closed, or not made ([`NoWindow`]: an error
//! of eframe's, or a panic before the window was up). A panic of the graphics driver's then is
//! told by the message alone; any other panic is a bug of ours and leaves its crash report too
//! (crash.rs). One once the window is up is a crash as ever.
//!
//! While the message is open this copy is still the running one: it holds the lock, and takes the
//! commands of second launches, so another start brings the message forward instead of showing a
//! second one, and `/exit` closes it.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::instance::{FORWARD_TRIES, Inbox};

/// The message's title.
pub const TITLE: &str = "Mister Cleaner";

/// Between two looks at whether the message was closed.
const TICK: Duration = Duration::from_millis(100);

/// What kept the window from being made: it picks the message's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The graphics driver can't draw it: OpenGL too old, no pixel format, no context.
    Graphics,
    /// Started as administrator on a Windows 7 that lacks an update (win32/first.rs).
    #[cfg_attr(not(windows), expect(dead_code, reason = "Windows 7 only"))]
    Update,
    /// Started as administrator, and Windows' own libraries can't be had the safe way
    /// (win32/first.rs).
    #[cfg_attr(not(windows), expect(dead_code, reason = "Windows only"))]
    Libraries,
    /// Anything else.
    Other,
}

/// The window wasn't made, or an error ended it.
#[derive(Debug, PartialEq)]
pub struct NoWindow {
    pub cause: Cause,
    /// The error's own words, for the log only.
    pub why: String,
}

thread_local! {
    /// This thread is making the window ([`open`], until [`Up::made`]).
    static MAKING: Cell<bool> = const { Cell::new(false) };
}

/// Does the message alone tell of a panic on this thread now, with this text? One the graphics
/// driver caused while the window is made: no crash report (crash.rs asks).
pub fn says(panic: &str) -> bool {
    MAKING.get() && panic_cause(panic) == Cause::Graphics
}

/// Handed to the window's maker, which says with it that the window is up.
pub struct Up(Rc<Cell<bool>>);

impl Up {
    /// The window is made: a panic from now on is a crash, and nothing else.
    pub fn made(self) {
        self.0.set(true);
        MAKING.set(false);
    }
}

/// Run the window (`run`, `eframe::run_native`) until it closes. A panic before [`Up::made`] ends
/// here, for the message to say; a later one goes on as it came.
pub fn open(run: impl FnOnce(Up) -> eframe::Result) -> Result<(), NoWindow> {
    let up = Rc::new(Cell::new(false));
    let told = Up(up.clone());
    MAKING.set(true);
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(told)));
    MAKING.set(false);
    match ended {
        Ok(ended) => ended.map_err(|e| NoWindow {
            cause: cause(&e),
            why: e.to_string(),
        }),
        Err(payload) if up.get() => std::panic::resume_unwind(payload),
        Err(payload) => {
            let why = crate::caught::text(&*payload);
            Err(NoWindow {
                cause: panic_cause(&why),
                why: format!("a panic as the window was made: {why}"),
            })
        }
    }
}

/// What an error of eframe's comes from.
fn cause(e: &eframe::Error) -> Cause {
    match e {
        eframe::Error::OpenGL(_)
        | eframe::Error::NoGlutinConfigs(..)
        | eframe::Error::Glutin(_) => Cause::Graphics,
        // Named one by one: a new kind asks for its cause here.
        eframe::Error::AppCreation(_)
        | eframe::Error::Winit(_)
        | eframe::Error::WinitEventLoop(_) => Cause::Other,
    }
}

/// What a panic with this message comes from: glow (the OpenGL calls) panics with these words
/// when it calls a function the driver doesn't have.
fn panic_cause(message: &str) -> Cause {
    if message.contains("but it was not loaded") {
        Cause::Graphics
    } else {
        Cause::Other
    }
}

/// The message: what happened, why, what to do, and where the log is (`log`, its file).
pub fn words(cause: Cause, log: Option<&Path>) -> String {
    let mut text = match cause {
        Cause::Graphics => {
            "Mister Cleaner can't open its window: this PC's graphics driver can't draw it.\n\n\
             It needs a driver with OpenGL 2.0 or later. Windows' own basic driver, used when no \
             other is installed, doesn't have it.\n\n\
             What to do:\n\
             \u{2022} Install the graphics driver from the website of the graphics card's or the \
             PC's maker, then start Mister Cleaner again.\n\
             \u{2022} In a virtual machine, turn on its 3D graphics. In a remote session, use the \
             PC directly."
        }
        Cause::Update => {
            "Mister Cleaner can't run as administrator on this PC yet: an update of Windows 7 is \
             missing.\n\n\
             Microsoft's name for it is KB2533623. A later one, KB3063858, should have it too.\n\n\
             What to do:\n\
             \u{2022} Look for updates in Windows Update (in the Control Panel) and install what it \
             offers, then restart the PC. If this message comes again, look for one of the two on \
             Microsoft's website, microsoft.com.\n\
             \u{2022} Until then, Mister Cleaner opens when it is started without administrator \
             rights, but can't do the jobs that need them. On a PC where every program has these \
             rights, it needs the update first."
        }
        Cause::Libraries => {
            "Mister Cleaner can't run as administrator now: it can't make sure that the parts \
             of Windows it needs come from Windows' own folder.\n\n\
             What to do:\n\
             \u{2022} Restart the PC, then start Mister Cleaner again.\n\
             \u{2022} Until then, Mister Cleaner may open when it is started without administrator \
             rights, but can't do the jobs that need them. On a PC where every program has these \
             rights, it can't open before this is solved.\n\
             \u{2022} If this message comes again, report it at \
             github.com/anefzaoui/mistercleaner/issues."
        }
        Cause::Other => {
            "Mister Cleaner can't open its window: something went wrong as it started.\n\n\
             What to do:\n\
             \u{2022} Start it again. If that doesn't help, restart the PC.\n\
             \u{2022} If it still doesn't open, update the graphics driver, then report the \
             problem at github.com/anefzaoui/mistercleaner/issues."
        }
    }
    .to_owned();
    if let Some(log) = log {
        let log = log.display().to_string();
        // A held folder's path comes as `\\?\C:\...`, which people don't write.
        let log = match log.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => log.strip_prefix(r"\\?\").unwrap_or(&log).to_owned(),
        };
        text.push_str(&format!("\n\nThe details are in the log:\n{log}"));
    }
    text
}

/// A message on the screen.
pub trait Message {
    /// Is it still open?
    fn is_open(&self) -> bool;
    /// Bring it in front of the other windows, if Windows allows it.
    fn come_forward(&self);
    /// Close it, as its button does. It may take a moment, or be too early: asked again until
    /// it is closed.
    fn close(&self);
}

/// Say `text` in a message `show` opens (its title and text), and wait until it is closed: for a
/// launch that ends without a window and holds nothing (instance.rs).
pub fn say<M: Message>(text: &str, show: impl Fn(&str, &str) -> Option<M>) {
    if let Some(message) = show(TITLE, text) {
        while message.is_open() {
            std::thread::sleep(TICK);
        }
    }
}

/// Say why there is no window, in one message `show` opens (its title and text), and wait until
/// it is closed; `log` is the log's file. Commands from second launches (`inbox`) are taken
/// meanwhile: `/exit` closes the message (or keeps it from opening, when it came before), any
/// other brings it forward; one from another version has the message opened again, saying so (#270).
/// One told its command was taken as the message was closing gets the
/// message again, as nothing else would show. Without a message (`show` answers None) nothing is
/// waited for.
///
/// The failed start left windows on this thread, which nobody serves any more: they are destroyed
/// first, and what Windows keeps on the thread is answered while the message is open. Otherwise
/// they would answer nothing while the message is open, and a program that sends them a message
/// and waits would be held up.
pub fn tell<M: Message>(
    no: &NoWindow,
    log: Option<&Path>,
    inbox: &Inbox,
    show: impl Fn(&str, &str) -> Option<M>,
) {
    #[cfg(windows)]
    crate::win32::message::destroy_left_windows();
    let mut exit = false;
    // The other version last started, as the message says it.
    let mut other = None;
    while let Some(inc) = inbox.wait(Duration::ZERO) {
        exit |= inc.cmd.exit;
        another(&inc, &mut other);
    }
    if exit {
        tracing::info!("a second launch asked to exit: no message");
        return;
    }
    loop {
        let mut text = words(no.cause, log);
        if let Some(other) = &other {
            text = format!("{other}\n\n{text}");
        }
        let Some(message) = show(TITLE, &text) else {
            return;
        };
        let mut wanted = false;
        // The message closes to open again with other words.
        let mut again = false;
        let mut forward_until: Option<Instant> = None;
        while message.is_open() {
            #[cfg(windows)]
            crate::win32::message::answer_messages();
            if let Some(inc) = inbox.wait(TICK) {
                if another(&inc, &mut other) {
                    tracing::info!("another version was started: the message says so");
                    again = true;
                }
                if inc.cmd.exit {
                    tracing::info!("a second launch asked to exit: the message closes");
                    exit = true;
                } else if message.is_open() {
                    tracing::info!("a second launch: the message comes forward");
                    forward_until = Some(Instant::now() + FORWARD_TRIES);
                } else {
                    wanted = true;
                }
            }
            if exit || again {
                message.close();
            } else if forward_until.is_some_and(|until| Instant::now() < until) {
                message.come_forward();
            }
        }
        // No command is taken from now on; those taken as the message closed are all here.
        inbox.close();
        while let Some(inc) = inbox.wait(Duration::ZERO) {
            exit |= inc.cmd.exit;
            wanted |= !inc.cmd.exit;
            another(&inc, &mut other);
        }
        if exit || !(wanted || again) {
            return;
        }
        tracing::info!("a second launch wants the message: it opens again");
        inbox.open();
    }
}

/// Whether `inc` was sent by another version than `said` already tells of; `said` then tells of it.
fn another(inc: &mcl_ipc::Incoming, said: &mut Option<String>) -> bool {
    if inc.cmd.exit {
        return false;
    }
    let now = crate::instance::other_version(inc.from.as_ref());
    let new = now.is_some() && now != *said;
    if new {
        *said = now;
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Errors `eframe::run_native` can end with, those a test can make (the compiler checks that
    /// [`cause`] names every kind), with the cause each has.
    fn errors() -> Vec<(eframe::Error, Cause)> {
        let too_old =
            eframe::egui_glow::PainterError::from("egui_glow requires opengl 2.0+. ".to_owned());
        vec![
            (eframe::Error::OpenGL(too_old), Cause::Graphics),
            (
                eframe::Error::NoGlutinConfigs(Default::default(), "no pixel format".into()),
                Cause::Graphics,
            ),
            (eframe::Error::AppCreation("x".into()), Cause::Other),
        ]
    }

    /// A message that closes after `looks` looks at it, or when asked to; `at_close` runs as it
    /// does.
    struct Fake<'a> {
        looks: Cell<u32>,
        at_close: &'a dyn Fn(),
        closed: &'a Cell<bool>,
        forward: &'a Cell<u32>,
    }

    impl Message for Fake<'_> {
        fn is_open(&self) -> bool {
            let left = self.looks.get();
            self.looks.set(left.saturating_sub(1));
            if left == 1 {
                (self.at_close)();
            }
            left > 1 && !self.closed.get()
        }
        fn come_forward(&self) {
            self.forward.set(self.forward.get() + 1);
        }
        fn close(&self) {
            self.closed.set(true);
        }
    }

    /// What [`tell`] did: the messages it opened, whether it closed one, how often it brought one
    /// forward. `before`: commands that wait already; `during`: ones that come while it is open.
    fn told(
        no: &NoWindow,
        before: &[mcl_ipc::Command],
        during: &[mcl_ipc::Command],
    ) -> (Vec<String>, bool, u32) {
        let (tx, inbox) = Inbox::fake();
        let send = |cmds: &[mcl_ipc::Command]| {
            for cmd in cmds {
                tx.send(mcl_ipc::Incoming {
                    cmd: cmd.clone(),
                    from: Some(mcl_ipc::Program::this()),
                })
                .unwrap();
            }
        };
        let shown = RefCell::new(Vec::new());
        let (closed, forward) = (Cell::new(false), Cell::new(0));
        send(before);
        tell(no, None, &inbox, |title, text| {
            assert_eq!(title, "Mister Cleaner");
            shown.borrow_mut().push(text.to_owned());
            send(during);
            Some(Fake {
                looks: Cell::new(5),
                at_close: &|| (),
                closed: &closed,
                forward: &forward,
            })
        });
        (shown.into_inner(), closed.get(), forward.get())
    }

    /// A launch's own message is waited for until it is closed.
    #[test]
    fn the_message_of_a_launch_is_waited_for() {
        let (closed, forward) = (Cell::new(false), Cell::new(0));
        let gone = Cell::new(false);
        let at_close = || gone.set(true);
        say("a text", |title, text| {
            assert_eq!((title, text), (TITLE, "a text"));
            Some(Fake {
                looks: Cell::new(3),
                at_close: &at_close,
                closed: &closed,
                forward: &forward,
            })
        });
        assert!(gone.get());
        say("nobody sees it", |_, _| None::<Fake>);
    }

    fn exit() -> mcl_ipc::Command {
        mcl_ipc::Command {
            exit: true,
            ..Default::default()
        }
    }

    fn graphics() -> NoWindow {
        NoWindow {
            cause: Cause::Graphics,
            why: "egui_glow requires opengl 2.0+. ".into(),
        }
    }

    #[test]
    fn a_normal_close_says_nothing() {
        assert_eq!(open(|_| Ok(())), Ok(()));
        assert_eq!(
            open(|up| {
                up.made();
                Ok(())
            }),
            Ok(())
        );
    }

    /// Every error leads to one message, in the words of its cause, and never in its own.
    #[test]
    fn every_error_leads_to_one_message() {
        for (e, cause) in errors() {
            let own = e.to_string();
            let no = open(|_| Err(e)).expect_err("an error was taken for a normal close");
            assert_eq!(no.cause, cause, "{own}");
            assert_eq!(no.why, own, "the log lost the error's own words");
            let (shown, ..) = told(&no, &[], &[]);
            assert_eq!(shown, [words(cause, None)], "{own}");
            assert!(!shown[0].contains(own.trim()), "{}", shown[0]);
        }
    }

    /// A panic before the window is up leads to a message. The graphics driver's leaves no crash
    /// report beside it; any other is a bug, and does.
    #[test]
    fn a_panic_as_the_window_is_made_leads_to_a_message() {
        const DRIVER: &str = "called glCreateShader but it was not loaded.";
        let (driver, other) = (Cell::new(false), Cell::new(true));
        let no = open(|_| {
            driver.set(says(DRIVER));
            other.set(says("nowindow test: on purpose") || crate::caught::catching());
            panic!("nowindow test: on purpose")
        })
        .expect_err("a panic was taken for a normal close");
        assert!(
            driver.get(),
            "the driver's panic would leave a crash report"
        );
        assert!(!other.get(), "a bug's panic would leave no crash report");
        assert!(!says(DRIVER), "the mark stayed after the window's end");
        assert_eq!(no.cause, Cause::Other);
        assert!(no.why.contains("nowindow test: on purpose"), "{}", no.why);
        assert_eq!(told(&no, &[], &[]).0, [words(Cause::Other, None)]);
        // The one glow panics with when the driver lacks a function.
        let no = open(|_| panic!("{DRIVER}")).unwrap_err();
        assert_eq!(no.cause, Cause::Graphics);
    }

    /// Once the window is up, a panic is a crash, the driver's too: it is reported, and it goes on.
    #[test]
    fn a_panic_once_the_window_is_up_stays_a_crash() {
        let marked = Cell::new(true);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            open(|up| {
                up.made();
                marked.set(says("called glClear but it was not loaded."));
                panic!("nowindow test: a crash on purpose")
            })
        }));
        let payload = ended.expect_err("the crash was swallowed");
        assert_eq!(
            crate::caught::text(&*payload),
            "nowindow test: a crash on purpose"
        );
        assert!(!marked.get(), "the crash would leave no report");
    }

    /// The graphics words say it is the driver, where to get it, and what a virtual machine or a
    /// remote session needs; the other words don't blame the driver. Both say where the log is,
    /// the way people write a path, and fit a small screen.
    #[test]
    fn the_words_say_what_happened_and_what_to_do() {
        let log = Path::new(r"\\?\C:\data\logs\mcl.log");
        let text = words(Cause::Graphics, Some(log));
        for part in [
            "graphics driver can't draw it",
            "OpenGL 2.0",
            "Install the graphics driver",
            "maker",
            "virtual machine",
            "remote session",
        ] {
            assert!(text.contains(part), "no {part:?} in: {text}");
        }
        let other = words(Cause::Other, Some(log));
        assert!(!other.contains("can't draw"), "{other}");
        assert!(!other.contains("OpenGL"), "{other}");
        for text in [&text, &other] {
            assert!(text.ends_with("\nC:\\data\\logs\\mcl.log"), "{text}");
            assert!(text.chars().count() < 700, "too long: {text}");
        }
        let share = words(Cause::Other, Some(Path::new(r"\\?\UNC\srv\d\mcl.log")));
        assert!(share.ends_with("\n\\\\srv\\d\\mcl.log"), "{share}");
        assert!(!words(Cause::Graphics, None).contains("log"));
        // The update's name, for a search, and who brings it.
        let update = words(Cause::Update, None);
        assert!(update.contains("KB2533623") && update.contains("Windows Update"));
        // The rights are what it can't have, not the window; and it isn't the graphics driver.
        let libraries = words(Cause::Libraries, None);
        assert!(
            libraries.contains("as administrator") && libraries.contains("Windows' own folder")
        );
        assert!(!libraries.contains("graphics"), "{libraries}");
    }

    /// Second starts while the message is open show no second one: the open one comes forward.
    #[test]
    fn a_second_start_brings_the_message_forward() {
        let plain = mcl_ipc::Command::default();
        let (shown, closed, forward) = told(&graphics(), &[], &[plain.clone(), plain]);
        assert_eq!(shown.len(), 1);
        assert!(!closed);
        assert!(forward > 0, "the message stayed behind");
    }

    /// A second start told its command was taken as the message was closing gets it again; an
    /// `/exit` then ends it.
    #[test]
    fn a_second_start_as_the_message_closes_opens_it_again() {
        for (late, times) in [(mcl_ipc::Command::default(), 2), (exit(), 1)] {
            let (tx, inbox) = Inbox::fake();
            let (closed, forward) = (Cell::new(false), Cell::new(0));
            let shown = Cell::new(0);
            let send = || {
                if shown.get() == 1 {
                    tx.send(mcl_ipc::Incoming {
                        cmd: late.clone(),
                        from: Some(mcl_ipc::Program::this()),
                    })
                    .unwrap();
                }
            };
            tell(&graphics(), None, &inbox, |_, _| {
                shown.set(shown.get() + 1);
                Some(Fake {
                    looks: Cell::new(2),
                    at_close: &send,
                    closed: &closed,
                    forward: &forward,
                })
            });
            assert_eq!(shown.get(), times, "{late:?}");
        }
    }

    /// Another version started while there is only the message is said in it (#270), whether it came
    /// before the message, while it was open or as it closed; once, however often it is started.
    #[test]
    fn another_version_is_said_in_the_message() {
        let other = || mcl_ipc::Incoming {
            cmd: mcl_ipc::Command::default(),
            from: Some(mcl_ipc::Program {
                version: "9.8.7".into(),
                bits: 64,
            }),
        };
        for (when, messages) in [("before", 1), ("open", 2), ("closing", 2)] {
            let (tx, inbox) = Inbox::fake();
            let shown = RefCell::new(Vec::new());
            let forward = Cell::new(0);
            let send = || {
                for _ in 0..2 {
                    tx.send(other()).unwrap();
                }
            };
            let at_close = || {
                if when == "closing" && shown.borrow().len() == 1 {
                    send();
                }
            };
            if when == "before" {
                send();
            }
            tell(&graphics(), None, &inbox, |_, text| {
                shown.borrow_mut().push(text.to_owned());
                if when == "open" && shown.borrow().len() == 1 {
                    send();
                }
                Some(OwnClose {
                    looks: Cell::new(6),
                    at_close: &at_close,
                    closed: Cell::new(false),
                    forward: &forward,
                })
            });
            let shown = shown.into_inner();
            assert_eq!(shown.len(), messages, "{when}: {shown:?}");
            let last = shown.last().unwrap();
            assert!(last.contains("9.8.7 (64-bit)"), "{when}: {last}");
            assert!(last.contains("can't open its window"), "{when}: {last}");
        }
    }

    /// [`Fake`], closed on its own: each message opened again is open again.
    struct OwnClose<'a> {
        looks: Cell<u32>,
        at_close: &'a dyn Fn(),
        closed: Cell<bool>,
        forward: &'a Cell<u32>,
    }

    impl Message for OwnClose<'_> {
        fn is_open(&self) -> bool {
            let left = self.looks.get();
            self.looks.set(left.saturating_sub(1));
            if left == 1 {
                (self.at_close)();
            }
            left > 1 && !self.closed.get()
        }
        fn come_forward(&self) {
            self.forward.set(self.forward.get() + 1);
        }
        fn close(&self) {
            self.closed.set(true);
        }
    }

    /// `/exit` closes the message; one that came before it opened keeps it from opening.
    #[test]
    fn an_exit_closes_the_message() {
        let (shown, closed, _) = told(&graphics(), &[], &[exit()]);
        assert_eq!(shown.len(), 1);
        assert!(closed, "/exit left the message open");
        assert_eq!(told(&graphics(), &[exit()], &[]), (vec![], false, 0));
    }

    /// With no channel (no data folder), the message is waited for all the same, without
    /// spinning.
    #[test]
    fn a_message_without_a_channel_is_waited_for() {
        let (tx, inbox) = Inbox::fake();
        drop(tx);
        let (closed, forward) = (Cell::new(false), Cell::new(0));
        let started = Instant::now();
        tell(&graphics(), None, &inbox, |_, _| {
            Some(Fake {
                looks: Cell::new(4),
                at_close: &|| (),
                closed: &closed,
                forward: &forward,
            })
        });
        assert!(started.elapsed() >= TICK * 3, "{:?}", started.elapsed());
    }
}
