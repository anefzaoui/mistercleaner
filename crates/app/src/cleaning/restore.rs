//! The restore point before a clean (#152): when Windows is asked for one, what the page shows while
//! it is made, what a refusal means, and what the person reads. The change engine makes it
//! (`mcl_changes`); nothing here asks Windows anything.
//!
//! **When.** Only for what belongs to the computer ([`wanted`]): a point holds Windows' own files and
//! registry, and takes an administrator. A clean of the person's own files has the engine's undo and
//! no point. One is asked for in a clean, before anything is changed: the computer's part goes
//! first, so that "no" to going on without a point leaves the person's files alone too.
//!
//! **How long.** Seconds on a fast disk, nine minutes were seen on a slow one, and with everything as
//! slow as it is waited for, about fifty. So the page always shows how long it has taken and a Cancel,
//! and after [`SLOW`] also offers to go on without ([`waiting`]). That takes two steps: cancel
//! ([`RunProgress::cancel`]), and once the batch has ended, run the same preview with
//! [`RunProgress::without_restore_point`]. A point that was being made isn't cut; Mister Cleaner
//! tries to remove it later. That can take minutes, and the second run doesn't wait for it: the page
//! shows [`beside`] with that run and its result.
//!
//! **Refused.** Windows makes one a day (a setting, so the newest point's age is looked at); System Restore can be off, or have no room. [`Refused`] says
//! which, [`Refused::next`] whether the person has to be asked, [`Question`] in what words. Not
//! cleaning is chosen beforehand, and no answer is remembered. [`page_ask`] carries the question
//! from the engine's thread to the page and the answer back.
//!
//! **After.** [`told`] and [`told_cancelled`].

use std::sync::mpsc;
use std::time::Duration;

use mcl_changes::{Ask, CancelledPoint, ErrorKind, RestorePointRecord, RunStage, SysError};

use crate::win32::changes::{
    RESTORE_POINT_NOT_LISTED, RESTORE_POINT_SKIPPED, newest_restore_point_age,
    restore_point_may_exist,
};

/// Whether a clean gets a restore point: when it changes something of the computer's, `computers`
/// files and registry entries. How many are the person's own makes no difference.
pub fn wanted(computers: u64) -> bool {
    computers > 0
}

/// In the question before a clean that gets one.
pub const FIRST: &str = "Windows is asked for a restore point first, as some of this belongs to \
                         Windows. That can take several minutes.";

/// From then on the page says that the disk is slow, and offers to go on without the point.
pub const SLOW: Duration = Duration::from_secs(90);

/// What the page shows while the point is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    /// What is being done. A screen reader is told when it changes.
    pub line: &'static str,
    /// "2 minutes 10 seconds so far."
    pub time: String,
    /// Under it, once it takes long.
    pub slow: Option<&'static str>,
    /// Whether [`GO_ON`] is offered, beside Cancel.
    pub go_on: bool,
}

pub const GO_ON: &str = "Clean without one";

/// While `stage` lasts, `elapsed` since the clean began. None once the changes are being made: then
/// there is no going back to the point, and the page shows how far the clean is.
pub fn waiting(stage: RunStage, elapsed: Duration) -> Option<Waiting> {
    let line = match stage {
        RunStage::Asking => "Asking Windows for a restore point...",
        RunStage::Making => "Windows is making a restore point...",
        RunStage::Listing => "Waiting until the restore point is in Windows' list...",
        RunStage::Changing => return None,
    };
    let slow = elapsed >= SLOW;
    Some(Waiting {
        line,
        time: format!("{} so far.", time(elapsed)),
        slow: slow.then_some(
            "Windows needs long for it, as it does on a slow disk. Nothing has been cleaned yet. If \
             you clean without it, Windows may still finish it meanwhile.",
        ),
        go_on: slow,
    })
}

fn time(t: Duration) -> String {
    let counted = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let (minutes, seconds) = (t.as_secs() / 60, t.as_secs() % 60);
    match (minutes, seconds) {
        (0, s) => counted(s, "second"),
        (m, 0) => counted(m, "minute"),
        (m, s) => format!("{} {}", counted(m, "minute"), counted(s, "second")),
    }
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Why there is no restore point to count on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refused {
    /// It made one in the last 24 hours, and makes no second one (Windows 8 and later).
    OneADay,
    /// It made none, as its newest is recent enough for this PC's setting, but that one is older
    /// than 24 hours, or its age can't be read.
    Older,
    /// System Restore is switched off.
    Off,
    /// System Restore stands still, as the disk is nearly full.
    NoRoom,
    /// Windows runs in safe mode.
    SafeMode,
    /// This Windows has no System Restore.
    NotThere,
    /// An earlier point isn't finished: Windows wasn't asked, or had no turn for it.
    Busy,
    /// Windows numbered one that didn't come into its list in time: it may still come.
    NotListed,
    /// Windows was asked, and whether it made one can't be told.
    NotKnown,
    /// Any other error.
    Failed,
}

/// What a refusal leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The clean goes on, and its result says why there is no new point.
    GoOn,
    /// The person decides ([`Question`]).
    Ask,
}

impl Refused {
    /// By the engine's kinds, Windows' own codes (`STATEMGRSTATUS`) and the texts `win32/changes.rs`
    /// has for what comes without a code. `newest`: how long ago the newest point in Windows' list
    /// was made; only asked when Windows skipped this one.
    pub fn of(error: &SysError, newest: impl FnOnce() -> Option<Duration>) -> Refused {
        // winerror.h.
        const ERROR_BAD_ENVIRONMENT: i64 = 10;
        const ERROR_DISK_FULL: i64 = 112;
        const ERROR_TIMEOUT: i64 = 1460;
        // First: a code that came with it says why the list or the end failed, not that there is
        // no point.
        if restore_point_may_exist(error) {
            return Refused::NotKnown;
        }
        match (error.kind, error.code) {
            (ErrorKind::Disabled, _) => Refused::Off,
            // With a code it is Windows' answer (ERROR_NOT_SUPPORTED), from a System Restore.
            (ErrorKind::Unsupported, None) => Refused::NotThere,
            (ErrorKind::InUse, _) | (_, Some(ERROR_TIMEOUT)) => Refused::Busy,
            (_, Some(ERROR_DISK_FULL)) => Refused::NoRoom,
            (_, Some(ERROR_BAD_ENVIRONMENT)) => Refused::SafeMode,
            _ if error.detail == RESTORE_POINT_SKIPPED => match newest() {
                Some(age) if age < DAY => Refused::OneADay,
                _ => Refused::Older,
            },
            _ if error.detail.starts_with(RESTORE_POINT_NOT_LISTED) => Refused::NotListed,
            _ => Refused::Failed,
        }
    }

    /// With a point of the last 24 hours there is one to go back to, and asking on every second clean
    /// of a day would only teach people to say yes. Any other refusal leaves none for sure.
    pub fn next(self) -> Next {
        match self {
            Refused::OneADay => Next::GoOn,
            _ => Next::Ask,
        }
    }

    /// Why, as a sentence.
    pub fn why(self) -> &'static str {
        match self {
            Refused::OneADay => {
                "Windows made no new restore point, as it already has one from the last 24 hours."
            }
            Refused::Older => {
                "Windows made no new restore point. The newest it has may be more than a day old."
            }
            Refused::Off => "System Restore is switched off on this PC.",
            Refused::NoRoom => "The disk is too full for a restore point.",
            Refused::SafeMode => "Windows makes no restore points in safe mode.",
            Refused::NotThere => "This Windows has no System Restore.",
            Refused::Busy => "Windows may still be at work on an earlier restore point.",
            Refused::NotListed => {
                "Windows didn't finish the restore point in time. It may still appear later."
            }
            Refused::NotKnown => "It isn't known whether Windows made the restore point.",
            Refused::Failed => "Windows couldn't make a restore point.",
        }
    }

    /// What the person can do about it, where there is something.
    fn help(self) -> Option<&'static str> {
        match self {
            Refused::Off => Some(
                "To switch it on, search the Start menu for \"restore point\". Mister Cleaner \
                 doesn't change that setting.",
            ),
            Refused::NoRoom => Some("With more free room on the disk Windows makes them again."),
            Refused::SafeMode => Some("Start Windows normally to have one."),
            Refused::Busy => Some("You can try again in a few minutes."),
            Refused::NotListed | Refused::NotKnown => Some(
                "You can try again in a few minutes. If you clean now and it appears later, it may \
                 hold this PC as it was in the middle of the clean.",
            ),
            Refused::OneADay | Refused::Older | Refused::NotThere | Refused::Failed => None,
        }
    }
}

/// "Clean without a restore point?" Nothing has been changed when it is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: &'static str,
    pub lines: Vec<&'static str>,
    /// Chosen beforehand.
    pub no: &'static str,
    pub yes: &'static str,
}

impl Question {
    /// `kept`: the clean keeps its files for an undo, and doesn't delete them at once.
    pub fn new(refused: Refused, kept: bool) -> Question {
        let mut lines = vec![refused.why()];
        lines.extend(refused.help());
        lines.push("Nothing has been cleaned yet.");
        lines.push(if kept {
            "You can undo this clean in Mister Cleaner without a restore point. A restore point also \
             helps when Windows itself doesn't work any more."
        } else {
            "Files that are deleted now can't be undone, and without a restore point there is no way \
             back for Windows either."
        });
        Question {
            title: "Clean without a restore point?",
            lines,
            no: "Don't clean",
            yes: GO_ON,
        }
    }
}

/// The engine's side of the question: given to `Engine::run_with_progress`, on its thread.
pub struct PageAsk {
    questions: mpsc::Sender<Refused>,
    answers: mpsc::Receiver<bool>,
    wake: Box<dyn Fn() + Send>,
    /// The newest point's age ([`Refused::of`]).
    newest: Box<dyn Fn() -> Option<Duration> + Send>,
    /// What Windows refused with, for [`told`]: the engine's record has only a text.
    pub refused: Option<Refused>,
}

/// The page's side.
pub struct Questions {
    questions: mpsc::Receiver<Refused>,
    answers: mpsc::Sender<bool>,
}

/// Both sides. `wake` is called when there is a question: a window nobody touches draws only then.
pub fn page_ask(wake: impl Fn() + Send + 'static) -> (PageAsk, Questions) {
    page_ask_with(wake, newest_restore_point_age)
}

fn page_ask_with(
    wake: impl Fn() + Send + 'static,
    newest: impl Fn() -> Option<Duration> + Send + 'static,
) -> (PageAsk, Questions) {
    let (ask, questions) = mpsc::channel();
    let (answer, answers) = mpsc::channel();
    let page = Questions {
        questions,
        answers: answer,
    };
    let engine = PageAsk {
        questions: ask,
        answers,
        wake: Box::new(wake),
        newest: Box::new(newest),
        refused: None,
    };
    (engine, page)
}

impl Ask for PageAsk {
    /// Waits as long as the person needs. A page that is gone (the window was closed) has said no.
    fn continue_without_restore_point(&mut self, error: &SysError) -> bool {
        let refused = Refused::of(error, &self.newest);
        self.refused = Some(refused);
        if refused.next() == Next::GoOn {
            return true;
        }
        if self.questions.send(refused).is_err() {
            return false;
        }
        (self.wake)();
        self.answers.recv().unwrap_or(false)
    }
}

impl Questions {
    /// A question that came since the last look; never waits.
    pub fn waiting(&self) -> Option<Refused> {
        self.questions.try_recv().ok()
    }

    /// The person's answer to it: whether to go on. A cancelled clean is answered with no.
    pub fn answer(&self, go_on: bool) {
        // The engine's thread is gone: nobody waits for it.
        let _ = self.answers.send(go_on);
    }
}

/// What a finished clean's result says about its restore point: `record` from its report,
/// `refused` from its [`PageAsk`]. None for a clean of the person's own files.
pub fn told(record: Option<&RestorePointRecord>, refused: Option<Refused>) -> Option<String> {
    let why = refused.map(Refused::why);
    Some(match record? {
        RestorePointRecord::Made { .. } => "Windows made a restore point before the clean.".into(),
        RestorePointRecord::Cancelled { point } => told_cancelled(*point).into(),
        RestorePointRecord::Failed { continued, .. } => match (continued, why) {
            // The sentence says that there is one to go back to.
            (true, Some(why)) if refused == Some(Refused::OneADay) => why.into(),
            // There may be one.
            (true, Some(why))
                if matches!(refused, Some(Refused::NotKnown | Refused::NotListed)) =>
            {
                format!("Cleaned without a restore point to count on. {why}")
            }
            (true, Some(why)) => format!("Cleaned without a restore point. {why}"),
            (true, None) => "Cleaned without a restore point, as you chose.".into(),
            (false, Some(why)) => format!("Nothing was cleaned. {why}"),
            (false, None) => "Nothing was cleaned: there was no restore point.".into(),
        },
    })
}

/// What the page adds while a clean without a point runs, and to its result, when it follows one
/// whose point was cancelled ([`GO_ON`] during the wait): what became of that point.
pub fn beside(point: CancelledPoint) -> Option<&'static str> {
    match point {
        CancelledPoint::NotAsked | CancelledPoint::NotMade => None,
        CancelledPoint::BeingMade { .. } => Some(
            "Windows is still finishing the restore point you didn't wait for, and Mister Cleaner \
             then tries to remove it. Don't go back to it: it may hold this PC as it was in the \
             middle of the clean.",
        ),
        CancelledPoint::Made { .. } => Some("The restore point was made after all, and stays."),
        CancelledPoint::Unknown { .. } => Some(
            "It isn't known whether Windows made the restore point you didn't wait for. Don't go \
             back to it: it may hold this PC as it was in the middle of the clean.",
        ),
    }
}

/// What a clean cancelled before its changes says. Only what is known of the point is said.
pub fn told_cancelled(point: CancelledPoint) -> &'static str {
    match point {
        CancelledPoint::NotAsked | CancelledPoint::NotMade => {
            "Nothing was cleaned, and no restore point was made."
        }
        CancelledPoint::BeingMade { .. } => {
            "Nothing was cleaned. Windows is still finishing the restore point; after that Mister \
             Cleaner tries to remove it. It stays if Windows deleted an older one to make room."
        }
        CancelledPoint::Made { .. } => {
            "Nothing was cleaned. The restore point was made, and stays."
        }
        CancelledPoint::Unknown { .. } => {
            "Nothing was cleaned. It isn't known whether Windows made the restore point."
        }
    }
}

#[cfg(test)]
mod tests;
