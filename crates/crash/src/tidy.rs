//! The crash reports kept in the crashes folder, and which of them go (#271): a report and the dump
//! beside it stay together or go together.
//!
//! A start removes what is over the limits ([`tidy`]): more than [`MOST`] reports, one older than
//! [`DAYS`] days, or more than [`ROOM`] in all, the newest kept. The person can remove them all
//! ([`empty`]). Neither ever removes:
//! - a report that wasn't shown yet (its name isn't in the list the caller gives);
//! - one still being written or read: a staging name is no report's, a dump without its report is left
//!   alone for an hour ([`UNFINISHED`]: its report is being made from it), and a file that another
//!   program has open can't be opened to be removed;
//! - a file that isn't ours: only the names the monitor gives, and only when the file starts as a
//!   report or a dump does.
//!
//! The folder is taken as [`crate::place`] says. A file is opened itself, never what a link leads to,
//! looked at through that handle, and removed through the same one.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::dumpfile::{ByHandle, finished};
use crate::place::OPEN_REPARSE_POINT;
use crate::report::FIRST_LINE;

/// The most reports kept.
pub const MOST: usize = 10;
/// How many days a report is kept.
pub const DAYS: u64 = 30;
/// The most room all of them take, in bytes. The newest report is kept whatever it takes.
pub const ROOM: u64 = 100 * 1024 * 1024;

/// How long a dump without a report counts as one whose report is still being made.
const UNFINISHED: Duration = Duration::from_secs(60 * 60);

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// What is kept: how many reports, the room they take with their dumps, how many of them weren't
/// shown yet, and how many more have a file that couldn't be read (never removed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub reports: usize,
    pub bytes: u64,
    pub unseen: usize,
    pub unread: usize,
}

/// What went, and how many reports should have gone but stay (another program has them open, or
/// Windows refused).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gone {
    pub reports: usize,
    pub bytes: u64,
    pub failed: usize,
}

/// What a file of ours is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    /// Before the report's text: it goes first.
    Dump,
    Text,
}

impl What {
    const ALL: [What; 2] = [What::Dump, What::Text];

    fn ending(self) -> &'static str {
        match self {
            What::Dump => "dmp",
            What::Text => "txt",
        }
    }

    /// How a file of it starts.
    fn starts(self) -> &'static [u8] {
        match self {
            What::Dump => b"MDMP",
            What::Text => FIRST_LINE.as_bytes(),
        }
    }
}

/// A report in the folder: its text, its dump, or both.
#[derive(Debug)]
struct Saved {
    /// The files' name without its ending: it starts with when it happened.
    stem: String,
    files: Vec<What>,
    bytes: u64,
    /// Since the last of its files was written.
    age: Duration,
    /// It wasn't shown yet. (A dump without a report never is.)
    unseen: bool,
}

impl Saved {
    fn has_text(&self) -> bool {
        self.files.contains(&What::Text)
    }

    fn path(&self, dir: &Path, what: What) -> PathBuf {
        dir.join(format!("{}.{}", self.stem, what.ending()))
    }
}

/// What is in the crashes folder `dir`; `seen`: the names of the reports shown already.
pub fn kept(dir: &Path, seen: &[String]) -> io::Result<Kept> {
    let (saved, unread) = look(&crate::place::taken(dir)?, seen, SystemTime::now())?;
    Ok(Kept {
        unread,
        reports: saved.len(),
        bytes: saved.iter().map(|s| s.bytes).sum(),
        unseen: saved.iter().filter(|s| s.unseen).count(),
    })
}

/// Removes from the crashes folder `dir` what is over the limits. `seen` as [`kept`]'s: what was shown
/// before this start, so that a report offered now stays for this run. `by`: the app's calls into
/// Windows.
pub fn tidy(dir: &Path, seen: &[String], by: ByHandle) -> io::Result<Gone> {
    let dir = crate::place::taken(dir)?;
    let (saved, _) = look(&dir, seen, SystemTime::now())?;
    Ok(remove(&dir, over(&saved), by))
}

/// Removes every report from the crashes folder `dir` that was shown (`seen`, as [`kept`]'s).
pub fn empty(dir: &Path, seen: &[String], by: ByHandle) -> io::Result<Gone> {
    let dir = crate::place::taken(dir)?;
    let (saved, _) = look(&dir, seen, SystemTime::now())?;
    Ok(remove(&dir, saved.iter().filter(|s| !s.unseen), by))
}

/// The reports in `dir`, the newest first, and how many more have a file that can't be read now. Those
/// aren't in the list, nor is one with a file that isn't what its name says.
fn look(dir: &Path, seen: &[String], now: SystemTime) -> io::Result<(Vec<Saved>, usize)> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
        Err(e) => return Err(e),
    };
    let mut by_stem: BTreeMap<String, Vec<What>> = BTreeMap::new();
    for entry in entries {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        for what in What::ALL {
            if let Some(stem) = finished(name, what.ending()) {
                by_stem.entry(stem.to_owned()).or_default().push(what);
            }
        }
    }
    let (mut all, mut unread) = (Vec::new(), 0);
    for (stem, mut files) in by_stem.into_iter().rev() {
        files.sort_unstable();
        let mut saved = Saved {
            stem,
            files: files.clone(),
            bytes: 0,
            age: Duration::MAX,
            unseen: false,
        };
        let mut refused = false;
        let ours = files.iter().all(|&what| {
            let path = saved.path(dir, what);
            let meta = match ours(&path, what, &mut to_read()) {
                Ok((_, meta)) => meta,
                Err(e) => {
                    refused = e.kind() != io::ErrorKind::InvalidData && is_plain(&path);
                    if refused {
                        tracing::warn!("crash reports: {} can't be read: {e}", saved.stem);
                    }
                    return false;
                }
            };
            saved.bytes += meta.len();
            // One dated ahead of the clock is new.
            let age = meta.modified().map(|t| now.duration_since(t));
            let age = age.ok().and_then(Result::ok).unwrap_or_default();
            saved.age = saved.age.min(age);
            true
        });
        unread += usize::from(refused);
        if !ours || (!saved.has_text() && saved.age < UNFINISHED) {
            continue;
        }
        saved.unseen = saved.has_text() && !seen.contains(&format!("{}.txt", saved.stem));
        all.push(saved);
    }
    Ok((all, unread))
}

/// Whether `path` is a file, not a folder or a link; one that is gone meanwhile isn't.
fn is_plain(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file())
}

/// The reports of `saved` (the newest first) that are over the limits. A dump without a report goes by
/// its age alone, and takes no report's place or room.
fn over(saved: &[Saved]) -> Vec<&Saved> {
    let (mut reports, mut bytes) = (0, 0u64);
    let mut over = Vec::new();
    for s in saved {
        let too_old = s.age > DAY * DAYS as u32;
        let too_much = reports >= MOST || (reports > 0 && bytes.saturating_add(s.bytes) > ROOM);
        if !s.unseen && (too_old || (too_much && s.has_text())) {
            over.push(s);
        } else if s.has_text() {
            reports += 1;
            bytes = bytes.saturating_add(s.bytes);
        }
    }
    over
}

fn remove<'a>(dir: &Path, which: impl IntoIterator<Item = &'a Saved>, by: ByHandle) -> Gone {
    let mut gone = Gone::default();
    for s in which {
        match remove_one(dir, s, by) {
            Ok(()) => {
                gone.reports += 1;
                gone.bytes += s.bytes;
                tracing::info!("crash reports: {} removed", s.stem);
            }
            Err(e) => {
                gone.failed += 1;
                tracing::warn!("crash reports: {} stays: {e}", s.stem);
            }
        }
    }
    gone
}

/// Removes a report's files: none of them unless each could be opened for this program alone and is
/// still ours.
fn remove_one(dir: &Path, s: &Saved, by: ByHandle) -> io::Result<()> {
    let open = |&what| ours(&s.path(dir, what), what, &mut to_remove()).map(|(file, _)| file);
    let files: Vec<File> = s.files.iter().map(open).collect::<io::Result<_>>()?;
    for (n, file) in files.iter().enumerate() {
        if let Err(e) = (by.going)(file, true) {
            // Those marked before it stay too.
            for marked in &files[..n] {
                let _ = (by.going)(marked, false);
            }
            return Err(e);
        }
    }
    Ok(())
}

/// The file at `path` opened with `options`, a link not followed, when it is a plain one that starts
/// as `what` does.
fn ours(
    path: &Path,
    what: What,
    options: &mut OpenOptions,
) -> io::Result<(File, std::fs::Metadata)> {
    const REPARSE_POINT: u32 = 0x400;
    let mut file = options.custom_flags(OPEN_REPARSE_POINT).open(path)?;
    let meta = file.metadata()?;
    let mut start = vec![0; what.starts().len()];
    if !meta.is_file()
        || meta.file_attributes() & REPARSE_POINT != 0
        || !whole(file.read_exact(&mut start))?
        || start != what.starts()
    {
        let why = "it isn't a crash report's file";
        return Err(io::Error::new(io::ErrorKind::InvalidData, why));
    }
    Ok((file, meta))
}

/// Whether a read got all it asked for: false for a file that is shorter.
fn whole(read: io::Result<()>) -> io::Result<bool> {
    match read {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

/// To look at a file: other programs may do with it what they like meanwhile.
fn to_read() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);
    options
}

/// To remove a file: only while no other program has it open.
fn to_remove() -> OpenOptions {
    const GENERIC_READ: u32 = 0x8000_0000;
    const DELETE: u32 = 0x0001_0000;
    let mut options = OpenOptions::new();
    options.access_mode(GENERIC_READ | DELETE).share_mode(0);
    options
}

#[cfg(test)]
mod tests;
