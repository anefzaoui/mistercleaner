//! Tools > Drive Wiper (#28): which drives may be wiped and how ([`drives`], [`plan`]), and the
//! wiping of free space ([`fill`]) with the tidying up after it ([`tidy`]). No call to Windows: a
//! drive is used through [`Disk`], which can do nothing outside one folder of our own.
//!
//! **How free space is wiped.** The space of deleted files is free space, and Windows gives it to
//! new files. So ordinary files are written into a folder of our own until only the room Windows
//! needs is left, and are removed again. No file, setting or key that exists is touched, so there
//! is nothing for the change engine to keep; what is taken away is the chance to recover deleted
//! files, and nothing brings that back.
//!
//! **Nothing may stay.** The files go at the end, on a stop and after an error. For a cut that
//! gives no chance to do so, a [`Note`] of the folder is on the disk before the folder is made; the
//! next start removes what it names ([`tidy::tidy`]).
//!
//! **A whole drive** isn't wiped by anything here. [`drives::Drive::never`] says which drives will
//! never be offered for it; [`plan::plan`] refuses it for every drive.

pub mod drives;
pub mod fill;
pub mod notes;
pub mod plan;
pub mod tidy;

#[cfg(any(test, feature = "fake"))]
pub mod fake;
#[cfg(test)]
mod tests;

pub use notes::{Note, NoteFolder, Notes};

/// Why something on a drive didn't work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No room, or no more of it for this account.
    Full,
    /// The drive isn't there any more, or doesn't answer.
    Gone,
    /// Windows refuses: no right to it, or the drive can't be written to.
    Refused,
    /// The folder is there already.
    Exists,
    /// A link is where our folder was: never followed.
    Link,
    /// Another program holds one of the files, or the folder.
    InUse,
    /// Windows' own number for anything else.
    Other(u32),
}

/// Something in our folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// A plain file: no folder and no link.
    pub plain: bool,
}

/// One folder of ours on one drive, and nothing else of that drive. The files in it have numbers,
/// from 1, and by them the names [`file_name`] gives: a file of any other name can't be written or
/// removed through this.
pub trait Disk {
    /// The bytes that are free for this account.
    fn free(&mut self) -> Result<u64, Fault>;
    /// Makes the folder. One that is there already is [`Fault::Exists`], and isn't used.
    fn make_folder(&mut self) -> Result<(), Fault>;
    /// Makes file `n`, empty. Never opens one that is there.
    fn create(&mut self, n: u32) -> Result<(), Fault>;
    /// Writes into a file made with [`Disk::create`].
    fn write(&mut self, n: u32, at: u64, bytes: &[u8]) -> Result<(), Fault>;
    /// Has what was written into the file on the drive itself when it returns.
    fn flush(&mut self, n: u32) -> Result<(), Fault>;
    /// Removes file `n` for good.
    fn remove(&mut self, n: u32) -> Result<(), Fault>;
    /// What is in the folder; none when there is no such folder on the drive.
    fn list(&mut self) -> Result<Option<Vec<Entry>>, Fault>;
    /// Removes the folder, which has to be empty.
    fn remove_folder(&mut self) -> Result<(), Fault>;
}

/// File `n`'s name in our folder.
pub fn file_name(n: u32) -> String {
    format!("wipe-{n:06}.tmp")
}

/// The number of the file called `name`, when that is exactly a name of ours.
pub fn file_number(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("wipe-")?.strip_suffix(".tmp")?;
    let n = digits.parse().ok().filter(|n| *n > 0)?;
    (file_name(n) == name).then_some(n)
}

/// The name of a wipe's folder: our words and 32 random hexadecimal digits, so that no folder of
/// a person's or of another wipe has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderName(String);

const FOLDER: &str = "Mister Cleaner wipe ";

impl FolderName {
    pub fn from_bytes(random: [u8; 16]) -> FolderName {
        FolderName(random.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// The name with these digits; none for anything but 32 small hexadecimal digits.
    pub fn from_digits(digits: &str) -> Option<FolderName> {
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        (digits.len() == 32 && digits.bytes().all(hex)).then(|| FolderName(digits.to_owned()))
    }

    pub fn digits(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for FolderName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{FOLDER}{}", self.0)
    }
}

/// A new folder's name and what its files' data starts from; none when the system gives no random
/// numbers.
pub fn fresh() -> Option<(FolderName, u64)> {
    let (mut name, mut seed) = ([0; 16], [0; 8]);
    getrandom::fill(&mut name).ok()?;
    getrandom::fill(&mut seed).ok()?;
    Some((FolderName::from_bytes(name), u64::from_ne_bytes(seed)))
}
