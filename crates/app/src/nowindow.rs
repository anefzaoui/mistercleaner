//! The window that can't be made (#99). Mister Cleaner draws with OpenGL 2.0 or later; on a PC
//! that has only Windows' own OpenGL 1.1 (no graphics driver, many virtual machines, some Remote
//! Desktop sessions) there is no window to say anything in, so a plain Windows message, which
//! needs no OpenGL, says what happened and what to do ([`tell`]).
//!
//! [`open`] runs the window and answers how it ended: closed, or not made ([`NoWindow`]: an error
//! of eframe's, or a panic before the window was up). A panic once it is up is a crash, and stays
//! the crash reports' (crash.rs).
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
const TITLE: &str = "Mister Cleaner";

/// Between two looks at whether the message was closed.
const TICK: Duration = Duration::from_millis(100);

/// What kept the window from being made: it picks the message's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The graphics driver can't draw it: OpenGL too old, no pixel format, no context.
    Graphics,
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

/// Handed to the window's maker, which says with it that the window is up.
pub struct Up(Rc<Cell<bool>>);

impl Up {
    /// The window is made: a panic from now on is a crash, reported as one.
    pub fn is_up(self) {
        self.0.set(true);
        crate::caught::let_go();
    }
}

/// Run the window (`run`, `eframe::run_native`) until it closes. A panic before [`Up::is_up`] is
/// caught, so it leaves no crash report: the message says it now, and the next start has nothing
/// to add. A later one goes on as it came.
pub fn open(run: impl FnOnce(Up) -> eframe::Result) -> Result<(), NoWindow> {
    let up = Rc::new(Cell::new(false));
    let told = Up(up.clone());
    match crate::caught::catch(|| run(told)) {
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
fn words(cause: Cause, log: Option<&Path>) -> String {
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

/// Say why there is no window, in one message `show` opens (its title and text), and wait until
/// it is closed; `log` is the log's file. Commands from second launches (`inbox`) are taken
/// meanwhile: `/exit` closes the message (or keeps it from opening, when it came before), any
/// other brings it forward. Without a message (`show` answers None) nothing is waited for.
pub fn tell<M: Message>(
    no: &NoWindow,
    log: Option<&Path>,
    inbox: &Inbox,
    show: impl FnOnce(&str, &str) -> Option<M>,
) {
    let mut exit = false;
    while let Some(cmd) = inbox.wait(Duration::ZERO) {
        exit |= cmd.exit;
    }
    if exit {
        tracing::info!("a second launch asked to exit: no message");
        return;
    }
    let Some(message) = show(TITLE, &words(no.cause, log)) else {
        return;
    };
    let mut forward_until: Option<Instant> = None;
    while message.is_open() {
        if let Some(cmd) = inbox.wait(TICK) {
            if cmd.exit {
                tracing::info!("a second launch asked to exit: the message closes");
                exit = true;
            } else {
                tracing::info!("a second launch: the message comes forward");
                forward_until = Some(Instant::now() + FORWARD_TRIES);
            }
        }
        if exit {
            message.close();
        } else if forward_until.is_some_and(|until| Instant::now() < until) {
            message.come_forward();
        }
    }
    inbox.close();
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

    /// A message that closes after `looks` looks at it, or when asked to.
    struct Fake<'a> {
        looks: Cell<u32>,
        closed: &'a Cell<bool>,
        forward: &'a Cell<u32>,
    }

    impl Message for Fake<'_> {
        fn is_open(&self) -> bool {
            self.looks.set(self.looks.get().saturating_sub(1));
            self.looks.get() > 0 && !self.closed.get()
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
                tx.send(mcl_ipc::Incoming { cmd: cmd.clone() }).unwrap();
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
                closed: &closed,
                forward: &forward,
            })
        });
        (shown.into_inner(), closed.get(), forward.get())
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
                up.is_up();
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

    /// A panic before the window is up is caught, marked so that it leaves no crash report, and
    /// leads to a message.
    #[test]
    fn a_panic_as_the_window_is_made_leads_to_a_message() {
        let marked = Cell::new(false);
        let no = open(|_| {
            marked.set(crate::caught::catching());
            panic!("nowindow test: on purpose")
        })
        .expect_err("a panic was taken for a normal close");
        assert!(marked.get(), "the panic would leave a crash report");
        assert_eq!(no.cause, Cause::Other);
        assert!(no.why.contains("nowindow test: on purpose"), "{}", no.why);
        assert_eq!(told(&no, &[], &[]).0, [words(Cause::Other, None)]);
        // The one glow panics with when the driver lacks a function.
        let no = open(|_| panic!("called glCreateShader but it was not loaded.")).unwrap_err();
        assert_eq!(no.cause, Cause::Graphics);
    }

    /// Once the window is up, a panic is a crash: not marked as caught (so it is reported), and
    /// it goes on.
    #[test]
    fn a_panic_once_the_window_is_up_stays_a_crash() {
        let marked = Cell::new(true);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            open(|up| {
                up.is_up();
                marked.set(crate::caught::catching());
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
                closed: &closed,
                forward: &forward,
            })
        });
        assert!(started.elapsed() >= TICK * 3, "{:?}", started.elapsed());
    }
}
