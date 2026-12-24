//! What the finder asks of a disk. Every question reads; none changes anything.

use std::ffi::OsString;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

/// Which file or folder it is, whatever path led to it: two hard links share it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Identity {
    /// The volume's serial number.
    pub volume: u64,
    /// The file's id on it.
    pub id: u128,
}

/// What an entry of a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A junction, a symbolic link, a mounted disk: neither it nor what is behind it is looked at.
    Link,
    /// A file or folder whose content is kept online only: opening it would download it.
    Online,
}

/// An entry of a folder, as its listing has it: nothing is opened for this.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub kind: Kind,
    pub size: u64,
    /// The last write time as Windows keeps it (100 ns since 1601).
    pub modified: u64,
    pub read_only: bool,
    pub hidden: bool,
    pub system: bool,
}

/// What an open file says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// None where the drive keeps no lasting ids (FAT, exFAT).
    pub identity: Option<Identity>,
    /// How many names the file has.
    pub links: u32,
    pub size: u64,
    pub modified: u64,
}

/// An open folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its path as Windows gives it for the open folder: links and short names resolved.
    pub real: PathBuf,
    pub identity: Option<Identity>,
}

/// Why something couldn't be opened or read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// A folder in a cloud folder whose online-only files couldn't be told from the others.
    Cloud,
    /// Surely nothing is there.
    Gone,
    /// It is there, but not what was asked for: a link, a folder, a file kept online only.
    Other,
    /// Another program has it open and lets nobody else in.
    InUse,
    /// Windows doesn't give it, or couldn't read it.
    Unread,
}

/// A file open for reading.
pub trait Content: Read + Seek {
    fn facts(&self) -> Result<Facts, Fail>;
}

pub trait Disk {
    /// The folder `path` leads to, links on the way followed.
    fn resolve(&self, path: &Path) -> Result<Place, Fail>;
    /// The folder at `path`, when that is a folder and no link.
    fn folder(&self, path: &Path) -> Result<Place, Fail>;
    /// Gives each entry of the folder at `path`, until `each` says `false`.
    fn list(&self, path: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), Fail>;
    /// Opens the plain file at `path`: never a link, nor one kept online only. Others may go on
    /// using it.
    fn open(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail>;
    /// As [`Disk::open`], and nobody can write, rename or delete the file until it is let go.
    fn hold(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail>;
}
