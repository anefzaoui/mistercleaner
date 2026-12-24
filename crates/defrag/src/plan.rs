//! What a defragmentation would do: each fragmented file as a whole into a run of free clusters, or
//! not at all. **A plan is only ever shown**: nothing here, and nothing in the app, carries one out.

use std::collections::BTreeSet;
use std::ops::Range;

use crate::{Analysis, Drive, Kind, Still};

/// Why no plan is made for a drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    /// Where a file lies costs an SSD no time, and each move wears it.
    Ssd,
    /// It may be an SSD.
    KindNotKnown,
    /// A network drive, a CD, or one that can only be read.
    NotWritable,
    /// Not NTFS, FAT or FAT32.
    FileSystem,
    /// Its tables may be wrong: a check comes first.
    MarkedForCheck,
    /// BitLocker is moving its content already.
    Encrypting,
    /// Whether it is marked for a check, or being encrypted, isn't known.
    NotSure,
}

/// Why no plan is made for `drive`, if so. A question without an answer is a no.
pub fn refused(drive: &Drive) -> Option<No> {
    match drive.kind {
        Kind::Ssd => return Some(No::Ssd),
        Kind::Unknown => return Some(No::KindNotKnown),
        Kind::HardDisk => {}
    }
    if !drive.writable {
        return Some(No::NotWritable);
    }
    let known = ["NTFS", "FAT32", "FAT"];
    if !known
        .iter()
        .any(|f| drive.file_system.eq_ignore_ascii_case(f))
    {
        return Some(No::FileSystem);
    }
    match (drive.dirty, drive.encrypting) {
        (Some(true), _) => Some(No::MarkedForCheck),
        (_, Some(true)) => Some(No::Encrypting),
        (Some(false), Some(false)) => None,
        _ => Some(No::NotSure),
    }
}

/// An extent of a file and where it would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub vcn: u64,
    pub from: u64,
    pub to: u64,
    pub len: u64,
}

/// A file that would come to lie in one piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Its place in [`Analysis::fragmented`].
    pub file: usize,
    /// Its first cluster on the drive after the move.
    pub to: u64,
    pub pieces: Vec<Piece>,
}

/// Why a fragmented file would stay as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stay {
    Still(Still),
    /// No run of free clusters is left that holds all of it.
    NoRoom,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub moves: Vec<Move>,
    /// The files that stay, by their place in [`Analysis::fragmented`].
    pub stay: Vec<(usize, Stay)>,
    /// The clusters that would be moved.
    pub clusters: u64,
    /// Under 15 % of the drive is free: what Microsoft says its own tool needs to do the whole job.
    pub low_space: bool,
}

/// Plans a defragmentation of `drive`.
pub fn plan(drive: &Drive, a: &Analysis) -> Result<Plan, No> {
    if let Some(no) = refused(drive) {
        return Err(no);
    }
    let mut out = Plan {
        low_space: u128::from(a.figures.free) * 100 < u128::from(a.bitmap.clusters()) * 15,
        ..Plan::default()
    };
    // By length, then by place: the first that is long enough is the smallest.
    let mut room: BTreeSet<(u64, u64)> = room(a);
    let mut files: Vec<(u64, usize)> = Vec::new();
    for (i, f) in a.fragmented.iter().enumerate() {
        match f.still {
            Some(why) => out.stay.push((i, Stay::Still(why))),
            None => files.push((f.clusters(), i)),
        }
    }
    // The largest first: small ones still find room in what is left.
    files.sort_by_key(|&(size, i)| (std::cmp::Reverse(size), i));
    for (size, i) in files {
        let Some(&(len, start)) = room.range((size, 0)..).next() else {
            out.stay.push((i, Stay::NoRoom));
            continue;
        };
        room.remove(&(len, start));
        if len > size {
            room.insert((len - size, start + size));
        }
        let mut to = start;
        let mut pieces = Vec::new();
        for e in &a.fragmented[i].extents {
            // A hole stays one, and takes no room.
            let Some(from) = e.lcn else { continue };
            pieces.push(Piece {
                vcn: e.vcn,
                from,
                to,
                len: e.len,
            });
            to += e.len;
        }
        out.clusters += size;
        out.moves.push(Move {
            file: i,
            to: start,
            pieces,
        });
    }
    out.stay.sort_by_key(|s| s.0);
    Ok(out)
}

/// The runs a file may go to: free in the bitmap, outside NTFS' zone, and where no file that was read
/// lies (the bitmap and the files are read one after the other, and the drive is in use meanwhile).
fn room(a: &Analysis) -> BTreeSet<(u64, u64)> {
    let mut taken: Vec<&Range<u64>> = a.runs.iter().map(|r| &r.0).collect();
    taken.push(&a.zone);
    taken.retain(|t| !t.is_empty());
    taken.sort_by_key(|t| t.start);
    let mut taken = taken.into_iter().peekable();
    let mut out = BTreeSet::new();
    // The furthest end of what is taken so far.
    let mut end = 0;
    for run in a.bitmap.free_runs() {
        let mut at = run.start.max(end);
        while let Some(t) = taken.next_if(|t| t.start < run.end) {
            if t.start > at {
                out.insert((t.start - at, at));
            }
            end = end.max(t.end);
            at = at.max(end);
        }
        if at < run.end {
            out.insert((run.end - at, at));
        }
    }
    out
}
