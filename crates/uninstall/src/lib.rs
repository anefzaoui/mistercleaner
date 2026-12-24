//! What comes after a program's own uninstaller (#21). No call to Windows: a PC is asked through
//! [`Pc`], and nothing here changes one; what is found becomes a [`mcl_changes::Change`].
//!
//! - [`before`] notes what a program has while it is installed; [`after`], once its entry is gone,
//!   lists what of it is still there, each [`Leftover`] with why it is the program's ([`Proof`])
//!   and what speaks against taking it ([`Doubt`]). One place makes a [`Level`] of the two
//!   (`level.rs`); only [`Level::Sure`] is ticked.
//! - What a program that is still installed names, holds or could mean is never listed
//!   (`others.rs`), nor a folder with a person's kind of files in it (`contents.rs`). When the
//!   other programs' entries can't all be read, nothing is listed.
//! - [`queue`]: several programs one after another, a question before each.
//! - [`entry`]: an entry's Rename and Delete.
//!
//! The entries, keys and names are written by any program: no text in them is trusted.

mod contents;
pub mod entry;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod level;
mod name;
mod others;
mod path;
pub mod queue;
mod remove;
mod search;

#[cfg(test)]
mod tests;

use mcl_changes::{NamedValue, RegKey, RegRoot, RegValue, StartType};

pub use level::{Doubt, Level, Proof};
pub use remove::{Batches, Checked, again, changes, total};
pub use search::{Before, Found, after, before};

/// The registry key that holds the installed programs' entries.
pub const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// Something couldn't be read, or not all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What Windows says is at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Real {
    /// Something is there: its path as Windows spells it, every link and short name resolved.
    Is { path: String, folder: bool },
    /// Surely nothing: Windows says so.
    Missing,
    /// Not known: no right to look, a drive that isn't there, another computer.
    Unknown,
}

/// What is directly in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A link: never followed.
    Link,
    /// A file kept online only: never opened.
    Online,
}

/// A folder Windows itself names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Windows,
    /// The account's profile.
    Profile,
    /// The 64-bit one on 64-bit Windows.
    ProgramFiles,
    /// Only on 64-bit Windows.
    ProgramFiles32,
    ProgramData,
    Roaming,
    Local,
    LocalLow,
    StartMenu,
    EveryonesStartMenu,
    Desktop,
    EveryonesDesktop,
}

/// A scheduled task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// `\Folder\Name`.
    pub path: String,
    pub on: bool,
    /// The command line of each thing it starts; none for an action that starts no program.
    pub starts: Vec<Option<String>>,
}

/// A service, or a driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    /// The name Windows shows.
    pub shown: String,
    pub command: String,
    pub driver: bool,
    pub start: StartType,
}

/// What the rules ask of a PC. Reading only. What can't be read completely is [`Unread`], never a
/// shorter list. A key or folder that isn't there is empty.
pub trait Pc {
    /// Whether 32-bit programs have a registry view of their own (64-bit Windows).
    fn two_views(&self) -> bool;
    /// A folder as Windows itself names it, never from the environment.
    fn place(&self, place: Place) -> Option<String>;
    /// The person's own folders wherever they were moved to (Documents, Pictures, Downloads, …).
    fn personal(&self) -> Result<Vec<String>, Unread>;
    /// `text` with its `%variables%` filled in, as far as they are known.
    fn expand(&self, text: &str) -> String;
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread>;
    fn keys(&self, key: &RegKey) -> Result<Vec<String>, Unread>;
    fn values(&self, key: &RegKey) -> Result<Vec<NamedValue>, Unread>;
    fn real(&self, path: &str) -> Real;
    fn list(&self, folder: &str) -> Result<Vec<Item>, Unread>;
    /// What a shortcut starts, as written in it; none when it names no file.
    fn shortcut(&self, file: &str) -> Result<Option<String>, Unread>;
    fn tasks(&self) -> Result<Vec<Task>, Unread>;
    /// Whether [`Pc::tasks`] gives every task. Windows leaves out the ones an account may not read, and
    /// doesn't say so.
    fn sees_all_tasks(&self) -> bool;
    fn services(&self) -> Result<Vec<Service>, Unread>;
}

/// Something that is left of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Folder {
        path: String,
    },
    Key {
        key: RegKey,
    },
    /// A value that starts a program with Windows.
    Value {
        key: RegKey,
        name: String,
        command: String,
    },
    Shortcut {
        path: String,
        target: String,
    },
    Task {
        path: String,
    },
    Service {
        name: String,
        shown: String,
    },
}

/// Which icon a row has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// The program's own, noted before it went.
    Program,
    Folder,
    Registry,
    Task,
    Service,
}

impl What {
    /// What it is, for a row.
    pub fn kind(&self) -> &'static str {
        match self {
            What::Folder { .. } => "Folder",
            What::Key { .. } => "Registry key",
            What::Value { .. } => "Startup entry",
            What::Shortcut { .. } => "Shortcut",
            What::Task { .. } => "Scheduled task",
            What::Service { .. } => "Service",
        }
    }

    pub fn icon(&self) -> Icon {
        match self {
            What::Folder { .. } => Icon::Folder,
            What::Key { .. } => Icon::Registry,
            What::Value { .. } | What::Shortcut { .. } => Icon::Program,
            What::Task { .. } => Icon::Task,
            What::Service { .. } => Icon::Service,
        }
    }

    /// Where it is, for a row.
    pub fn place(&self) -> String {
        match self {
            What::Folder { path } | What::Shortcut { path, .. } | What::Task { path } => {
                path.clone()
            }
            What::Key { key } => key.to_string(),
            What::Value { key, name, .. } => format!("{key}: {name}"),
            What::Service { name, shown } if shown.is_empty() || shown == name => name.clone(),
            What::Service { name, shown } => format!("{shown} ({name})"),
        }
    }

    /// The same for the same thing in two looks.
    fn id(&self) -> String {
        match self {
            What::Folder { path } => format!("folder {}", path::low(path)),
            What::Key { key } => format!("key {}", key.id()),
            What::Value { key, name, .. } => format!("value {} {}", key.id(), name.to_lowercase()),
            What::Shortcut { path, .. } => format!("shortcut {}", path::low(path)),
            What::Task { path } => format!("task {}", path.to_lowercase()),
            What::Service { name, .. } => format!("service {}", name.to_lowercase()),
        }
    }
}

/// One thing a program left, and what is known of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leftover {
    pub what: What,
    pub proof: Proof,
    /// The heaviest first.
    pub doubts: Vec<Doubt>,
    /// What a folder or shortcut takes; none for what takes no room worth telling.
    pub size: Option<u64>,
    /// Files in a folder.
    pub files: Option<usize>,
    /// Everyone's on the PC: only an administrator can take it out.
    pub everyones: bool,
}

impl Leftover {
    pub fn level(&self) -> Level {
        level::of(self.proof, &self.doubts)
    }

    /// Whether it is ticked at first.
    pub fn ticked(&self) -> bool {
        self.level() == Level::Sure
    }

    /// Why it is listed and at this level, in whole sentences.
    pub fn why(&self) -> String {
        let mut why = self.proof.reason().to_owned();
        for doubt in &self.doubts {
            why.push(' ');
            why.push_str(doubt.reason());
        }
        why
    }
}

/// Why something of the program that is still there isn't listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    /// It holds a file or folder of a person's kind: its name.
    Personal(String),
    /// It couldn't be looked through to its end.
    NotLookedThrough,
    /// A program that is still installed uses it too.
    Shared,
}

impl Left {
    pub fn reason(&self) -> String {
        match self {
            Left::Personal(name) => format!("It holds files that may be yours, such as {name}."),
            Left::NotLookedThrough => "It couldn't be looked through completely.".to_owned(),
            Left::Shared => "A program that is still installed uses it too.".to_owned(),
        }
    }
}

/// Why there is no list at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The person stopped it.
    Stopped,
    /// The program's own entry couldn't be read.
    EntryUnread,
    /// The program has no entry to begin with.
    NoEntry,
    /// The program's entry is still there: it is still installed.
    StillInstalled,
    /// The other programs' entries couldn't all be read, so nobody knows what is theirs.
    OthersUnread,
    /// What starts programs on this PC couldn't all be read.
    StartsUnread,
    /// Windows didn't say where its own and the person's folders are.
    FoldersUnread,
}

impl Why {
    pub fn reason(self) -> &'static str {
        match self {
            Why::Stopped => "The search was stopped.",
            Why::EntryUnread => "This program's entry couldn't be read.",
            Why::NoEntry => "This program is no longer in Windows' list.",
            Why::StillInstalled => "This program is still installed.",
            Why::OthersUnread => {
                "The other programs' entries couldn't all be read. Nothing is listed, as it could be \
                 theirs."
            }
            Why::StartsUnread => {
                "Windows didn't give all its tasks, services and startup entries. Nothing is listed, \
                 as something could still be in use."
            }
            Why::FoldersUnread => "Windows didn't say where its folders are. Nothing is listed.",
        }
    }
}

/// A text value's text up to its first NUL, as Windows reads it, without blanks around it.
fn text(value: &RegValue) -> Option<String> {
    if !matches!(value.kind, RegValue::SZ | RegValue::EXPAND_SZ) {
        return None;
    }
    let units: Vec<u16> = value
        .data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|c| *c != 0)
        .collect();
    let text = String::from_utf16_lossy(&units);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The text of value `name` in `values`.
fn named(values: &[NamedValue], name: &str) -> Option<String> {
    let value = values.iter().find(|v| v.name.eq_ignore_ascii_case(name))?;
    text(&value.value)
}

fn number(values: &[NamedValue], name: &str) -> Option<u32> {
    let value = values.iter().find(|v| v.name.eq_ignore_ascii_case(name))?;
    let bytes = value.value.data.as_slice().try_into().ok()?;
    (value.value.kind == RegValue::DWORD).then(|| u32::from_le_bytes(bytes))
}

/// Every place `path` can be in, for the computer (each view) and for the account.
fn roots(pc: &dyn Pc, path: &str) -> Vec<RegKey> {
    let machine = RegKey::new(RegRoot::LocalMachine, path);
    let mut out = vec![machine.clone()];
    if pc.two_views() {
        out.push(machine.in_view(mcl_changes::RegView::Bits32));
    }
    out.push(RegKey::new(RegRoot::CurrentUser, path));
    out
}
