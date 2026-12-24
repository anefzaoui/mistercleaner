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
pub mod work;

use mcl_registry::{Check, Entry, Finding, Pc};

use crate::cleaning::clean::{self, Cleaner, Fate, Held, Kept, Moment, Past, PastState};
use crate::tools::plain::plain;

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
    /// The earlier fixes, for the panel Custom Clean has for its cleans: the same work behind
    /// it, with orders and answers of its own. The page gives an order here only when none of the
    /// others is under way.
    fn past(&self) -> Box<dyn Cleaner>;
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
    /// The file's name, or why there is none.
    BackedUp(Result<String, NoFile>),
    Fixed(Fixed),
    PutBack(PutBack),
    /// The order wasn't started: nothing was changed, for sure.
    Failed(Failed),
}

/// Why no backup file was made. Nothing of it is left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFile {
    /// Windows wouldn't read an entry's name back the same from such a file.
    Name,
    /// It couldn't be written whole.
    Folder,
}

impl NoFile {
    pub fn text(self) -> &'static str {
        match self {
            NoFile::Name => {
                "One of these entries has a name that a backup file can't hold, so none was made and nothing was fixed."
            }
            NoFile::Folder => {
                "The backup file couldn't be written whole in your Documents folder, so nothing was fixed."
            }
        }
    }
}

/// Why an order wasn't started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Another page, or another Mister Cleaner, is changing something.
    Busy,
    Inside,
}

impl Failed {
    /// `before`: something was changed before this order, and can be undone.
    pub fn text(self, before: bool) -> &'static str {
        match (self, before) {
            (Failed::Busy, false) => {
                "Mister Cleaner is changing something else. Nothing was done here; try again after."
            }
            (Failed::Busy, true) => {
                "Mister Cleaner is changing something else. Nothing more was done here; try again after."
            }
            (Failed::Inside, false) => {
                "It couldn't start. Nothing was changed; the log has the details."
            }
            (Failed::Inside, true) => {
                "It couldn't go on. Nothing more was changed; the log has the details."
            }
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
    /// It belongs to administrators: this copy could take it out, and not put it back.
    NoWayBack,
    /// It is as it was, but it couldn't be taken out safely.
    Refused,
}

impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Changed => "It, or what is known of it, changed since the scan.",
            Why::Unread => "It couldn't be read again.",
            Why::Excluded => "You excluded it.",
            Why::Own => "It is Mister Cleaner's own.",
            Why::Overlaps => "It is part of another entry of this fix.",
            Why::NoWayBack => {
                "It belongs to administrators, so it couldn't be put back afterwards."
            }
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
    /// A later fix took the same entry, and that isn't undone yet.
    Later,
    /// Its kept copy is gone.
    NoCopy,
    OtherAccount,
    /// Only a part of it could be put back.
    Partly,
    /// A part of it is there, with something that isn't of it: neither is touched.
    Mixed,
    /// What is in its place can't be read.
    Unread,
    /// Mister Cleaner couldn't write in its own journal, so it didn't touch it.
    Notes,
    /// Its place isn't one to write in any more.
    Unsafe,
    /// By Windows.
    Refused,
}

impl StaysOut {
    /// Whether the same undo once more may do it, with nothing done by the person in between.
    pub fn again_may_do(self) -> bool {
        matches!(
            self,
            StaysOut::Partly | StaysOut::Unread | StaysOut::Notes | StaysOut::Refused
        )
    }

    pub fn text(self) -> &'static str {
        match self {
            StaysOut::InPlace => "something is in its place again, and that was left as it is.",
            StaysOut::Later => "a later fix took it too: undo that one first.",
            StaysOut::NoCopy => "Mister Cleaner's own copy of it is gone.",
            StaysOut::OtherAccount => "it belongs to another account.",
            StaysOut::Partly => "only a part of it could be put back. Undo goes on with it.",
            StaysOut::Mixed => {
                "a part of it is there, with something newer in it, and that was left as it is."
            }
            StaysOut::Unread => {
                "what is in its place couldn't be read, and that was left as it is."
            }
            StaysOut::Notes => {
                "Mister Cleaner couldn't write in its own journal, so it left it alone."
            }
            StaysOut::Unsafe => "its place isn't safe to write in any more.",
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

/// An earlier fix as the panel lists it: `fates` is what became of its entries since.
pub fn past(run: u64, at: Moment, fates: &[Fate]) -> Past {
    let count = |fate| fates.iter().filter(|f| **f == fate).count() as u64;
    let (all, kept) = (fates.len() as u64, count(Fate::Kept));
    let held = Held {
        registry: kept,
        ..Held::default()
    };
    Past {
        clean: run,
        at,
        registry: all,
        state: match (kept, count(Fate::Deleted)) {
            (0, 0) => PastState::Undone,
            (0, _) => PastState::Deleted,
            (n, _) if n == all => PastState::Kept,
            (_, 0) => PastState::PartlyUndone(held),
            _ => PastState::PartlyDeleted {
                kept: held,
                stuck: Held::default(),
            },
        },
        ..Past::default()
    }
}

/// So many entries that stay out are named in the panel; its list of entries has them all.
const NAMED: usize = 3;

/// What the undo of these fixes did, as the panel tells it: each entry that stays out by name, then
/// where else it is. Each fix comes with its backup file, when one was made.
pub fn told(fixes: &[(PutBack, Option<String>)]) -> clean::PutBack {
    let out: Vec<_> = fixes.iter().flat_map(|(p, _)| &p.out).collect();
    let kept = |why| match why {
        StaysOut::InPlace | StaysOut::Mixed => Kept::Newer,
        StaysOut::Later => Kept::Later,
        StaysOut::NoCopy => Kept::Missing,
        StaysOut::OtherAccount => Kept::OtherAccount,
        StaysOut::Unsafe => Kept::Unsafe,
        StaysOut::Notes => Kept::Unknown,
        // Windows stopped it, or didn't let it read; the notes tell which.
        StaysOut::Partly | StaysOut::Unread | StaysOut::Refused => Kept::Denied,
    };
    let mut notes: Vec<String> = out
        .iter()
        .take(NAMED)
        .map(|(name, why)| format!("{}: {}", short(name), why.text()))
        .collect();
    if out.len() > NAMED {
        let more = out.len() - NAMED;
        notes.push(format!("And {more} more: Show entries says which."));
    }
    let stays: Vec<_> = fixes.iter().filter(|(p, _)| !p.out.is_empty()).collect();
    match &stays[..] {
        [] => {}
        [(_, file)] => notes.push(in_the_file(file.as_deref())),
        _ => notes.push("The backup files of these fixes, where one was made, have them.".into()),
    }
    clean::PutBack {
        registry: fixes.iter().map(|(p, _)| p.back as u64).sum(),
        left_registry: out.iter().map(|(_, why)| (kept(*why), 1)).collect(),
        notes,
        ..clean::PutBack::default()
    }
}

/// Where an entry that stays out is besides Mister Cleaner's own copy. The file has no access
/// rights, no class, and not that a key was kept in memory only.
pub fn in_the_file(file: Option<&str>) -> String {
    match file {
        Some(file) => {
            format!("The backup file {file} in your Documents has their names and values.")
        }
        None => "No backup file was made at that fix.".into(),
    }
}

/// The most characters of an entry's own text in a sentence: a value can hold a million.
const MOST: usize = 400;

/// An entry's own text on one line, not longer than can be shown.
pub fn short(s: &str) -> String {
    let s = plain(s);
    match s.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s,
    }
}
