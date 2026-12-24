//! The last look at a database, or at a browser's file, before the first of its files moves (#19):
//! whether its browser is closed, no program has one of its files open, and all of it is still what
//! the plan has. If not, all of it stays. Nothing is written or moved here.
//!
//! In this order:
//! 1. The browser's lock files are opened so that no other program can open them, and held. One that
//!    a program has open: the browser runs. One that isn't there isn't made.
//! 2. Every file is opened the same way and all of them are held, each compared with what the plan
//!    saw, its first bytes read. A program that has one open, also one that only locked some of its
//!    bytes, keeps all of them.
//! 3. The lock files that weren't there are looked for once more, and the folders for files that
//!    came since: the browser can have been started meanwhile.
//!
//! The files are let go at the end, as what moves them opens each alone again and compares it. The
//! lock files stay held until [`Held`] is dropped, so that a browser which uses one of them can't
//! start into half a database.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use mcl_cleaners::sets::{HEAD, Head, Lock, starts_like_a_database};

use super::contents::{alone, first_bytes};
use super::plan::{Together, Was};

const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Kept until the set's last file has moved.
#[derive(Debug)]
pub struct Held {
    _locks: Vec<File>,
}

/// Why a set stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotHeld {
    /// A program has one of its files open, or its browser runs.
    InUse,
    /// It isn't what the plan saw: a file was changed or is gone, or one came that belongs to it.
    Changed,
    /// Something couldn't be read.
    Unknown,
}

impl Together {
    /// Asked right before the first file of the set moves. An error: none of them may move.
    ///
    /// What it gives is kept until the last file has moved, and dropped before the next set is held:
    /// another set of the same browser has the same lock files, and would find them in use.
    pub fn hold(&self) -> Result<Held, NotHeld> {
        self.hold_after(|| {})
    }

    /// `meanwhile` runs when all files are held, before the second look at the lock files.
    pub(super) fn hold_after(&self, meanwhile: impl FnOnce()) -> Result<Held, NotHeld> {
        let mut locks = Vec::new();
        let mut missing = Vec::new();
        for path in &self.locks {
            match alone(path) {
                Ok(file) => locks.push(file),
                Err(Lock::NotThere) => missing.push(path),
                Err(Lock::Held) => return Err(NotHeld::InUse),
                Err(_) => return Err(NotHeld::Unknown),
            }
        }
        let mut files = Vec::new();
        for seen in &self.files {
            let file = alone(&seen.path).map_err(|lock| match lock {
                Lock::Held => NotHeld::InUse,
                Lock::NotThere => NotHeld::Changed,
                _ => NotHeld::Unknown,
            })?;
            let now = file.metadata().map_err(|_| NotHeld::Unknown)?;
            if !now.is_file() || seen.was.is_none() || Was::of(&now) != seen.was {
                return Err(NotHeld::Changed);
            }
            match first_bytes(&file, HEAD) {
                Head::Bytes(head) if !self.database && starts_like_a_database(&head) => {
                    return Err(NotHeld::Changed);
                }
                Head::Bytes(_) => {}
                _ => return Err(NotHeld::Unknown),
            }
            files.push(file);
        }
        meanwhile();
        for path in missing {
            match alone(path) {
                Err(Lock::NotThere) => {}
                Err(Lock::Unknown) => return Err(NotHeld::Unknown),
                // Also one that nobody holds: a browser has made it since.
                _ => return Err(NotHeld::InUse),
            }
        }
        self.look_for_more()?;
        drop(files);
        Ok(Held { _locks: locks })
    }

    /// Whether the folders have something of the set that isn't among its files.
    fn look_for_more(&self) -> Result<(), NotHeld> {
        // As they are written: a name that differs only in a large letter can be another file.
        let files: HashSet<&Path> = self.files.iter().map(|f| f.path.as_path()).collect();
        let more = |path: &Path| !files.contains(path) && (self.claims)(path);
        for (folder, below) in &self.folders {
            let mut folders: Vec<PathBuf> = vec![folder.clone()];
            while let Some(dir) = folders.pop() {
                let entries = match fs::read_dir(&dir) {
                    Ok(entries) => entries,
                    // One of a set's folders may not be there.
                    Err(e) if e.kind() == ErrorKind::NotFound && dir == *folder => continue,
                    Err(_) => return Err(NotHeld::Unknown),
                };
                for entry in entries {
                    let entry = entry.map_err(|_| NotHeld::Unknown)?;
                    let (path, what) = (entry.path(), entry.metadata());
                    let what = what.map_err(|_| NotHeld::Unknown)?;
                    let link = what.file_attributes() & ATTRIBUTE_REPARSE_POINT != 0;
                    if *below && what.is_dir() && !link {
                        folders.push(path);
                    } else if more(&path) {
                        return Err(NotHeld::Changed);
                    }
                }
            }
        }
        Ok(())
    }
}
