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
//! PC ([`local_file`]), a shortcut is read by us and never handed to the shell.

pub mod command;
pub mod demo;
pub mod lnk;
pub mod plain;
pub mod reading;
pub mod startup;
pub mod uninstall;

use std::path::{Component, Path, PathBuf};

use crate::appicons::{System, is_local};

/// What is at a path, its last part not followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    Nothing,
    File,
    /// A file whose content is kept online only: reading it would download it.
    Online,
    Dir,
    /// A link (a junction, a symbolic link), and where it leads as written in it.
    Link(PathBuf),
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

/// What the lists ask of a PC.
pub trait Pc: System {
    /// Whether Windows is 64-bit, and so keeps a second view for 32-bit programs.
    fn has_32_bit_view(&self) -> bool;
    /// Windows' version (6.1: Windows 7).
    fn windows(&self) -> (u32, u32);
    /// A key's values; `Err` when the key is there but can't be read. A key that isn't there has
    /// none.
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String>;
    /// The names of a key's keys, as [`Pc::values`].
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String>;
    /// What is at `path`. Asked only of paths [`is_local`] allows, one part at a time.
    fn look(&self, path: &Path) -> Look;
    /// The names of what is in a folder of this PC.
    fn names_in(&self, dir: &Path) -> Result<Vec<String>, String>;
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
    /// Nothing is there, or a folder.
    Missing,
    /// On another computer, or a path of a kind that isn't opened: not looked at.
    Elsewhere,
    /// Kept online only: not opened.
    Online,
    /// No file is named.
    NoFile,
}

/// The most links followed for one path.
const MOST_LINKS: usize = 8;

/// The file at `path`, when it is on this PC. Each part is looked at without following it, and a
/// link's target is judged as `path` was before anything there is asked: so no link leads to
/// another computer.
pub fn local_file(path: &Path, pc: &dyn Pc) -> Found {
    resolve(path, pc, false)
}

/// The folder at `path`, when it is on this PC, judged as [`local_file`] judges a file.
pub fn local_dir(path: &Path, pc: &dyn Pc) -> Option<PathBuf> {
    match resolve(path, pc, true) {
        Found::File(dir) => Some(dir),
        _ => None,
    }
}

/// [`local_file`], or with `folder` the same for a folder.
fn resolve(path: &Path, pc: &dyn Pc, folder: bool) -> Found {
    let mut path = path.to_path_buf();
    for _ in 0..=MOST_LINKS {
        if !is_local(&path, pc) {
            return Found::Elsewhere;
        }
        match walk(&path, pc, folder) {
            Step::Is(found) => return found,
            Step::Link(to) => path = to,
        }
    }
    Found::Missing
}

enum Step {
    Is(Found),
    /// A link on the way: the whole path as it is behind it.
    Link(PathBuf),
}

fn walk(path: &Path, pc: &dyn Pc, folder: bool) -> Step {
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
        at.push(part);
        let last = i + 1 == parts.len();
        match pc.look(&at) {
            Look::Dir if !last => {}
            Look::Dir if folder => return Step::Is(Found::File(at)),
            Look::File if last && !folder => return Step::Is(Found::File(at)),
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
            _ => return Step::Is(Found::Missing),
        }
    }
    Step::Is(Found::Missing)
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
        assert_eq!(found(&pc, r"C:\Apps\Real"), Found::Missing, "a folder");
        assert_eq!(found(&pc, r"C:\Apps\Real\no.exe"), Found::Missing);
        assert_eq!(found(&pc, r"C:\"), Found::Missing);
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

    #[test]
    fn links_in_a_circle_end() {
        let pc = FakePc::new().link(r"C:\a", r"C:\b").link(r"C:\b", r"C:\a");
        assert_eq!(found(&pc, r"C:\a\app.exe"), Found::Missing);
    }

    #[test]
    fn a_file_kept_online_is_not_opened() {
        let pc = FakePc::new().online(r"C:\Cloud\app.exe");
        assert_eq!(found(&pc, r"C:\Cloud\app.exe"), Found::Online);
        assert_eq!(pc.opened(), Vec::<PathBuf>::new());
    }
}
