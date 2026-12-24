//! The end of an update, outside the app: the setup program started, or this program's own helper
//! (`--finish-update`), which waits until the app has ended, exchanges the files
//! ([`mcl_update::exchange`]), starts the new version and stays until that has shown its window. When
//! the new version ends before, the old one is put back and started.
//!
//! The helper is a run of the program it replaces, without a window. It knows that the app has ended
//! by its lock (instance.rs), and holds that lock while files move, so no copy starts among them. It
//! ends nobody's program: when the lock doesn't come free, or a file stays in use (a restore point
//! being made runs from the program too), nothing is changed, and the person tries again.

use std::path::Path;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mcl_ipc::LockError;
use mcl_update::exchange::{self, PROGRAM, State};
use mcl_update::job::{Ready, SETUP_ARGS};

/// The switch that runs the program as the helper.
pub const FINISH: &str = "--finish-update";

/// How the version from before is started when the update was undone; [`Why`]'s word follows.
const UNDONE: &str = "/update-undone=";

/// How long the helper waits for the app to end: its window has closed already.
const FOR_THE_END: Duration = Duration::from_secs(60);
/// How long the new version has to show its window; after that it is left alone, and confirms or
/// not by itself.
const FOR_THE_WINDOW: Duration = Duration::from_secs(120);
const RETRY: Duration = Duration::from_millis(100);

/// Why an update was undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// A file is used by another program.
    InUse,
    Full,
    Rights,
    /// The new version didn't start, or ended before its window was there.
    DidNotStart,
    Other,
}

impl Why {
    const ALL: [Why; 5] = [
        Why::InUse,
        Why::Full,
        Why::Rights,
        Why::DidNotStart,
        Why::Other,
    ];

    fn word(self) -> &'static str {
        match self {
            Why::InUse => "in-use",
            Why::Full => "full",
            Why::Rights => "rights",
            Why::DidNotStart => "did-not-start",
            Why::Other => "other",
        }
    }

    /// What the bar says.
    pub fn words(self) -> &'static str {
        match self {
            Why::InUse => {
                "Another program was using a file of Mister Cleaner's. Close other copies of it, or \
                 restart the PC, then try again."
            }
            Why::Full => "The disk was full. Free some space on it, then try again.",
            Why::Rights => {
                "Mister Cleaner may not write in its own folder. Let your account write there, or start \
                 it as administrator, then try again."
            }
            Why::DidNotStart => {
                "The new version didn't start on this PC. Please tell us, with your version of Windows."
            }
            Why::Other => "A file couldn't be put in its place. Try again.",
        }
    }

    fn of(e: &mcl_update::Error) -> Why {
        use std::io::ErrorKind;
        /// ERROR_SHARING_VIOLATION, which has no kind of its own.
        const IN_USE: i32 = 32;
        match e {
            e if e.disk_full() => Why::Full,
            mcl_update::Error::Io(e) if e.raw_os_error() == Some(IN_USE) => Why::InUse,
            // Windows refuses to replace a program that runs with this one too.
            mcl_update::Error::Io(e) => match e.kind() {
                ErrorKind::ResourceBusy => Why::InUse,
                ErrorKind::PermissionDenied => Why::Rights,
                _ => Why::Other,
            },
            _ => Why::Other,
        }
    }
}

/// Why this copy was started again in place of a new version, if it was.
pub fn told(args: &[String]) -> Option<Why> {
    let word = args.iter().find_map(|a| a.strip_prefix(UNDONE))?;
    Why::ALL.into_iter().find(|w| w.word() == word)
}

/// Start what puts the update in place once this app has ended; else why it wasn't started, in words
/// for the person. Asks again whether it may ([`super::may_install`]).
pub fn hand_over(ready: &Ready) -> Result<(), String> {
    super::may_install()?;
    let mut command = match ready {
        Ready::Files => {
            #[cfg(windows)]
            let exe = crate::win32::own::to_start()
                .map_err(|why| format!("The update's helper wasn't started: {why}."))?;
            #[cfg(not(windows))]
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut command = Command::new(exe);
            command.arg(FINISH);
            command
        }
        Ready::Setup(file) => {
            // The very file that was checked: it is held since, and is read once more.
            file.check().map_err(|e| mcl_update::say::said(&e).what)?;
            let mut command = Command::new(file.path());
            command.args(SETUP_ARGS);
            command
        }
    };
    quiet(&mut command).spawn().map(drop).map_err(|e| {
        tracing::warn!("update: not handed over ({e})");
        /// ERROR_ELEVATION_REQUIRED.
        const NEEDS_ADMINISTRATOR: i32 = 740;
        if e.raw_os_error() == Some(NEEDS_ADMINISTRATOR) {
            "The setup needs administrator rights. Start Mister Cleaner as administrator, then update \
             again."
                .to_owned()
        } else {
            format!("Windows didn't start the update: {e}.")
        }
    })
}

/// What was handed over, held until the process ends.
pub fn keep(ready: Ready) {
    static HANDED_OVER: Mutex<Option<Ready>> = Mutex::new(None);
    *HANDED_OVER.lock().unwrap_or_else(|e| e.into_inner()) = Some(ready);
}

fn quiet(command: &mut Command) -> &mut Command {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// `--finish-update`: the helper. It does nothing in a build that may not install updates.
pub fn main() -> ExitCode {
    if super::may_install().is_err() {
        return ExitCode::FAILURE;
    }
    crate::startup::harden_helper();
    let Some((dir, true)) = super::program() else {
        return ExitCode::FAILURE;
    };
    let limits = Limits {
        end: FOR_THE_END,
        window: FOR_THE_WINDOW,
    };
    match finish(&dir, mcl_ipc::instance_lock, start, limits) {
        End::Updated | End::LeftAlone => ExitCode::SUCCESS,
        End::NothingChanged | End::Undone(_) => ExitCode::FAILURE,
    }
}

fn start(program: &Path, args: &[String]) -> std::io::Result<Child> {
    quiet(Command::new(program).args(args)).spawn()
}

/// A program that was started.
trait Started {
    fn ended(&mut self) -> bool;
}

impl Started for Child {
    fn ended(&mut self) -> bool {
        // One Windows doesn't answer for is taken as running: nothing is undone under it.
        matches!(self.try_wait(), Ok(Some(_)))
    }
}

#[derive(Clone, Copy)]
struct Limits {
    end: Duration,
    window: Duration,
}

/// How the helper ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// The app didn't end in time.
    NothingChanged,
    Updated,
    /// The version from before is back, and started.
    Undone(Why),
    /// The new version runs and hasn't confirmed in time.
    LeftAlone,
}

/// The helper's work in the program's folder `dir`.
fn finish<L, S: Started>(
    dir: &Path,
    mut lock: impl FnMut() -> Result<L, LockError>,
    mut start: impl FnMut(&Path, &[String]) -> std::io::Result<S>,
    limits: Limits,
) -> End {
    let program = dir.join(PROGRAM);
    let until = Instant::now() + limits.end;
    let held = loop {
        match lock() {
            Ok(held) => break held,
            // Nobody can take it, so it says nothing of the app.
            Err(LockError::Denied(_) | LockError::Failed(_)) => return End::NothingChanged,
            Err(LockError::Held) if Instant::now() >= until => return End::NothingChanged,
            Err(LockError::Held) => std::thread::sleep(RETRY),
        }
    };
    let done = exchange::exchange(dir);
    drop(held);
    // The old version again. Should it not start either, the person starts it.
    let undone = |start: &mut dyn FnMut(&Path, &[String]) -> std::io::Result<S>, why: Why| {
        let _ = start(&program, &[format!("{UNDONE}{}", why.word())]);
        End::Undone(why)
    };
    if let Err(e) = done {
        return undone(&mut start, Why::of(&e));
    }
    let mut new = start(&program, &[]).ok();
    let until = Instant::now() + limits.window;
    loop {
        if exchange::state(dir) == State::None {
            return End::Updated;
        }
        let ended = new.as_mut().is_none_or(S::ended);
        // The lock held: another copy of the new version runs, which the person started meanwhile.
        if ended && let Ok(held) = lock() {
            // Asked again under the lock: that copy may have confirmed and ended.
            if exchange::state(dir) == State::None {
                return End::Updated;
            }
            let back = exchange::roll_back(dir);
            drop(held);
            if back {
                return undone(&mut start, Why::DidNotStart);
            }
        }
        if Instant::now() >= until {
            return End::LeftAlone;
        }
        std::thread::sleep(RETRY);
    }
}

#[cfg(test)]
mod tests;
