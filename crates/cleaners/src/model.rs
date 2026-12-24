//! One item model for every definition source.

use std::time::Duration;

use crate::kinds::ItemKind;
use crate::registry::RegKey;
use crate::sources::Source;

/// One checkbox of Custom Clean: "Cache" of "Microsoft Edge", or a Winapp2 entry.
#[derive(Clone, Debug)]
pub struct Item {
    /// Stable id: `bleachbit/microsoft_edge/cache`, `cleanerml/paintnet/mru`,
    /// `winapp2/Google Chrome Caches`.
    pub id: String,
    pub source: Source,
    /// The definition file it came from, inside the crate's `data/` folder.
    pub file: &'static str,
    /// The application, or the heading it shows under: "Microsoft Edge", "Games".
    pub application: String,
    /// The item's own name: "Cache", "Google Chrome Caches".
    pub name: String,
    pub description: Option<String>,
    /// Safe, a loss, or not offered. An item read from a file alone goes by whether the file
    /// warns; [`crate::Definitions`] holds the vendored ones as [`crate::kinds`] sorts them.
    pub kind: ItemKind,
    /// Nobody has read what it deletes ([`crate::kinds`]): Run Cleaner has to refuse it.
    pub unread: bool,
    /// What to say before it is ticked: for an item that loses something, the sentence that says
    /// what ([`Item::loses`]); for a safe one, what is good to know ([`Item::note`]).
    pub warning: Option<String>,
    /// Only files and folders nobody made or changed for this long.
    pub min_age: Option<Duration>,
    /// Ticked by default, where its kind allows it ([`Item::starts_ticked`]). Every vendored
    /// definition is off by default; the Custom Clean page's own defaults ([`crate::page`])
    /// decide what starts ticked.
    pub default_on: bool,
    /// The Windows versions it applies to.
    pub windows: WindowsRange,
    /// The item shows only when one of these is found (none: always).
    pub detect: Vec<Detect>,
    /// The programs its definition says to close first, as file names (`firefox.exe`; BleachBit's
    /// `<running>`): cleaning under a running one can fail or damage what it has open. Winapp2
    /// names none. Not shown yet; for Run Cleaner to warn with. It proves nothing about files: a
    /// database is still opened to see whether it is in use.
    pub close_first: Vec<String>,
    /// What it cleans.
    pub rules: Vec<Rule>,
    /// The line each rule was read from, in the same order (`FileKey3=%AppData%\A|*.log`): how a
    /// rule to leave out is named ([`crate::kinds`]). Winapp2 only; the other files number nothing.
    pub lines: Vec<String>,
    /// What it must leave alone, inside what it cleans.
    pub excludes: Vec<Exclude>,
}

impl Item {
    /// Whether its check box starts ticked: never when something is lost.
    pub fn starts_ticked(&self) -> bool {
        self.default_on && self.kind == ItemKind::Safe
    }

    /// What the person loses, in a sentence: Run Cleaner has to ask first. `None` for a safe item.
    pub fn loses(&self) -> Option<&str> {
        (self.kind != ItemKind::Safe)
            .then_some(self.warning.as_deref())
            .flatten()
    }

    /// What is good to know about a safe item, in a sentence.
    pub fn note(&self) -> Option<&str> {
        (self.kind == ItemKind::Safe)
            .then_some(self.warning.as_deref())
            .flatten()
    }
}

/// A Windows version, as `major.minor` (6.1 is Windows 7, 10.0 is 10 and 11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WinVer(pub u32, pub u32);

/// The versions an item applies to; both ends included, `None` means open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowsRange {
    pub min: Option<WinVer>,
    pub max: Option<WinVer>,
}

impl WindowsRange {
    pub fn contains(&self, v: WinVer) -> bool {
        self.min.is_none_or(|m| v >= m) && self.max.is_none_or(|m| v <= m)
    }
}

/// How an item finds that its application is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detect {
    /// A registry key exists.
    RegistryKey(RegKey),
    /// A file or folder exists (a path pattern, with variables and wildcards).
    Path(String),
    /// A named check of Winapp2's (`DET_CHROME`); not evaluated yet, so it counts as found.
    Special(String),
}

/// One thing an item cleans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Rule {
    Files(FileRule),
    /// A registry key (with its sub-keys) or, with a name, one value of it.
    Registry {
        key: RegKey,
        value: Option<String>,
    },
    /// An edit inside a file (BleachBit's `chrome.history`, `json`, `sqlite.vacuum`, `cookie`
    /// and the others): Analyze names it, the change engine will need its own handler.
    InFile {
        command: String,
        path: String,
        /// What it edits there: the definition's other attributes, as it writes them.
        details: String,
    },
}

impl Rule {
    /// The part of an item's job that nothing does yet, as the page names it; none for a rule that
    /// can be carried out: files and registry entries. An edit inside a file has no code yet: the
    /// change that writes the code for one of these commands takes it out of here.
    pub fn not_built(&self) -> Option<&'static str> {
        let Rule::InFile { command, .. } = self else {
            return None;
        };
        Some(match command.as_str() {
            "cookie" => "the cookies themselves",
            "chrome.history" | "mozilla.url.history" => "the list of pages you visited",
            "chrome.favicons" | "mozilla.favicons" => "the websites' icons",
            "chrome.autofill" => "what you typed into forms",
            "sqlite.vacuum" => "making the databases smaller",
            "json" => "what is noted among the settings",
            _ => "what is inside a file it doesn't delete",
        })
    }
}

/// Files (and maybe folders) in one folder pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRule {
    /// The folder, as the definition writes it (variables and wildcards).
    pub folder: String,
    /// The names to take in it; empty means every name.
    pub names: Vec<String>,
    /// Also in every sub-folder (never through a junction or link).
    pub recurse: bool,
    /// Which folders go too, once empty.
    pub folders: FolderPolicy,
    /// Only files, or only folders.
    pub only: Option<EntryKind>,
    /// BleachBit's regular-expression filters.
    pub filter: RegexFilter,
    /// Empty the file instead of deleting it (BleachBit's `truncate`).
    pub truncate: bool,
    pub dialect: crate::pattern::Dialect,
}

/// Folders a file rule removes, each one only once it is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderPolicy {
    /// None.
    Keep,
    /// The folders in `folder` whose name matches (BleachBit's `file` and `glob`).
    Matching,
    /// Every sub-folder (BleachBit's `walk.all`).
    Subfolders,
    /// Every sub-folder and `folder` itself (BleachBit's `walk.top`, Winapp2's `REMOVESELF`).
    SubfoldersAndSelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
}

/// BleachBit's filters, Python regular expressions searched (not anchored) in the name
/// (`regex`, `nregex`) or the whole path (`wholeregex`, `nwholeregex`); `n` means "must not".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegexFilter {
    pub regex: Option<String>,
    pub nregex: Option<String>,
    pub wholeregex: Option<String>,
    pub nwholeregex: Option<String>,
}

impl RegexFilter {
    pub fn is_empty(&self) -> bool {
        self.regex.is_none()
            && self.nregex.is_none()
            && self.wholeregex.is_none()
            && self.nwholeregex.is_none()
    }

    pub fn patterns(&self) -> impl Iterator<Item = &String> {
        [
            &self.regex,
            &self.nregex,
            &self.wholeregex,
            &self.nwholeregex,
        ]
        .into_iter()
        .flatten()
    }
}

/// What an item leaves alone (Winapp2's `ExcludeKey`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exclude {
    /// Files in `folder` (not below) whose name matches one of `names` (empty: all).
    Files { folder: String, names: Vec<String> },
    /// Everything in and below `folder` whose name matches one of `names` (empty: all).
    Tree { folder: String, names: Vec<String> },
    /// A registry key, or one value of it.
    Registry { key: RegKey, value: Option<String> },
}
