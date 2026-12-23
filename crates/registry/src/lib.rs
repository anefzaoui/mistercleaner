//! The Registry section's own part (#20): what counts as left behind by a removed program, and
//! why. No call to Windows: a PC is asked through [`Pc`], and nothing here changes one.
//!
//! - An entry is listed only when Windows says that what it names isn't there ([`There::Missing`]).
//!   "It couldn't be looked at" is never "missing".
//! - It is [proven](Finding::proven), and so ticked at first, only without a [`Doubt`].
//! - A finding holds the entry exactly as it was read. [`again`] reads and judges it once more,
//!   for right before a fix.
//!
//! The entries are written by any program: no text in them is trusted.

#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod rules;
mod text;

#[cfg(test)]
mod tests;

use mcl_changes::{Change, NamedValue, RegKey, RegRoot, RegTree, RegValue};

/// What Windows says about a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    /// Something is there.
    Here,
    /// Surely nothing is there: Windows says so.
    Missing,
    /// Not known: no right to look, a drive that isn't plugged in or on another computer, kept
    /// online only, no whole path.
    Unknown,
}

/// A key or its content couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What is directly in a key. A key that isn't there has nothing in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed<T> {
    pub items: Vec<T>,
    /// How many were left out since their name isn't valid Unicode, or they couldn't be read.
    pub odd: usize,
    /// There are more than are read.
    pub cut: bool,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Listed {
            items: Vec::new(),
            odd: 0,
            cut: false,
        }
    }
}

/// What the rules ask of a PC. Reading only. No link key is followed.
pub trait Pc {
    /// Whether 32-bit programs have a registry view of their own (64-bit Windows).
    fn two_views(&self) -> bool;
    /// Windows' own folder (`C:\Windows`).
    fn windows(&self) -> Option<String>;
    /// `text` with its `%variables%` filled in, as far as they are known.
    fn expand(&self, text: &str) -> String;
    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread>;
    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread>;
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread>;
    /// The key with all that is under it; none when it isn't there, `Err` when a part of it
    /// can't be read.
    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread>;
    /// What is at a path. A folder counts as something.
    fn at(&self, path: &str) -> There;
    /// What a command line starts; for `rundll32` the library it is given.
    fn program(&self, command: &str) -> There;
}

/// The checks of the first step. The page has more, which aren't made yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Check {
    SharedDlls,
    FileExtensions,
    Applications,
    AppPaths,
    Startup,
    MuiCache,
}

impl Check {
    pub const ALL: [Check; 6] = [
        Check::SharedDlls,
        Check::FileExtensions,
        Check::Applications,
        Check::AppPaths,
        Check::Startup,
        Check::MuiCache,
    ];
}

/// Why an entry whose file is missing isn't proven to be left behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// Of a kind that is never ticked by itself: it does no harm.
    Harmless,
    /// It names a folder of Windows' own.
    Windows,
    /// It names another drive than Windows': today that may be another disk.
    OtherDrive,
    /// Its path may stand for another folder than it seems to.
    OddPath,
    /// A part of the entry leads somewhere, or may.
    InUse,
}

/// What a fix would take out, exactly as it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Value {
        key: RegKey,
        name: String,
        value: RegValue,
    },
    Key {
        key: RegKey,
        tree: RegTree,
    },
}

impl Entry {
    pub fn key(&self) -> &RegKey {
        match self {
            Entry::Value { key, .. } | Entry::Key { key, .. } => key,
        }
    }
}

/// An entry that leads nowhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub check: Check,
    pub entry: Entry,
    /// What it names: a path, an extension, a program. As the entry has it.
    pub data: String,
    pub doubt: Option<Doubt>,
}

impl Finding {
    /// Surely left behind: ticked at first.
    pub fn proven(&self) -> bool {
        self.doubt.is_none()
    }

    /// Whether it is everyone's on the PC, so only an administrator can take it out.
    pub fn everyones(&self) -> bool {
        self.entry.key().root != RegRoot::CurrentUser
    }

    /// Its fix, for the change engine.
    pub fn change(&self) -> Change {
        match &self.entry {
            Entry::Value { key, name, .. } => Change::DeleteValue {
                key: key.clone(),
                name: name.clone(),
            },
            Entry::Key { key, .. } => Change::DeleteKey { key: key.clone() },
        }
    }
}

/// How far a scan is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub check: Check,
    /// Entries of this check looked at so far, and how many are known by now.
    pub done: usize,
    pub of: usize,
}

/// What a scan found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// Keys that couldn't be read.
    pub unread: Vec<RegKey>,
    /// Entries whose name isn't valid Unicode, or that couldn't be read.
    pub odd: usize,
    /// Keys with more entries than are read.
    pub cut: Vec<RegKey>,
    /// It was stopped; the findings up to then are here.
    pub stopped: bool,
}

/// Looks through the places of `checks`. `on` hears how far it is, and stops it with `false`.
pub fn scan(pc: &dyn Pc, checks: &[Check], on: &mut dyn FnMut(Progress) -> bool) -> Report {
    let mut report = Report::default();
    for check in Check::ALL.into_iter().filter(|c| checks.contains(c)) {
        if !rules::look(check, pc, on, &mut report) {
            report.stopped = true;
            break;
        }
    }
    report
}

/// What became of a finding since the scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Again {
    /// The entry is the same, and still leads nowhere for the same reasons.
    Same,
    /// The entry is another now, or what it names is there: it is left.
    Changed,
    /// The entry isn't there any more.
    Gone,
    /// It couldn't be read again: it is left.
    Unread,
}

/// Reads and judges the entry of `finding` once more.
pub fn again(pc: &dyn Pc, finding: &Finding) -> Again {
    match rules::again(finding, pc) {
        Err(Unread) => Again::Unread,
        Ok(None) => Again::Gone,
        Ok(Some(now)) if now.as_ref() == Some(finding) => Again::Same,
        Ok(Some(_)) => Again::Changed,
    }
}
