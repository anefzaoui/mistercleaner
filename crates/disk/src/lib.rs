//! Tools > Disk Analyzer (#26): what takes the space in a folder or on a drive, by kind of file, by
//! file and by folder. It only counts; nothing here opens or changes a file.
//!
//! - [`kinds`]: the kinds of file, by the end of the name;
//! - [`mod@walk`]: the walk on several threads, over a [`walk::Source`] that lists one folder;
//! - [`report`]: what the walk found, and leaving a file or folder out of it again;
//! - [`tree`]: the folders as rows, the open ones with what is in them.

pub mod kinds;
pub mod report;
pub mod tree;
pub mod walk;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

pub use kinds::{Kind, Kinds};
pub use report::{FileRow, Folder, Largest, LeftOut, Report, Tally};
pub use walk::{Ask, Entry, Outcome, Progress, Source, What, walk};
