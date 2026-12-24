//! Microsoft Edge's background part (#246): after its last window closes, Edge can go on running and
//! keep its data in use. Here is how that is told from an Edge someone works in, and how it is asked
//! to end. Run Cleaner's page calls three things:
//!
//! 1. [`look`]: what holds the profile's lock file now. Only [`Found::Background`] has a button.
//! 2. [`Question`]: what the box says. [`Answer::Leave`] is chosen beforehand, every time.
//! 3. [`end`], on a thread of its own: it looks once more, asks, waits, and says how it went
//!    ([`Ended`]). After [`Ended::Closed`] the page looks anew at what can be cleaned, and
//!    the last look at each database still decides whether it goes: Edge can start again at any
//!    moment.
//!
//! **What counts as what.** Only the program that holds the lock file of the profile being cleaned is
//! ever asked, only when it is Edge's own program file, and only when no Edge at all has a visible
//! window. A minimised window, or one on another virtual desktop, is visible in this sense. What can't
//! be told counts as a window: then nothing is offered, and nothing is asked.
//!
//! **Asked, never forced.** [`Pc::ask`] has no way to say "by force", and what doesn't end stays. No
//! setting of Edge is changed.
//!
//! The act is off ([`crate::abilities::END_EDGE_BACKGROUND`]), and the Windows side of [`Pc`] isn't
//! written: how Edge's background part takes the request has to be measured in a test machine first.

use std::path::PathBuf;
use std::time::Duration;

use mcl_cleaners::sets::Lock;

use crate::abilities;
use crate::pages::custom::{count_text, size_text};

/// How often [`end`] looks while it waits.
const STEP: Duration = Duration::from_millis(500);
/// How many looks Edge has to end: 30 seconds, as long as Windows' Restart Manager gives a program.
const LOOKS: u32 = 60;
/// How many looks in a row must find the lock file free: Edge can start its background part again
/// within a second of the last one's end.
const SETTLED: u32 = 6;

/// One running program. Its number alone isn't enough: Windows gives it to another one later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: u32,
    /// When it started, in Windows' own units (`GetProcessTimes`).
    pub started: u64,
}

/// A program as [`Pc::now`] saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub process: Process,
    /// The whole path of its file; none when Windows doesn't tell.
    pub path: Option<PathBuf>,
    /// It runs in this sign-in: the windows of another one can't be seen from here.
    pub ours: bool,
    /// It has a top-level window that is visible (`IsWindowVisible`), minimised or on another
    /// virtual desktop too. A hidden window doesn't count.
    pub window: bool,
}

/// One look at the PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Now {
    /// The lock file of the profile that is to be cleaned.
    pub lock: Lock,
    /// The programs that have the lock file open.
    pub holders: Vec<Process>,
    /// Every running `msedge.exe`, and every holder.
    pub programs: Vec<Program>,
}

/// What [`end`] needs of Windows.
pub trait Pc {
    /// Looks now: the lock file first, then who holds it, the windows last. None when any of it
    /// couldn't be read.
    ///
    /// Who holds a file is told by Windows' Restart Manager (`RmRegisterResources` with the file,
    /// `RmGetList`), which also gives each program's start time.
    fn now(&mut self) -> Option<Now>;

    /// Asks this one program to end, as Windows asks at a sign-out: `RmRegisterResources` with this
    /// process alone (never with the file: whoever has it open by then would be asked too), then
    /// `RmShutdown` with no flag. `RmForceShutdown` is never given, and no other call that ends a
    /// process is made. False when Windows says that it can't be asked, and so nobody was.
    ///
    /// `RmShutdown` may return only when the program has ended or its own time is over (30 seconds),
    /// so Windows' side also has to end that wait when the person stops: `RmCancelCurrentTask`, from
    /// another thread. [`end`] looks at its `stop` only between two looks.
    fn ask(&mut self, process: Process) -> bool;

    fn wait(&mut self, time: Duration);
}

/// What holds the lock file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Nobody: Edge is closed.
    Closed,
    /// Edge, with a window someone may be working in: the person closes it.
    Open,
    /// Edge, without a window. This is what the button is for.
    Background(Process),
    /// Another program has Edge's files open.
    Other,
    /// It can't be told. Treated as open everywhere.
    Unknown,
}

/// What the person answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Answer {
    #[default]
    Leave,
    End,
}

/// How [`end`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The lock file is free, and stayed free for a few seconds.
    Closed,
    /// A window opened meanwhile, before Edge was asked or after.
    WindowOpened,
    /// It was asked and still runs.
    Stays,
    /// Windows can't ask it: nobody was asked.
    CantAsk,
    /// It was asked, and at the end it can't be told whether it runs, or another program has its
    /// files open.
    Unclear,
    /// It ended, and Edge started a new background part.
    CameBack,
    /// What was asked about isn't what runs now, or it can't be told: nobody was asked.
    NotAsked,
    /// The person stopped waiting. Edge was asked, and may still end.
    Stopped,
    /// The person's answer was to leave it, or they stopped before anyone was asked.
    Left,
    /// This version doesn't do it.
    Off,
}

/// What holds the lock file now.
pub fn look(pc: &mut impl Pc) -> Found {
    pc.now().map_or(Found::Unknown, |now| judge(&now))
}

fn judge(now: &Now) -> Found {
    match now.lock {
        Lock::Free | Lock::NotThere => return Found::Closed,
        Lock::Unknown => return Found::Unknown,
        Lock::Held => {}
    }
    let find = |p: &Process| now.programs.iter().find(|q| q.process == *p);
    let holders: Option<Vec<&Program>> = now.holders.iter().map(find).collect();
    // Nobody named, or one that ended since: the next look tells.
    let Some(holders) = holders.filter(|h| !h.is_empty()) else {
        return Found::Unknown;
    };
    if holders.iter().any(|h| h.path.is_none()) {
        return Found::Unknown;
    }
    if holders.iter().any(|h| !is_edge(h)) {
        return Found::Other;
    }
    // Any Edge's window: which profile it shows can't be told from outside.
    let maybe_edge = |p: &&Program| p.path.is_none() || is_edge(p);
    if now.programs.iter().filter(maybe_edge).any(|p| p.window) {
        return Found::Open;
    }
    match holders[..] {
        [one] if one.ours => Found::Background(one.process),
        // In another sign-in, or two at once, which Edge doesn't do.
        _ => Found::Unknown,
    }
}

/// Edge's own program file, by the end of its path: `Program Files (x86)` or the account's `AppData`
/// come before it. Not `msedgewebview2.exe`, which shows web pages inside other programs, and not
/// Edge Beta, which has a profile folder of its own.
fn is_edge(program: &Program) -> bool {
    const END: [&str; 4] = ["Microsoft", "Edge", "Application", "msedge.exe"];
    let Some(path) = &program.path else {
        return false;
    };
    let path = path.to_string_lossy();
    let mut parts = path.rsplit(['\\', '/']);
    END.iter()
        .rev()
        .all(|want| parts.next().is_some_and(|p| p.eq_ignore_ascii_case(want)))
}

/// Asks the background part `seen` to end and waits for it: 30 seconds, and up to three more
/// when its lock file became free only at the end. `seen` is what the person was asked about. `stop` is looked at between two looks.
///
/// The only way to the act: it asks the ability itself, whoever calls.
pub fn end(pc: &mut impl Pc, seen: Process, answer: Answer, stop: &dyn Fn() -> bool) -> Ended {
    if !abilities::END_EDGE_BACKGROUND {
        return Ended::Off;
    }
    end_it(pc, seen, answer, stop)
}

fn end_it(pc: &mut impl Pc, seen: Process, answer: Answer, stop: &dyn Fn() -> bool) -> Ended {
    if answer != Answer::End {
        return Ended::Left;
    }
    // Right before: the question may have stood there for an hour.
    let mut asked = false;
    match look(pc) {
        Found::Background(now) if now == seen => {
            if !pc.ask(seen) {
                return Ended::CantAsk;
            }
            asked = true;
        }
        Found::Closed => {}
        Found::Open => return Ended::WindowOpened,
        Found::Background(_) | Found::Other | Found::Unknown => return Ended::NotAsked,
    }
    let mut free = 0;
    let mut last = Found::Closed;
    for n in 0..LOOKS + SETTLED {
        // After the thirty seconds only a lock file that is free by then is watched further, until
        // it has been for long enough.
        if n >= LOOKS && last != Found::Closed {
            break;
        }
        if stop() {
            return if asked { Ended::Stopped } else { Ended::Left };
        }
        last = look(pc);
        match last {
            Found::Closed => free += 1,
            Found::Open => return Ended::WindowOpened,
            // Another one is never asked: the person said yes to the one before.
            Found::Background(now) if now != seen => return Ended::CameBack,
            _ => free = 0,
        }
        if free == SETTLED {
            return Ended::Closed;
        }
        pc.wait(STEP);
    }
    match last {
        _ if !asked => Ended::NotAsked,
        Found::Background(_) => Ended::Stays,
        _ => Ended::Unclear,
    }
}

/// The button beside "Microsoft Edge is still running in the background".
pub const BUTTON: &str = "End Edge's background part...";
/// Beside the button while the ability is off.
pub const NOT_YET: &str = "Mister Cleaner can't end it yet.";

/// The question's words. It is asked every time; no answer is remembered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    /// What stays now, what ends, what may be lost, and what doesn't change.
    pub lines: Vec<String>,
    pub leave: &'static str,
    pub end: &'static str,
}

impl Question {
    /// `files` and `bytes`: what stays while Edge runs.
    pub fn new(files: u64, bytes: u64) -> Question {
        let (n, stay) = match files {
            1 => ("1 file".to_string(), "stays"),
            n => (format!("{} files", count_text(n)), "stay"),
        };
        Question {
            title: "End Microsoft Edge's background part?",
            lines: vec![
                format!(
                    "Edge has no window open, but a part of it still runs and uses its files. While \
                     it does, {n} ({}) {stay}.",
                    size_text(bytes)
                ),
                "Until you open Edge again, its web apps show no notifications. Websites that keep \
                 you signed in only while Edge runs may sign you out."
                    .into(),
                "An Edge that a program uses without a window, for an automated task for example, \
                 looks the same: its work would end too."
                    .into(),
                "Mister Cleaner asks Edge to end and never forces it. No setting of Edge is changed."
                    .into(),
                "To stop Edge from staying in the background, search Edge's settings for \"startup \
                 boost\" and \"background\"."
                    .into(),
            ],
            leave: "Leave Edge running",
            end: "End it",
        }
    }
}

/// While [`end`] waits.
pub const WAITING: &str = "Waiting for Microsoft Edge to end...";

impl Ended {
    /// What the page says after it. None when there is nothing to say.
    pub fn words(self) -> Option<&'static str> {
        Some(match self {
            Ended::Closed => "Microsoft Edge has ended. Its files can be cleaned now.",
            Ended::WindowOpened => {
                "An Edge window is open, so its files stay. Close Edge, then look again."
            }
            Ended::Stays => {
                "Microsoft Edge was asked to end but still runs, so its files stay. Mister Cleaner \
                 doesn't force it. Edge's settings can switch its background part off: search them \
                 for \"startup boost\" and \"background\"."
            }
            Ended::CantAsk => {
                "Windows can't ask Microsoft Edge's background part to end, so its files stay. \
                 Edge's settings can switch it off: search them for \"startup boost\" and \
                 \"background\"."
            }
            Ended::Unclear => {
                "Microsoft Edge was asked to end, but Mister Cleaner can't tell whether it did, or \
                 another program uses its files now. Its files stay. Look again."
            }
            Ended::CameBack => {
                "Microsoft Edge ended and started again in the background by itself, so its files \
                 stay. Edge's settings can switch this off: search them for \"startup boost\"."
            }
            Ended::NotAsked => {
                "Mister Cleaner couldn't tell what Microsoft Edge is doing now, so it didn't ask it \
                 to end. Its files stay. Look again."
            }
            Ended::Stopped => {
                "You stopped waiting. Microsoft Edge was asked to end and may still do so; until \
                 then its files stay."
            }
            Ended::Off => NOT_YET,
            Ended::Left => return None,
        })
    }

    /// Edge's files may go now: the page looks anew before it cleans.
    pub fn look_again(self) -> bool {
        self == Ended::Closed
    }
}

#[cfg(test)]
mod tests;
