//! Which program uninstalls an entry of the list, or why none is started (#21). Rules only: they read
//! the entry again and look at files, and start nothing.
//!
//! What an entry says was written by any program. So the answer is one file on this PC by its full
//! path, never a text for Windows to make sense of; and what the person was asked about is worked
//! out again after the yes ([`again`]), and is only good when it is the same.

#![cfg_attr(not(test), expect(dead_code, reason = "Uninstall's button (#21)"))]

use std::path::{Path, PathBuf};

use super::super::command::{self, Line};
use super::super::{Found, Hive, Pc, is_misread, local_file};
use super::{Program, UNINSTALL, Values, product, program};

/// The endings of what is started. A shortcut or a console file would lead to something else again.
const STARTED: [&str; 4] = ["exe", "com", "bat", "cmd"];

/// What is started for one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub file: PathBuf,
    pub arguments: String,
    /// The folder it is started in: its own.
    pub folder: PathBuf,
}

impl Start {
    /// The whole command, for the question.
    pub fn command(&self) -> String {
        let file = self.file.display();
        match self.arguments.as_str() {
            "" => format!("\"{file}\""),
            arguments => format!("\"{file}\" {arguments}"),
        }
    }
}

/// What the rules need to know of this Mister Cleaner.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    /// The Windows folder, from Windows itself: a variable may be anybody's.
    pub windows: &'a Path,
    /// With an administrator's rights: whether only administrators can change a file and the
    /// folders it is in. What is started gets those rights too, and Windows asks nobody.
    pub raised: Option<&'a dyn Fn(&Path) -> bool>,
}

/// Why no uninstaller is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cant {
    /// The entry is no longer there.
    Gone,
    /// The entry isn't what the list showed.
    Changed,
    /// The entry couldn't be read.
    EntryUnread,
    /// The program says that it can't be uninstalled.
    NoRemove,
    /// The uninstaller isn't there.
    Missing,
    /// It couldn't be looked at.
    Unread,
    Elsewhere,
    Online,
    /// Its path has a part that Windows takes for another name.
    Misread,
    /// The entry names no program.
    NoProgram,
    TooLong,
    /// More than one program fits the command.
    Several,
    /// It would get an administrator's rights, and may not.
    Raised,
}

impl Cant {
    /// In plain words, beside the button.
    pub fn why(self) -> &'static str {
        match self {
            Cant::Gone => "This program is no longer in Windows' list.",
            Cant::Changed => "This program's entry has changed since the list was read.",
            Cant::EntryUnread => "This program's entry couldn't be read.",
            Cant::NoRemove => "This program says that it can't be uninstalled.",
            Cant::Missing => "This program's uninstaller is gone.",
            Cant::Unread => "This program's uninstaller couldn't be looked at.",
            Cant::Elsewhere => {
                "This program's uninstaller isn't on this PC's drives, so it isn't started."
            }
            Cant::Online => "This program's uninstaller is kept online only.",
            Cant::Misread => {
                "The path of this program's uninstaller has a name in it that Windows reads as \
                 another one, so it isn't started."
            }
            Cant::NoProgram => "This program's entry names no uninstaller that can be started.",
            Cant::TooLong => "This program's uninstall command is too long.",
            Cant::Several => {
                "This program's uninstall command fits more than one program, so none is started."
            }
            Cant::Raised => {
                "Mister Cleaner was started as administrator, and this uninstaller would get the \
                 same rights. Start Mister Cleaner normally to uninstall this program."
            }
        }
    }
}

impl From<Found> for Cant {
    fn from(found: Found) -> Cant {
        match found {
            Found::Missing | Found::NoSuchName => Cant::Missing,
            Found::Unread => Cant::Unread,
            Found::Elsewhere => Cant::Elsewhere,
            Found::Online => Cant::Online,
            Found::TooLong => Cant::TooLong,
            Found::File(_) | Found::Folder | Found::NoFile => Cant::NoProgram,
        }
    }
}

/// What uninstalls `p`, from its entry as it is now.
pub fn start(p: &Program, here: Here, pc: &dyn Pc) -> Result<Start, Cant> {
    let (hive, key) = &p.at;
    let values = pc.values(*hive, &format!(r"{UNINSTALL}\{key}"));
    let v = Values(values.map_err(|_| Cant::EntryUnread)?);
    let now = program(*hive, "", key, &v).ok_or(Cant::Gone)?;
    if !same(p, &now) {
        return Err(Cant::Changed);
    }
    if v.number("NoRemove") == Some(1) {
        return Err(Cant::NoRemove);
    }
    // Any program of the account can write its entries.
    if here.raised.is_some() && *hive == Hive::Account {
        return Err(Cant::Raised);
    }
    // Windows' installer is told the product, not what the entry says: that often opens "change".
    if v.number("WindowsInstaller") == Some(1) && product(key).is_some() {
        let installer = here.windows.join("System32").join("msiexec.exe");
        return match local_file(&installer, pc) {
            Found::File(file) => Ok(started(file, format!("/X{key}"))),
            other => Err(other.into()),
        };
    }
    if v.too_long("UninstallString") {
        return Err(Cant::TooLong);
    }
    let line = v.text("UninstallString").ok_or(Cant::NoProgram)?;
    let (file, arguments) = match command::to_start(line, pc) {
        Line::One(file, arguments) => (file, arguments),
        Line::Several => return Err(Cant::Several),
        Line::Not(found) => return Err(found.into()),
    };
    if file.iter().skip(2).any(is_misread) {
        return Err(Cant::Misread);
    }
    let ending = file.extension().unwrap_or_default();
    if !STARTED.iter().any(|e| ending.eq_ignore_ascii_case(e)) {
        return Err(Cant::NoProgram);
    }
    if let Some(only_administrators) = here.raised
        && (!says_it_all(line) || carries(&file, here.windows) || !only_administrators(&file))
    {
        return Err(Cant::Raised);
    }
    Ok(started(file, arguments))
}

/// After the yes: `asked` again, when it is still what would be started.
pub fn again(p: &Program, asked: &Start, here: Here, pc: &dyn Pc) -> Result<Start, Cant> {
    let now = start(p, here, pc)?;
    if now == *asked {
        Ok(now)
    } else {
        Err(Cant::Changed)
    }
}

fn started(file: PathBuf, arguments: String) -> Start {
    Start {
        folder: file.parent().map(Path::to_path_buf).unwrap_or_default(),
        file,
        arguments,
    }
}

/// Whether two readings of an entry show the same program with the same uninstaller.
fn same(a: &Program, b: &Program) -> bool {
    a.name == b.name
        && a.publisher == b.publisher
        && a.version == b.version
        && a.icon.uninstaller == b.icon.uninstaller
        && a.icon.product == b.icon.product
}

/// Whether a line names its program by its full path and holds no variable: the account can change
/// what a variable says, and where a bare name is looked for.
fn says_it_all(line: &str) -> bool {
    let path = line.trim_start().trim_start_matches('"').as_bytes();
    !line.contains('%') && path.get(1) == Some(&b':') && matches!(path.get(2), Some(b'\\' | b'/'))
}

/// Whether `file` is one of Windows' own programs: as an uninstaller it only carries something
/// else (`rundll32`, `cmd`, a script's program), which would have to be judged as well.
fn carries(file: &Path, windows: &Path) -> bool {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    Path::new(&low(file)).starts_with(low(windows))
}

#[cfg(test)]
mod tests;
