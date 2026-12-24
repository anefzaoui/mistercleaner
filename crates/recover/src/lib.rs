//! The Recover section's own part (#60): finds deleted files on NTFS, FAT32 and exFAT, says how much
//! is left of each, and copies them to another drive.
//!
//! - **Only reads.** A disk is anything that is [`Read`] and [`Seek`] ([`Disk`]): nothing here can
//!   write to what it searches. Opening a real drive is the caller's; the tests use small disks
//!   built in code ([`made_up`]).
//! - **Trusts nothing it reads.** Each length, offset and count is checked before it is used; a
//!   damaged or hostile disk costs a wrong or missing file at worst, never a panic, an endless loop
//!   or a large piece of memory. The limits are the constants beside the code that needs them.
//! - **[`quick`]** reads the file system's own records of deleted files, **[`deep`]** then looks in the
//!   free space for files by their content. How a file is rated is in [`judge`].
//! - **[`restore`]** writes copies, only to another drive than the one searched, never over a file.

use std::io::{Read, Seek};
use std::sync::Arc;

mod bytes;
mod carve;
pub mod disk;
mod exfat;
mod fat;
mod finish;
pub mod judge;
pub mod kinds;
pub mod made_up;
mod map;
mod ntfs;
mod recycle;
pub mod restore;
pub mod time;
mod tree;

pub use disk::{Disk, Piece, Place};
pub use judge::{Content, State, Why};
pub use time::When;

/// The most files a search lists; it says so when it stops there ([`Scan::full`]).
pub const MAX_FILES: usize = 500_000;

/// The file system found on a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fs {
    Ntfs,
    Fat32,
    ExFat,
}

impl Fs {
    pub fn label(self) -> &'static str {
        match self {
            Fs::Ntfs => "NTFS",
            Fs::Fat32 => "FAT32",
            Fs::ExFat => "exFAT",
        }
    }
}

/// How Windows had packed a file's content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Packed {
    /// NTFS' own compression.
    Compressed,
    /// The Encrypting File System: readable only with the key of the account it belongs to.
    Encrypted,
}

/// What told of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The file system's record of a deleted file.
    Deleted,
    /// It is still in the Recycle Bin.
    Bin,
    /// Its content alone, found by the deep scan: it has no name, folder or date.
    Content,
}

/// A file that was found.
#[derive(Clone, Debug)]
pub struct Found {
    pub name: String,
    /// FAT32 overwrites the first letter of a deleted file's short name: `_` stands for it.
    pub first_letter_gone: bool,
    /// The folder it was in, from the drive's root: `\Photos\2026`.
    pub folder: Arc<str>,
    /// Whether that is the whole way from the root; else a folder above is gone too.
    pub folder_known: bool,
    pub size: u64,
    pub created: Option<When>,
    pub changed: Option<When>,
    /// Known only for a file that went through the Recycle Bin.
    pub deleted: Option<When>,
    pub place: Place,
    pub packed: Option<Packed>,
    pub origin: Origin,
    pub content: Content,
    pub state: State,
    pub why: Why,
}

/// What a search found.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub fs: Option<Fs>,
    /// The size of a cluster, the unit the file system gives files their room in.
    pub cluster: u64,
    pub files: Vec<Found>,
    /// Records that are damaged: a file may be missing because of each.
    pub damaged: u64,
    /// Stretches of the disk that couldn't be read.
    pub unreadable: u64,
    /// The list is full ([`MAX_FILES`]), or a limit of the search was reached.
    pub full: bool,
    /// It was stopped before its end.
    pub stopped: bool,
    space: Option<map::Space>,
}

/// Why a disk can't be searched by its file system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It holds none of the three file systems, or its first sector is damaged.
    NoFileSystem,
    /// It holds one, but what the search has to start from is damaged.
    Damaged(Fs),
    /// Its first sector can't be read.
    Unreadable,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoFileSystem => write!(f, "no NTFS, FAT32 or exFAT file system was found"),
            Error::Damaged(fs) => write!(f, "the {} file system is damaged", fs.label()),
            Error::Unreadable => write!(f, "the drive couldn't be read"),
        }
    }
}

impl std::error::Error for Error {}

/// What a search is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Reading the records of files.
    Records,
    /// Comparing what is left of the files with their kinds.
    Contents,
    /// Looking through the free space.
    FreeSpace,
}

/// Told how far a search is: the step, how much of it is done and how much there is. Answers
/// whether to go on.
pub type Watch<'a> = &'a mut dyn FnMut(Step, u64, u64) -> bool;

/// Lists the deleted files the file system still has records of, and the files in its Recycle Bin.
pub fn quick<R: Read + Seek>(disk: &mut Disk<R>, watch: Watch) -> Result<Scan, Error> {
    let mut boot = [0u8; 512];
    disk.read(0, &mut boot).map_err(|_| Error::Unreadable)?;
    let mut raw = finish::Raws::default();
    let (fs, mut space) = if let Some(v) = ntfs::Volume::of(&boot, disk.len()) {
        let space = ntfs::scan(disk, &v, &mut raw, watch).ok_or(Error::Damaged(Fs::Ntfs))?;
        (Fs::Ntfs, space)
    } else if let Some(v) = exfat::Volume::of(&boot, disk.len()) {
        let space = exfat::scan(disk, &v, &mut raw, watch).ok_or(Error::Damaged(Fs::ExFat))?;
        (Fs::ExFat, space)
    } else if let Some(v) = fat::Volume::of(&boot, disk.len()) {
        (Fs::Fat32, fat::scan(disk, &v, &mut raw, watch))
    } else {
        return Err(Error::NoFileSystem);
    };
    let mut scan = Scan {
        fs: Some(fs),
        cluster: space.cluster,
        damaged: raw.damaged,
        full: raw.full,
        stopped: raw.stopped,
        ..Scan::default()
    };
    finish::finish(disk, &mut space, raw, &mut scan, watch);
    scan.unreadable = disk.unreadable();
    scan.space = Some(space);
    Ok(scan)
}

/// Adds the files the free space holds by their content. Without a [`quick`] search before it (a disk
/// without a file system: `Scan::default()`), all of the disk is looked through.
pub fn deep<R: Read + Seek>(disk: &mut Disk<R>, scan: &mut Scan, watch: Watch) {
    carve::carve(disk, scan, watch);
    scan.unreadable = disk.unreadable();
}
