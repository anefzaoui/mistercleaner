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

/// Remove what an earlier monitor left unfinished in the crashes folder `dir` (held by now): plain
/// files with exactly a staging name of ours, a dump's or a report's, and nothing else. One that a
/// monitor still writes stays: it isn't shared for removing.
pub fn sweep(dir: &Path) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            tracing::warn!("crash monitor: unfinished files weren't looked for: {e}");
            return;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name.to_str().is_some_and(is_staged);
        if !ours || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name = name.to_string_lossy();
        match std::fs::remove_file(entry.path()) {
            Ok(()) => tracing::info!("crash monitor: {name} was left unfinished: removed"),
            Err(e) => tracing::warn!(
                "crash monitor: {name} is still open or can't be removed: it stays ({e})"
            ),
        }
    }
}

/// Whether `name` is one [`stage`] or a report's staging gives: `<when>-<what>.dmp.part` or
/// `.txt.part`, with a number before `.part` past the first (`.dmp-2.part`).
fn is_staged(name: &str) -> bool {
    let Some(rest) = name.strip_suffix(".part") else {
        return false;
    };
    let Some((stem, n)) = rest.split_once(".dmp").or_else(|| rest.split_once(".txt")) else {
        return false;
    };
    let numbered = n.is_empty() || (2..=SAME_NAME).any(|i| n == format!("-{i}"));
    numbered && is_stem(stem)
}

/// Whether `stem` is one [`crate::report::stem`] gives: `2026-11-01_04-12-09-`, then the kind's word.
fn is_stem(stem: &str) -> bool {
    const WHEN: &str = "0000-00-00_00-00-00-";
    let Some((when, what)) = stem.split_at_checked(WHEN.len()) else {
        return false;
    };
    let dated = when.bytes().zip(WHEN.bytes()).all(|(c, like)| match like {
        b'0' => c.is_ascii_digit(),
        _ => c == like,
    });
    dated && KINDS.iter().any(|k| k.word() == what)
}

/// The name without its ending, when `name` is one a finished dump (`dmp`) or report (`txt`) gets:
/// `<when>-<what>`, with a number behind it past the first of that name.
pub(crate) fn finished<'a>(name: &'a str, ending: &str) -> Option<&'a str> {
    let whole = name.strip_suffix(ending)?.strip_suffix('.')?;
    let number = |n: &str| (2..=SAME_NAME).any(|i| n == i.to_string());
    let mut stem = whole;
    // A report's own number can come behind its dump's.
    for _ in 0..2 {
        if let Some((before, n)) = stem.rsplit_once('-')
            && number(n)
            && !is_stem(stem)
        {
            stem = before;
        }
    }
    is_stem(stem).then_some(whole)
}

/// Every kind of report.
const KINDS: [Kind; 4] = [Kind::Crash, Kind::Panic, Kind::Freeze, Kind::Exit];

#[cfg(test)]
mod tests;
