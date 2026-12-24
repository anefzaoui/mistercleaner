//! An entry's Rename and Delete in the list of installed programs (#21). Each gives one change for
//! the change engine, with an exact way back, or says why there is none. Neither touches the
//! program.

use mcl_changes::{Change, RegKey, RegRoot, RegValue};

use crate::path::{low, resolve, target};
use crate::{Pc, UNINSTALL, named, number, roots};

/// The most characters a new name has: Windows' own list cuts longer ones.
pub const LONGEST: usize = 128;

/// An entry as the list showed it. It is read again before anything becomes of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: RegKey,
    pub name: String,
    /// Its `UninstallString`, as it stands there.
    pub uninstaller: Option<String>,
}

/// Why an entry isn't changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cant {
    /// It isn't one of Windows' entries of installed programs.
    NoEntry,
    Gone,
    Unread,
    /// It isn't what the list showed.
    Changed,
    /// Windows' own installer keeps this program.
    Installers,
    /// The new name is empty.
    Empty,
    TooLong,
    /// The new name has characters that can't be seen, or turn the text around.
    Unseen,
    SameName,
    /// The uninstaller is there: the program can be uninstalled.
    HasUninstaller,
    /// Whether the uninstaller is there isn't known.
    NotKnown,
}

impl Cant {
    pub fn reason(self) -> &'static str {
        match self {
            Cant::NoEntry | Cant::Gone => "This program is no longer in Windows' list.",
            Cant::Unread => "This program's entry couldn't be read.",
            Cant::Changed => "This program's entry has changed since the list was read.",
            Cant::Installers => {
                "Windows' own installer keeps this program's entry and knows it by this name."
            }
            Cant::Empty => "Type a name.",
            Cant::TooLong => "The name can have 128 characters at most.",
            Cant::Unseen => "The name has characters in it that can't be seen.",
            Cant::SameName => "This is its name already.",
            Cant::HasUninstaller => "This program has an uninstaller. Use Uninstall instead.",
            Cant::NotKnown => "Whether this program's uninstaller is gone isn't known.",
        }
    }
}

/// What the question before a Delete has to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    pub change: Change,
    /// The program's folder, when it is still there: it stays, and nothing in Windows' list leads to
    /// it any more.
    pub folder: Option<String>,
}

/// Whether the entry is everyone's, so that only an administrator can change it.
pub fn is_everyones(entry: &Entry) -> bool {
    entry.key.root == RegRoot::LocalMachine
}

/// Characters that show nothing, look like a blank, or turn the text around.
fn is_unseen(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(c,
            '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}' | '\u{E0000}'..='\u{E0FFF}')
}

/// The entry's values, when it is still the one that was shown.
fn read(pc: &dyn Pc, entry: &Entry) -> Result<Vec<mcl_changes::NamedValue>, Cant> {
    let own = |root: &RegKey| entry.key.parent().is_some_and(|p| p == *root);
    if !roots(pc, UNINSTALL).iter().any(own) {
        return Err(Cant::NoEntry);
    }
    if !pc.key_exists(&entry.key).map_err(|_| Cant::Unread)? {
        return Err(Cant::Gone);
    }
    let values = pc.values(&entry.key).map_err(|_| Cant::Unread)?;
    let same = named(&values, "DisplayName").as_deref() == Some(entry.name.as_str())
        && named(&values, "UninstallString") == entry.uninstaller;
    if !same {
        return Err(Cant::Changed);
    }
    if number(&values, "WindowsInstaller") == Some(1) {
        return Err(Cant::Installers);
    }
    Ok(values)
}

/// The change that gives the entry another name in Windows' list.
pub fn rename(pc: &dyn Pc, entry: &Entry, name: &str) -> Result<Change, Cant> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Cant::Empty);
    }
    if name.chars().count() > LONGEST {
        return Err(Cant::TooLong);
    }
    if name.chars().any(is_unseen) {
        return Err(Cant::Unseen);
    }
    let values = read(pc, entry)?;
    if name == entry.name {
        return Err(Cant::SameName);
    }
    let stored = values
        .iter()
        .find(|v| v.name.eq_ignore_ascii_case("DisplayName"))
        .ok_or(Cant::Changed)?;
    Ok(Change::SetValue {
        key: entry.key.clone(),
        name: stored.name.clone(),
        // Plain text: a `%` typed here is a per cent sign.
        value: RegValue::sz(name),
    })
}

/// The change that takes the entry out of Windows' list: only when its uninstaller is surely gone.
pub fn remove(pc: &dyn Pc, entry: &Entry) -> Result<Removal, Cant> {
    let values = read(pc, entry)?;
    for command in ["UninstallString", "QuietUninstallString", "ModifyPath"] {
        let Some(line) = named(&values, command) else {
            continue;
        };
        // A line that names no whole path is started by its name, wherever Windows finds it.
        let program = target(pc, &pc.expand(&line)).ok_or(Cant::NotKnown)?;
        if program.there {
            return Err(Cant::HasUninstaller);
        }
    }
    if entry.uninstaller.is_none() {
        return Err(Cant::NotKnown);
    }
    let windows = pc.place(crate::Place::Windows).ok_or(Cant::NotKnown)?;
    let folder = named(&values, "InstallLocation")
        .and_then(|at| resolve(pc, &pc.expand(at.trim_matches('"'))))
        .filter(|at| at.there && low(&at.path) != low(&windows));
    Ok(Removal {
        change: Change::DeleteKey {
            key: entry.key.clone(),
        },
        folder: folder.map(|at| at.path),
    })
}
