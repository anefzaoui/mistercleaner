//! The Defrag section's own part (#59, docs/defrag.md): where a drive's files lie, how fragmented
//! they are, the map, and what a defragmentation would do. **Nothing here moves a file**, and
//! nothing calls Windows: a drive is asked through [`Volume`], whose answers are the bytes Windows'
//! documented calls give.
//!
//! - `raw`: those bytes, decoded and checked; `read`: a whole drive read with them;
//! - `fixed`: the files that stay where they are;
//! - `figures`: fragments and shares, with their definitions;
//! - `map`: the drive in blocks; `plan`: which file would go where;
//! - `made_up`: drives that don't exist, for the page and the tests.
//!
//! Places are in clusters, the file system's smallest unit: an LCN counts them from the start of the
//! drive, a VCN from the start of a file.

mod bitmap;
mod figures;
mod fixed;
pub mod made_up;
mod map;
mod plan;
mod raw;
mod read;

#[cfg(test)]
mod tests;

pub use bitmap::Bitmap;
pub use figures::{Figures, Share, fragments};
pub use fixed::{Still, still};
pub use map::{Cell, State, cell_at, cells, fragmented_in};
pub use plan::{Move, No, Piece, Plan, Stay, plan, refused};
pub use raw::{Extent, Odd};
pub use read::{Analysis, Answer, File, Progress, Seen, Stop, Volume, analyze};

/// What a drive is built like, as far as Windows says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Reading from another place takes time ("seek penalty"): a hard disk.
    HardDisk,
    /// It takes none: an SSD.
    Ssd,
    /// Windows doesn't say. Treated as an SSD where it matters: it may be one.
    Unknown,
}

impl Kind {
    /// From Windows' answer to the "seek penalty" question; none when it gave none.
    pub fn from_seek_penalty(answer: Option<bool>) -> Kind {
        match answer {
            Some(true) => Kind::HardDisk,
            Some(false) => Kind::Ssd,
            None => Kind::Unknown,
        }
    }
}

/// What is known of a drive before its files are read; this needs no administrator, except for
/// the two that may be missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `D:`.
    pub name: String,
    pub label: String,
    pub kind: Kind,
    /// As Windows names it: `NTFS`, `FAT32`, `exFAT`.
    pub file_system: String,
    /// Bytes.
    pub size: u64,
    pub free: u64,
    /// Can be written to, and is a drive of this PC.
    pub writable: bool,
    /// Marked for a check (`chkdsk`); none when it isn't known.
    pub dirty: Option<bool>,
    /// BitLocker is encrypting or decrypting it now; none when it isn't known.
    pub encrypting: Option<bool>,
}
