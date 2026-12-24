//! The Registry section's own part (#20): what counts as left behind by a removed program, and
//! why. No call to Windows: a PC is asked through [`Pc`], and nothing here changes one.
//!
//! - An entry is listed only when Windows says that what it names isn't there ([`There::Missing`]).
//!   "It couldn't be looked at" is never "missing".
//! - It is [proven](Finding::proven), and so ticked at first, only when everything in it was
//!   understood and is surely gone; otherwise it has a [`Doubt`]. One place decides that
//!   (`proof.rs`).
//! - A finding holds the entry exactly as it was read. [`again`] reads and judges it once more,
//!   for right before a fix.
//!
//! The entries are written by any program: no text in them is trusted.

mod classes;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod files;
mod proof;
mod real;
mod rules;
mod text;

#[cfg(test)]
mod tests;

pub use real::real_key;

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

/// What the rules ask of a PC. Reading only. No link key is followed: a key behind one is
/// [`Unread`]. `HKCU\Software\Classes` is such a link on every Windows, and so is the way to the
/// classes of 32-bit programs, so [`scan`] and [`again`] ask for the key a link leads to by its
/// own name ([`real_key`]).
pub trait Pc {
    /// Whether 32-bit programs have a registry view of their own (64-bit Windows).
    fn two_views(&self) -> bool;
    /// Windows' own folder (`C:\Windows`).
    fn windows(&self) -> Option<String>;
    /// `text` with its `%variables%` filled in, as far as they are known.
    fn expand(&self, text: &str) -> String;
    /// The key that `HKCU\Software\Classes` leads to: `HKU\<SID>_Classes`.
    fn account_classes(&self) -> Result<RegKey, Unread>;
    /// Whether the account's settings go with it to other PCs (a roaming profile), or nobody can
    /// tell.
    fn roams(&self) -> bool;
    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread>;
    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread>;
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread>;
    /// The key with all that is under it; none when it isn't there, `Err` when a part of it
    /// can't be read.
    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread>;
    /// What is at a path. A folder counts as something, and so does what is kept online only.
    /// [`There::Missing`] is only what Windows surely says isn't there. Another computer, a drive
    /// that isn't plugged in, a place that can't be looked at, and text that is no whole path or
    /// is too long are [`There::Unknown`]. So is a place behind a link to another drive than the
    /// text names: another disk may have that drive's letter today, and the text doesn't show it.
    fn at(&self, path: &str) -> There;
    /// What a command line starts, judged as [`Pc::at`] judges a path; for `rundll32` the library
    /// it is given. A line without quotes is tried with each end its program's path can have, as
    /// Windows does. A bare name that isn't found is [`There::Unknown`], never missing: Windows
    /// may look for it in more folders than are known here.
    fn program(&self, command: &str) -> There;
}

/// The checks, in the page's order. The page has more, which aren't made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Check {
    SharedDlls,
    FileExtensions,
    Classes,
    TypeLibraries,
    Applications,
    Fonts,
    AppPaths,
    HelpFiles,
    Startup,
    MuiCache,
}

impl Check {
    pub const ALL: [Check; 10] = [
        Check::SharedDlls,
        Check::FileExtensions,
        Check::Classes,
        Check::TypeLibraries,
        Check::Applications,
        Check::Fonts,
        Check::AppPaths,
        Check::HelpFiles,
        Check::Startup,
        Check::MuiCache,
    ];
}

/// Why an entry isn't proven to be left behind, so it isn't ticked by itself. Of several the first
/// here is the one that is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    /// Of a kind that is never ticked by itself.
    Harmless,
    /// Any program can ask for it by its number, and may bring its file back.
    Shared,
    /// A path may stand for another folder than it seems to, or end in another place.
    OddPath,
    /// It names a place that can be Windows' own.
    Windows,
    /// It names another drive than Windows'.
    OtherDrive,
    /// The account's settings go with it to other PCs, where the program may be.
    Roaming,
    /// A part of the entry leads somewhere, or may.
    InUse,
    /// Only the uninstaller is known, not where the program was.
    NoFolder,
    /// It holds something whose meaning isn't sure.
    NotUnderstood,
}

impl Doubt {
    pub const ALL: [Doubt; 9] = [
        Doubt::Harmless,
        Doubt::Shared,
        Doubt::OddPath,
        Doubt::Windows,
        Doubt::OtherDrive,
        Doubt::Roaming,
        Doubt::InUse,
        Doubt::NoFolder,
        Doubt::NotUnderstood,
    ];

    /// The reason in words, for the person.
    pub fn reason(self) -> &'static str {
        match self {
            Doubt::Harmless => "it does no harm.",
            Doubt::Shared => "another program may still ask for it.",
            Doubt::OddPath => "its path may mean another place.",
            Doubt::Windows => "it names a place that can be Windows' own.",
            Doubt::OtherDrive => "another disk may have that drive letter today.",
            Doubt::Roaming => "your account takes it to other PCs, where the program may be.",
            Doubt::InUse => "a part of it may still be used.",
            Doubt::NoFolder => "it doesn't say where the program was.",
            Doubt::NotUnderstood => "it holds something Mister Cleaner doesn't understand.",
        }
    }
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
    let pc = &real::Real(pc);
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
    match rules::again(finding, &real::Real(pc)) {
        Err(Unread) => Again::Unread,
        Ok(None) => Again::Gone,
        Ok(Some(now)) if now.as_ref() == Some(finding) => Again::Same,
        Ok(Some(_)) => Again::Changed,
    }
}
