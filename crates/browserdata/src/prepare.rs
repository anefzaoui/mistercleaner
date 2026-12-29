//! The edited copy: made, edited and checked in a folder of ours, with the browser's files only read.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mcl_cleaners::sets::{Kind, Set};
use sha2::{Digest, Sha256};

use crate::edits::{Job, LAST_FOLDER};
use crate::rows::NEVER;
use crate::{Stays, settings, sqlite};

/// The largest file that is edited, its `-wal` included. Every row is read twice, and the drive needs
/// room for a copy.
pub const MOST: u64 = 1 << 30;

/// The files beside a database that are its own.
pub(crate) const SIDES: [&str; 3] = ["-wal", "-shm", "-journal"];

/// What a file looked like, to tell later that it is still the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified: SystemTime,
}

impl Stamp {
    /// `None`: it isn't there. A link or a folder in its place is an error.
    pub fn of(path: &Path) -> Result<Option<Stamp>, Stays> {
        match fs::symlink_metadata(path) {
            Ok(m) if m.is_file() => Ok(Some(Stamp {
                len: m.len(),
                modified: m.modified()?,
            })),
            Ok(_) => Err(Stays::Changed),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// A checked copy, ready to take the place of a browser's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    /// The copy: one whole file, with nothing beside it.
    pub copy: PathBuf,
    /// SHA-256 of the copy, looked at again right before it goes in.
    pub hash: [u8; 32],
    /// The browser's file it is for.
    pub file: PathBuf,
    /// The files that have to go away with it, itself included, as they were when they were copied.
    pub old: Vec<(PathBuf, Stamp)>,
    /// The browser's lock files, to be asked again.
    pub locks: Vec<PathBuf>,
    /// The entries that go: downloads, form entries, settings. 0 for compacting.
    pub entries: u64,
    /// How much smaller the file and what belongs to it get.
    pub freed: u64,
}

/// Copies `set` into `work`, an empty folder of the caller's on the same drive, edits the copy and
/// checks it. `set` comes from `mcl_cleaners::sets::group`, which lets one go only while its browser
/// is closed. The set's own files are only read. After an error `work` holds leftovers the caller
/// deletes, with entries of the person's in them.
pub fn prepare(set: &Set, job: Job, work: &Path) -> Result<Prepared, Stays> {
    let database = job.edit().is_some();
    let right = if database {
        Kind::Sqlite
    } else {
        Kind::BrowserFile
    };
    if set.kind != right {
        return Err(Stays::Damaged);
    }
    let file = main_of(set).ok_or(Stays::Damaged)?;
    let name = file.file_name().ok_or(Stays::Damaged)?;
    if NEVER.iter().any(|n| name.eq_ignore_ascii_case(n)) {
        return Err(Stays::Failed("a file of passwords".into()));
    }
    if fs::read_dir(work)?.next().is_some() {
        return Err(Stays::Failed("the folder for the copy isn't empty".into()));
    }

    let old = stamps(&set.files)?;
    let size: u64 = old.iter().map(|(_, s)| s.len).sum();
    if size > MOST {
        return Err(Stays::TooBig);
    }
    let len_of = |side: &str| {
        let side = beside(file, side);
        old.iter()
            .find(|(p, _)| same_name(p, &side))
            .map_or(0, |(_, s)| s.len)
    };
    if len_of("-journal") > 0 {
        return Err(Stays::Unfinished);
    }

    let copy = work.join(name);
    fs::copy(file, &copy)?;
    if len_of("-wal") > 0 {
        // The newest rows are in it. The `-shm` is only its index, which SQLite makes anew.
        fs::copy(beside(file, "-wal"), beside(&copy, "-wal"))?;
    }
    // Written to meanwhile: the two may not belong together.
    if stamps(&set.files)? != old {
        return Err(Stays::Changed);
    }
    if SIDES.iter().map(|s| beside(file, s)).any(|side| {
        fs::symlink_metadata(&side).is_ok() && !old.iter().any(|(p, _)| same_name(p, &side))
    }) {
        return Err(Stays::Changed);
    }

    let entries = match job.edit() {
        Some(edit) => sqlite::apply(&copy, edit)?,
        None => {
            let text = String::from_utf8(fs::read(&copy)?).map_err(|_| Stays::Damaged)?;
            let (text, gone) = settings::without(&text, LAST_FOLDER)?;
            fs::write(&copy, text)?;
            gone
        }
    };
    if SIDES
        .iter()
        .any(|s| fs::symlink_metadata(beside(&copy, s)).is_ok())
    {
        return Err(Stays::Differs("a part of it is in a second file".into()));
    }
    fs::OpenOptions::new().write(true).open(&copy)?.sync_all()?;
    let now = fs::metadata(&copy)?.len();
    let freed = size.saturating_sub(now);
    if entries == 0 && freed == 0 && database {
        return Err(Stays::Nothing);
    }
    Ok(Prepared {
        hash: hash_of(&copy)?,
        copy,
        file: file.to_path_buf(),
        old,
        locks: set.locks.clone(),
        entries,
        freed,
    })
}

/// The database of a set, or the one file of it.
fn main_of(set: &Set) -> Option<&Path> {
    let mut mains = set.files.iter().filter(|f| {
        let name = f.to_string_lossy().to_lowercase();
        !SIDES.iter().any(|s| name.ends_with(s))
    });
    let main = mains.next()?;
    mains.next().is_none().then_some(main)
}

pub(crate) fn beside(file: &Path, side: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(side);
    name.into()
}

pub(crate) fn same_name(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn stamps(files: &[PathBuf]) -> Result<Vec<(PathBuf, Stamp)>, Stays> {
    files
        .iter()
        .map(|f| Ok((f.clone(), Stamp::of(f)?.ok_or(Stays::Changed)?)))
        .collect()
}

pub fn hash_of(file: &Path) -> Result<[u8; 32], Stays> {
    let mut hash = Sha256::new();
    let mut from = fs::File::open(file)?;
    let mut part = vec![0; 1 << 16];
    loop {
        match std::io::Read::read(&mut from, &mut part)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&part[..n]),
        }
    }
}
