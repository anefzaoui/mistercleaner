//! What a fix of the chosen issues is told and tells (#20): which entries it may take out, what
//! became of each, and what an undo did. The page knows only these.
//!
//! Only the account's own entries are fixed. Everyone's need an administrator's rights, which
//! come with a helper of their own (#217): an [`Order`] can't hold one.
//!
//! The page orders through a [`Fixer`] and never sees the change engine. No build people get can
//! fix anything yet: the work over the engine ([`work`]) is built for tests only, and debug and
//! `dev` builds have the stand-in ([`demo`]), which works on the made-up PC.

#[cfg(any(test, debug_assertions, feature = "dev"))]
pub mod demo;
#[cfg(test)]
mod work;

use mcl_registry::{Check, Entry, Finding, Pc};

/// What the page orders. Each order returns at once; its answer comes as [`News`] with the
/// number the order had. The page gives the next order when the last has been answered.
pub trait Fixer {
    /// Why it can't fix anything in this copy of the program, in words for the person.
    fn off(&self) -> Option<&'static str>;
    /// The PC it works on, when that isn't this one.
    fn pc(&self) -> Option<Box<dyn Pc + Send>>;
    /// Judges each entry again. Nothing is changed.
    fn look(&mut self, order: u64, entries: Order);
    /// Writes the entries to a `.reg` file in Documents: all of them, or no file.
    fn back_up(&mut self, order: u64, entries: Order);
    /// Takes the entries out, each compared again right before.
    fn fix(&mut self, order: u64, entries: Order);
    /// Puts back what these fixes took out, the last first.
    fn undo(&mut self, order: u64, runs: Vec<u64>);
    /// Ends the fix after the entry it is at.
    fn stop(&mut self, order: u64);
    /// How many entries the fix under way has dealt with; never waits.
    fn progress(&self) -> usize;
    /// What came since the last call, and the number of the order it answers.
    fn news(&mut self) -> Option<(u64, News)>;
}

/// What a fixer tells the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Looked {
        /// For each entry, in the order given: none when it can be fixed, else why it can't.
        entries: Vec<Option<Became>>,
        /// The name the backup file would get.
        file: String,
    },
    /// The file's name, or none when it couldn't be written whole.
    BackedUp(Option<String>),
    Fixed(Fixed),
    PutBack(PutBack),
    /// The order wasn't started: nothing was changed, for sure.
    Failed(Failed),
}

/// Why an order wasn't started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Another page, or another Mister Cleaner, is changing something.
    Busy,
    Inside,
}

impl Failed {
    pub fn text(self) -> &'static str {
        match self {
            Failed::Busy => {
                "Mister Cleaner is changing something else. Nothing was done here; try again after."
            }
            Failed::Inside => "It couldn't start. Nothing was changed; the log has the details.",
        }
    }
}

/// The entries to take out: the account's own, as the scan read them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order(Vec<Finding>);

impl Order {
    /// Those of `findings` that can be ordered, and how many are everyone's and stay.
    pub fn of(findings: impl IntoIterator<Item = Finding>) -> (Order, usize) {
        let (everyones, own): (Vec<_>, Vec<_>) = findings.into_iter().partition(Finding::everyones);
        (Order(own), everyones.len())
    }

    pub fn entries(&self) -> &[Finding] {
        &self.0
    }

    /// Whether a copy of these shows names of programs the person ran.
    pub fn tells_programs(&self) -> bool {
        self.0.iter().any(|f| f.check == Check::MuiCache)
    }
}

/// What became of an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Became {
    /// It is out, and can be put back.
    Fixed,
    /// A key of which only a part went, or nobody knows how much: undo puts the rest back.
    Partly,
    /// It wasn't there any more: something else took it out.
    Gone,
    Left(Why),
    /// The fix ended before its turn.
    NotReached,
}

/// Why an entry stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Another content, or what it names is there again.
    Changed,
    Unread,
    /// The person excluded it.
    Excluded,
    /// It is Mister Cleaner's own.
    Own,
    /// Another entry of the same fix holds it.
    Overlaps,
    /// It is as it was, but it couldn't be taken out safely.
    Refused,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Changed => "It changed since the scan.",
            Why::Unread => "It couldn't be read again.",
            Why::Excluded => "You excluded it.",
            Why::Own => "It is Mister Cleaner's own.",
            Why::Overlaps => "It is part of another entry of this fix.",
            Why::Refused => "Mister Cleaner couldn't take it out safely.",
        }
    }
}

/// Why a fix ended before its last entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// By the person.
    Stopped,
    /// What an undo needs couldn't be saved (a full disk).
    NoCopy,
    /// The change engine couldn't go on.
    Engine,
}

/// What a fix did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    /// Its number, for the undo.
    pub run: u64,
    /// For each entry of the order, in its order.
    pub became: Vec<Became>,
    pub ended: Option<Ended>,
}

impl Fixed {
    pub fn count(&self, became: Became) -> usize {
        self.became.iter().filter(|b| **b == became).count()
    }

    /// Whether an undo has anything to put back.
    pub fn can_undo(&self) -> bool {
        self.count(Became::Fixed) + self.count(Became::Partly) > 0
    }
}

/// What an undo did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PutBack {
    pub back: usize,
    /// The entries that stay out, by name, and why.
    pub out: Vec<(String, StaysOut)>,
}

/// Why an entry wasn't put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaysOut {
    /// Something is in its place again: it is left as it is.
    InPlace,
    /// Its kept copy is gone.
    NoCopy,
    OtherAccount,
    Refused,
}

impl StaysOut {
    pub fn text(self) -> &'static str {
        match self {
            StaysOut::InPlace => "something is in its place again, and that was left as it is.",
            StaysOut::NoCopy => "Mister Cleaner's own copy of it is gone.",
            StaysOut::OtherAccount => "it belongs to another account.",
            StaysOut::Refused => "Windows didn't let Mister Cleaner put it back.",
        }
    }
}

/// An entry as a result names it: its key, and its value's name.
pub fn name(entry: &Entry) -> String {
    match entry {
        Entry::Value { key, name, .. } if name.is_empty() => format!("{key}, (Default)"),
        Entry::Value { key, name, .. } => format!("{key}, {name}"),
        Entry::Key { key, .. } => key.to_string(),
    }
}
