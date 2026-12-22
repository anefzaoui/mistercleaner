//! A dump's file: written under a staging name (`<name>.dmp.part`), and given its `.dmp` name only once
//! it is whole. Until then it is marked to go when its handle closes, so Windows removes it however
//! the monitor ends, in the middle of the dump too. What that can't cover (the power going, or the
//! monitor ended between the mark taken off and the rename) keeps its staging name, and the next
//! monitor removes it ([`sweep`]).
//!
//! The mark and the rename go by the open file, never by its path. They need calls into Windows, which
//! are the app's (win32.rs `dump_file`), and no hard links: a FAT disk has them too.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use crate::protocol::Kind;
use crate::report::{SAME_NAME, numbered, stage_options, staged};

/// What Windows does with an open file, by its handle.
#[derive(Clone, Copy)]
pub struct ByHandle {
    /// Mark it to be removed when its last handle closes (`true`), or take that mark off.
    pub going: fn(&File, bool) -> io::Result<()>,
    /// Give it another name in the folder it is in, `to`'s, never one that is taken
    /// (`ErrorKind::AlreadyExists`).
    pub rename: fn(&File, &Path) -> io::Result<()>,
}

/// A new file for the dump `name` in the crashes folder `dir`, open for writing under its staging
/// name, and its path. The folder is taken as [`crate::place`] says.
pub fn stage(dir: &Path, name: &str, by: ByHandle) -> io::Result<(File, PathBuf)> {
    let dir = crate::place::made(dir)?;
    let (file, path) = staged(&dir, &format!("{name}.dmp"), &mut stage_options())?;
    if let Err(e) = (by.going)(&file, true) {
        // It is still never taken for a dump, and the next monitor removes it.
        tracing::warn!("crash monitor: an unfinished dump would stay until the next start: {e}");
    }
    Ok((file, path))
}

/// The dump written to `file` ([`stage`]'s, at `staged`), whole now: on the disk, then given the first
/// free name of `<name>.dmp`, `<name>-2.dmp`... It is removed when that fails.
pub fn place(file: File, staged: &Path, by: ByHandle) -> io::Result<PathBuf> {
    let placed = placed(&file, staged, by);
    if placed.is_err() {
        // Marked again, or, where that can't be, by its path: its folder is the one the monitor holds.
        let marked = (by.going)(&file, true);
        drop(file);
        if marked.is_err() {
            let _ = std::fs::remove_file(staged);
        }
    }
    placed
}

fn placed(file: &File, staged: &Path, by: ByHandle) -> io::Result<PathBuf> {
    let name = staged
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|n| n.split_once(".dmp"))
        .map(|(name, _)| name)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    file.sync_all()?;
    (by.going)(file, false)?;
    for n in 1..=SAME_NAME {
        let to = staged.with_file_name(numbered(name, n, "dmp"));
        match (by.rename)(file, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{SAME_NAME} dumps named {name}"),
    ))
}

