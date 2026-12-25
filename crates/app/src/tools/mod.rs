//! What the Tools pages list, worked out without a call to Windows of their own: the rules are
//! here, the PC is asked through [`Pc`] (`win32/programs.rs` answers it), so a test gives a made-up
//! PC and sees every path that was asked for.
//!
//! - [`startup`]: the programs that start with Windows (#22);
//! - [`command`]: the program a command line starts; [`lnk`]: what a shortcut starts;
//! - [`plain`]: any text a program wrote, made fit for one line of a list;
//! - [`reading`]: the reading on a thread of its own, with a limit;
//! - [`demo`]: made-up entries for tests and pictures.
//!
//! The values read here are written by any program of the account, and Mister Cleaner may run as
//! administrator: none of them is trusted. A path is looked at only when it is on a drive of this
//! PC ([`local_file`]), a shortcut is read by us and never handed to the shell. A path is judged
//! right before it is opened, not while it is open: a program that puts something else there in
//! that moment has the account's rights itself, and gains nothing by it.

pub mod command;
pub mod demo;
pub mod lnk;
pub mod plain;
pub mod reading;
pub mod startup;
pub mod uninstall;

use std::path::{Component, Path, PathBuf};

use crate::appicons::{System, expand_within, is_local};

/// What is at a path, its last part not followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    /// Surely nothing: Windows says so.
    Nothing,
    /// Windows didn't say (no right to look, a drive that isn't ready).
    Unknown,
    File,
    /// A file whose content is kept online only: reading it would download it.
    Online,
    Dir,
    /// A link (a junction, a symbolic link), and where it leads as written in it.
    Link(PathBuf),
    /// A folder another disk of this PC is mounted on: its folders go on from here. While that disk
    /// isn't plugged in, Windows says that nothing is there.
    Volume,
}

/// A registry value's data, as far as the lists need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Data {
    Text(String),
    Bytes(Vec<u8>),
    Number(u32),
    /// Longer than anything a list reads.
    TooLong,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub name: String,
    pub data: Data,
}

/// A registry value's data as Windows has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stored {
    /// Its type and every byte, also after a NUL.
    Whole { kind: u32, data: Vec<u8> },
    /// Longer than anything a list reads.
    TooLong,
}

impl Stored {
    /// Windows' numbers for the types the lists know.
    pub const TEXT: u32 = 1;
    pub const TEXT_WITH_VARIABLES: u32 = 2;
    pub const BINARY: u32 = 3;
    pub const NUMBER: u32 = 4;

    /// What it says, by its type. Text ends at its first NUL, as Windows reads it, or at the data's
    /// end when a program left the NUL out.
    pub fn says(&self) -> Data {
        let Stored::Whole { kind, data } = self else {
            return Data::TooLong;
        };
        match *kind {
            Stored::TEXT | Stored::TEXT_WITH_VARIABLES => {
                let units: Vec<u16> = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|c| *c != 0)
                    .collect();
                Data::Text(String::from_utf16_lossy(&units))
            }
            Stored::BINARY => Data::Bytes(data.clone()),
            Stored::NUMBER => match data.as_slice().try_into() {
                Ok(b) => Data::Number(u32::from_le_bytes(b)),
                Err(_) => Data::Other,
            },
            _ => Data::Other,
        }
    }
}

/// A registry value as Windows has it: its name in UTF-16, which may be no valid text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raw {
    pub name: Vec<u16>,
    pub data: Stored,
}

impl From<Raw> for Value {
    /// The value made fit to read. Two names that aren't valid text may become one.
    fn from(raw: Raw) -> Value {
        Value {
            name: String::from_utf16_lossy(&raw.name),
            data: raw.data.says(),
        }
    }
}

/// Whose registry, and which view of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hive {
    /// The account Mister Cleaner runs as.
    Account,
    /// The computer's, 64-bit programs' view (on 32-bit Windows: the only one).
    Machine,
    /// The computer's, 32-bit programs' view (64-bit Windows only).
    Machine32,
}

/// The most values or keys read of one key, and names of one folder: a list with more than that is
/// not a list any more. One that has this many is told as cut.
pub const MOST_ITEMS: usize = 5000;

/// The most characters a command line has.
pub const MOST_COMMAND: usize = 32_767;

/// `s` with its variables' values; none when that is longer than any command line.
pub fn variables(s: &str, pc: &dyn Pc) -> Option<String> {
    expand_within(s, &|n| pc.env(n), MOST_COMMAND)
}

/// What the lists ask of a PC.
pub trait Pc: System + startup::exact::Reader {
    /// The account Mister Cleaner runs as.
    fn account(&self) -> Option<String>;
    /// Windows' version (6.1: Windows 7).
    fn windows(&self) -> (u32, u32);
    /// A key's values; `Err` when the key is there but can't be read. A key that isn't there has
    /// none.
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String>;
    /// The names of a key's keys, as [`Pc::values`].
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String>;
    /// What is at `path`. Asked only of paths [`is_local`] allows, one part at a time.
    fn look(&self, path: &Path) -> Look;
    /// The same of the name to the letter: a dot or a space at its end isn't dropped.
    fn look_whole(&self, path: &Path) -> Look;
    /// The path Windows gives for the file that `path` opens: with its long names (not `PROGRA~1`),
    /// and on the drive it is really on (a letter can stand for a folder of another). None when Windows
    /// doesn't say. Asked only of a file that was found.
    fn final_path(&self, path: &Path) -> Option<PathBuf>;
    /// A file's bytes, when there are at most `cap`.
    fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>>;
    /// The company a program file names in its version information.
    fn company(&self, path: &Path) -> Option<String>;
    /// Bytes in this PC's own code page, as old shortcuts hold text.
    fn ansi(&self, bytes: &[u8]) -> String;
}

/// What a path a program wrote turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// A file on this PC, every link on the way resolved.
    File(PathBuf),
    /// Surely nothing is there.
    Missing,
    /// No program of that name is where Windows looks for one named without a folder.
    NoSuchName,
    /// A folder.
    Folder,
    /// Windows didn't let it be looked at or read: it may be there.
    Unread,
    /// Not on a drive of this PC (another computer, a drive that isn't plugged in, a device), or a
    /// path of a kind that isn't opened: not looked at.
    Elsewhere,
    /// Kept online only: not opened.
    Online,
    /// Its path has a name that Windows takes for another, and which is meant can't be told
    /// ([`file_to_start`] only).
    Misread,
    /// No file is named.
    NoFile,
    /// Longer than any command line: not looked at.
    TooLong,
}

/// The most links followed for one path.
const MOST_LINKS: usize = 8;

/// The file at `path`, when it is on this PC. Each part is looked at without following it, and a
/// link's target is judged as `path` was before anything there is asked: so no link leads to
/// another computer.
pub fn local_file(path: &Path, pc: &dyn Pc) -> Found {
    resolve(path, pc, Want::File)
}

/// [`local_file`] for a file that is to be started: the path it gives is the one Windows opens,
/// with nothing in it that Windows reads as something else. A folder is often written with a dot
/// at its end that Windows dropped when it was made (`Example Inc.`): it is dropped here as well,
/// but only when surely no folder has the name to the letter. The file's own name isn't touched:
/// one that Windows takes for another is [`Found::Misread`].
pub fn file_to_start(path: &Path, pc: &dyn Pc) -> Found {
    resolve(path, pc, Want::Start)
}

/// The folder at `path`, when it is on this PC, judged as [`local_file`] judges a file.
pub fn local_dir(path: &Path, pc: &dyn Pc) -> Option<PathBuf> {
    match resolve(path, pc, Want::Folder) {
        Found::File(dir) => Some(dir),
        _ => None,
    }
}

/// What a path is resolved for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    File,
    Folder,
    /// A file, by a path that says what Windows opens.
    Start,
}

/// [`local_file`], [`local_dir`] and [`file_to_start`].
fn resolve(path: &Path, pc: &dyn Pc, want: Want) -> Found {
    let mut path = path.to_path_buf();
    for _ in 0..=MOST_LINKS {
        if !is_local(&path, pc) || path.components().any(|c| is_device(c.as_os_str())) {
            return Found::Elsewhere;
        }
        match walk(&path, pc, want) {
            Step::Is(found) => return found,
            Step::Link(to) => path = to,
        }
    }
    Found::Unread
}

/// Whether a part of a path is a name Windows keeps for a device, with or without an ending:
/// asking for the file may open the device.
pub fn is_device(part: &std::ffi::OsStr) -> bool {
    let name = part.to_string_lossy();
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let number = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    number.is_some_and(|n| {
        let mut c = n.chars();
        matches!(c.next(), Some('0'..='9' | '¹' | '²' | '³')) && c.next().is_none()
    })
}

/// Whether Windows' ordinary paths take `part` for something else: they drop a dot or a space at
/// its end, so `a.lnk.` opens `a.lnk`, and a device's name may open the device.
pub fn is_misread(part: &std::ffi::OsStr) -> bool {
    part.to_string_lossy().ends_with(['.', ' ']) || is_device(part)
}

enum Step {
    Is(Found),
    /// A link on the way: the whole path as it is behind it.
    Link(PathBuf),
}

/// `name` in `dir` without the dots and spaces that Windows drops at its end; none when something
/// has the name to the letter or may have it, or when nothing is left.
fn dropped(dir: &Path, name: &std::ffi::OsStr, pc: &dyn Pc) -> Option<String> {
    if pc.look_whole(&dir.join(name)) != Look::Nothing {
        return None;
    }
    let text = name.to_str()?.trim_end_matches(['.', ' ']);
    (!text.is_empty()).then(|| text.to_string())
}

/// What a path to start whose own name, the last of `at`, Windows takes for another is. No file
/// with it or without its dots: then it is only the start of a longer path, cut at a blank.
fn misread(at: &Path, pc: &dyn Pc) -> Found {
    let none = |l: Look| matches!(l, Look::Nothing | Look::Dir | Look::Volume);
    if none(pc.look(at)) && none(pc.look_whole(at)) {
        Found::Missing
    } else {
        Found::Misread
    }
}

fn walk(path: &Path, pc: &dyn Pc, want: Want) -> Step {
    let folder = want == Want::Folder;
    // `..` is taken off the text first, as Windows does it.
    let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
    let mut at = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => at.push(c),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(n) => parts.push(n),
        }
    }
    for (i, part) in parts.iter().enumerate() {
        let from = at.clone();
        let last = i + 1 == parts.len();
        if want == Want::Start && is_misread(part) {
            if last {
                return Step::Is(misread(&at.join(part), pc));
            }
            match dropped(&at, part, pc) {
                Some(name) => at.push(name),
                None => return Step::Is(Found::Misread),
            }
        } else {
            at.push(part);
        }
        match pc.look(&at) {
            Look::Dir | Look::Volume if !last => {}
            Look::Dir | Look::Volume if folder => return Step::Is(Found::File(at)),
            Look::Dir | Look::Volume => return Step::Is(Found::Folder),
            Look::File if last && !folder => return Step::Is(Found::File(at)),
            Look::Unknown => return Step::Is(Found::Unread),
            Look::Online if last => return Step::Is(Found::Online),
            Look::Link(to) => {
                let rest: PathBuf = parts[i + 1..].iter().collect();
                // A relative target starts from the link's folder; an absolute one replaces it.
                let mut whole = from.join(to);
                if !last {
                    whole.push(rest);
                }
                return Step::Link(whole);
            }
            // A file on the way holds nothing.
            Look::Nothing | Look::File | Look::Online => return Step::Is(Found::Missing),
        }
    }
    // A drive's own folder.
    Step::Is(Found::Folder)
}

#[cfg(test)]
pub mod fake;

#[cfg(test)]
mod tests {
    use super::fake::FakePc;
    use super::*;

    fn found(pc: &FakePc, p: &str) -> Found {
        local_file(Path::new(p), pc)
    }

    #[test]
    fn a_file_on_this_pc_is_found_through_links_and_dots() {
        let pc = FakePc::new()
            .file(r"C:\Apps\Real\app.exe")
            .link(r"C:\Apps\Now", r"C:\Apps\Real")
            .link(r"C:\Apps\Next", "Real");
        let real = Found::File(r"C:\Apps\Real\app.exe".into());
        for p in [
            r"C:\Apps\Real\app.exe",
            r"C:\Apps\Now\app.exe",
            r"C:\Apps\Next\app.exe",
            r"C:\Apps\Nothing\..\Real\.\app.exe",
            "C:/Apps/Real/app.exe",
        ] {
            assert_eq!(found(&pc, p), real, "{p}");
        }
        assert_eq!(found(&pc, r"C:\Apps\Real\no.exe"), Found::Missing);
        assert_eq!(
            found(&pc, r"C:\Apps\Real\app.exe\x"),
            Found::Missing,
            "a file holds nothing"
        );
        for folder in [r"C:\Apps\Real", r"C:\Apps\Now", r"C:\"] {
            assert_eq!(found(&pc, folder), Found::Folder, "{folder}");
        }
    }

    /// "Not found" only of what surely isn't there.
    #[test]
    fn what_cant_be_looked_at_isnt_missing() {
        let pc = FakePc::new()
            .denied(r"C:\Locked")
            .denied(r"C:\Open\locked.exe");
        for p in [r"C:\Locked\app.exe", r"C:\Open\locked.exe"] {
            assert_eq!(found(&pc, p), Found::Unread, "{p}");
        }
        assert_eq!(found(&pc, r"C:\Open\gone.exe"), Found::Missing);
    }

    /// The names Windows keeps for devices are never asked for.
    #[test]
    fn a_devices_name_is_not_looked_at() {
        let pc = FakePc::new().link(r"C:\a", r"C:\x\aux.txt");
        for p in [
            r"C:\COM1",
            r"C:\x\lpt1.exe",
            r"C:\x\Aux .tar.exe",
            r"C:\nul\app.exe",
            r"C:\x\COM\u{b9}",
            r"C:\x\con",
            r"C:\a",
        ] {
            let p = p.replace(r"\u{b9}", "\u{b9}");
            assert_eq!(found(&pc, &p), Found::Elsewhere, "{p}");
        }
        for p in [
            r"C:\COM10",
            r"C:\COM",
            r"C:\console.exe",
            r"C:\com port.exe",
        ] {
            assert_eq!(found(&pc, p), Found::Missing, "{p}");
        }
        for asked in pc.asked() {
            assert!(!asked.components().any(|c| is_device(c.as_os_str())));
        }
    }

    #[test]
    fn nothing_leads_to_another_computer() {
        let pc = FakePc::new()
            .file(r"C:\Apps\app.exe")
            .network_drive('N')
            .link(r"C:\Share", r"\\server\share")
            .link(r"C:\Mapped", r"N:\folder")
            .link(r"C:\Device", r"\\?\UNC\server\share");
        for p in [
            r"\\server\share\app.exe",
            "//server/share/app.exe",
            r"\\?\UNC\server\share\app.exe",
            r"\\?\C:\Apps\app.exe",
            r"\\.\PhysicalDrive0",
            r"N:\app.exe",
            r"app.exe",
            r"C:app.exe",
            r"C:\Apps\app.exe:stream",
            r"C:\Share\app.exe",
            r"C:\Mapped\app.exe",
            r"C:\Device\app.exe",
        ] {
            assert_eq!(found(&pc, p), Found::Elsewhere, "{p}");
        }
        pc.only_local_paths_were_asked();
    }

    #[test]
    fn a_folder_is_judged_the_same_way() {
        let pc = FakePc::new()
            .file(r"C:\Real\a.lnk")
            .link(r"C:\Here", r"C:\Real")
            .link(r"C:\Far", r"\\server\share");
        let dir = |p: &str| local_dir(Path::new(p), &pc);
        assert_eq!(dir(r"C:\Here"), Some(r"C:\Real".into()));
        assert_eq!(dir(r"C:\Real\a.lnk"), None, "a file");
        assert_eq!(dir(r"C:\Far"), None);
        assert_eq!(dir(r"\\server\share"), None);
        pc.only_local_paths_were_asked();
    }

    /// A folder another disk is mounted on is a folder like any other: a path that only starts with
    /// its name, cut at a blank, names no file to start.
    #[test]
    fn a_mounted_disks_folder_is_no_file_to_start() {
        let pc = FakePc::new()
            .volume(r"C:\Mounted")
            .file(r"C:\Mounted\app.exe");
        let start = |p: &str| file_to_start(Path::new(p), &pc);
        assert_eq!(start(r"C:\Mounted."), Found::Missing);
        assert_eq!(start(r"C:\Mounted"), Found::Folder);
        let app = PathBuf::from(r"C:\Mounted\app.exe");
        assert_eq!(start(r"C:\Mounted\app.exe"), Found::File(app));
    }

    #[test]
    fn links_in_a_circle_end() {
        let pc = FakePc::new().link(r"C:\a", r"C:\b").link(r"C:\b", r"C:\a");
        assert_eq!(found(&pc, r"C:\a\app.exe"), Found::Unread);
    }

    #[test]
    fn a_file_kept_online_is_not_opened() {
        let pc = FakePc::new().online(r"C:\Cloud\app.exe");
        assert_eq!(found(&pc, r"C:\Cloud\app.exe"), Found::Online);
        assert_eq!(pc.opened(), Vec::<PathBuf>::new());
    }
}
