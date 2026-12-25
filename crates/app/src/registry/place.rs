//! What is at a path an entry names, for the rules' [`There`]: judged as the Tools pages judge a
//! path, and stricter about links. A link to another drive isn't followed: another disk may have
//! that drive's letter today, and the entry's text doesn't show it. The same goes for a folder
//! another disk is mounted on: that disk may not be plugged in.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

use mcl_registry::There;

use crate::appicons::System;
use crate::tools::startup::exact::{Contents, Reader};
use crate::tools::{self, Found, Hive, Look, Pc, Raw, Stored, Value, command};

/// What is at `path`.
pub fn at(path: &str, pc: &dyn Pc) -> There {
    there(tools::local_file(Path::new(path), &SameDrive(pc)))
}

/// What the command `line` starts.
pub fn program(line: &str, pc: &dyn Pc) -> There {
    there(command::program(line, &SameDrive(pc)))
}

/// What a judged path means for a rule: only what Windows says isn't there is missing.
fn there(found: Found) -> There {
    match found {
        Found::File(_) | Found::Folder | Found::Online => There::Here,
        Found::Missing => There::Missing,
        // A bare name may be found in a folder this copy doesn't know of.
        Found::NoSuchName
        | Found::Unread
        | Found::Elsewhere
        | Found::Misread
        | Found::NoFile
        | Found::TooLong => There::Unknown,
    }
}

/// `pc`, on which nobody can tell where a link to another drive leads, nor what is on a disk
/// mounted on a folder.
struct SameDrive<'a>(&'a dyn Pc);

/// The drive a whole path is on, in lower case.
fn drive(path: &Path) -> Option<String> {
    match path.components().next() {
        Some(Component::Prefix(p)) => Some(p.as_os_str().to_string_lossy().to_lowercase()),
        _ => None,
    }
}

/// `found` at `path`, with nothing said of what is on another drive.
fn on_this_drive(found: Look, path: &Path) -> Look {
    match found {
        // One without a drive starts from the link's own place.
        Look::Link(to) if drive(&to).is_some_and(|to| Some(to) != drive(path)) => Look::Unknown,
        Look::Volume => Look::Unknown,
        other => other,
    }
}

impl Pc for SameDrive<'_> {
    fn look(&self, path: &Path) -> Look {
        on_this_drive(self.0.look(path), path)
    }
    fn look_whole(&self, path: &Path) -> Look {
        on_this_drive(self.0.look_whole(path), path)
    }
    fn final_path(&self, path: &Path) -> Option<PathBuf> {
        self.0.final_path(path)
    }
    fn account(&self) -> Option<String> {
        self.0.account()
    }
    fn windows(&self) -> (u32, u32) {
        self.0.windows()
    }
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String> {
        self.0.values(hive, key)
    }
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String> {
        self.0.keys(hive, key)
    }
    fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>> {
        self.0.read(path, cap)
    }
    fn company(&self, path: &Path) -> Option<String> {
        self.0.company(path)
    }
    fn ansi(&self, bytes: &[u8]) -> String {
        self.0.ansi(bytes)
    }
}

impl Reader for SameDrive<'_> {
    fn has_32_bit_view(&self) -> bool {
        self.0.has_32_bit_view()
    }
    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String> {
        self.0.raw_values(hive, key)
    }
    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String> {
        self.0.raw_value(hive, key, name)
    }
    fn everyones_folder(&self) -> Option<PathBuf> {
        self.0.everyones_folder()
    }
    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String> {
        self.0.raw_names(dir)
    }
    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf {
        self.0.at(dir, name)
    }
    fn raw_file(&self, path: &Path, cap: u64) -> Contents {
        self.0.raw_file(path, cap)
    }
    fn order(&self, a: &[u16], b: &[u16]) -> Ordering {
        self.0.order(a, b)
    }
}

impl System for SameDrive<'_> {
    fn env(&self, name: &str) -> Option<String> {
        self.0.env(name)
    }
    fn is_file(&self, p: &Path) -> bool {
        self.0.is_file(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.0.is_dir(p)
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        self.0.app_path(exe)
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        self.0.exes_in(dir)
    }
    fn local_drive(&self, letter: char) -> bool {
        self.0.local_drive(letter)
    }
}

// Drive letters are Windows' own.
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::tools::fake::FakePc;

    /// A program moved to another disk, with a link left in its place: today that letter may be
    /// another disk, so "nothing there" proves nothing.
    #[test]
    fn behind_a_link_to_another_drive_nothing_is_known() {
        let pc = FakePc::new()
            .link(r"C:\Games", r"D:\Games")
            .dir(r"D:\Games")
            .link(r"C:\Near", r"C:\Real")
            .link(r"C:\Real", r"\Last")
            .dir(r"C:\Last")
            .link(r"C:\Far", r"C:\Games")
            .volume(r"C:\Volume")
            .denied(r"C:\Closed");
        for (path, want) in [
            (r"C:\Games\Gone\gone.exe", There::Unknown),
            (r"c:\games", There::Unknown),
            (r"C:\Far\Gone\gone.exe", There::Unknown),
            (r"C:\Volume\gone.exe", There::Unknown),
            (r"C:\Volume\Tool\gone.exe", There::Unknown),
            (r"C:\Closed\gone.exe", There::Unknown),
            (r"C:\Near\gone.exe", There::Missing),
            (r"C:\Last\gone.exe", There::Missing),
            (r"C:\Last", There::Here),
            (r"C:\Near", There::Here),
            (r"D:\Games", There::Here),
        ] {
            assert_eq!(at(path, &pc), want, "{path}");
            if path.ends_with(".exe") {
                let line = format!("\"{path}\" /x");
                assert_eq!(program(&line, &pc), want, "{line}");
            }
        }
        assert_eq!(program("gone.exe", &pc), There::Unknown, "a bare name");
        // What it guards against: followed, the answer would be "missing".
        let followed = tools::local_file(Path::new(r"C:\Games\Gone\gone.exe"), &pc);
        assert_eq!(followed, Found::Missing);
    }
}
