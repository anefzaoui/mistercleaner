//! Reading a drive: its bitmap, then where each file lies.

use std::collections::HashSet;
use std::ops::Range;

use crate::raw::{self, Extent, Odd};
use crate::{Bitmap, Figures, State, Still, fragments, still};

/// The bytes a call gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Whole(Vec<u8>),
    /// The buffer was too small for all of it (`ERROR_MORE_DATA`): the rest is asked for next.
    More(Vec<u8>),
}

/// A file as it is found, before it is known where it lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// From the drive's first folder on: `\Users\someone\a.txt`.
    pub path: String,
    /// The file system's number for it: one file with two names is read once. None where the file
    /// system has no numbers.
    pub id: Option<u128>,
    /// Bytes.
    pub size: u64,
}

/// What is asked of a drive. Reading only. An `Err` is Windows' error number.
pub trait Volume {
    /// `FSCTL_GET_VOLUME_BITMAP` from cluster `from` on.
    fn bitmap(&self, from: u64) -> Result<Answer, u32>;
    /// `FSCTL_GET_NTFS_VOLUME_DATA`; none on another file system.
    fn ntfs(&self) -> Result<Option<Vec<u8>>, u32>;
    /// Bytes in a cluster.
    fn cluster(&self) -> u64;
    /// Calls `each` with every file and folder, until it says `false`.
    fn files(&self, each: &mut dyn FnMut(Seen) -> bool) -> Result<(), u32>;
    /// `FSCTL_GET_RETRIEVAL_POINTERS` of a file from its cluster `from` on; none when it has none
    /// there (`ERROR_HANDLE_EOF`).
    fn extents(&self, file: &Seen, from: u64) -> Result<Option<Answer>, u32>;
}

/// How far a reading is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub files: u64,
    /// The clusters whose file is known, of those in use; 0 of 0 while the bitmap is read.
    pub clusters: u64,
    pub of: u64,
}

/// Why there is no analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    /// Windows' error number.
    Windows(u32),
    Odd(Odd),
}

impl From<Odd> for Stop {
    fn from(odd: Odd) -> Stop {
        Stop::Odd(odd)
    }
}

/// A file in two fragments or more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// Bytes.
    pub size: u64,
    pub extents: Vec<Extent>,
    pub fragments: usize,
    /// Why it stays where it is; none when it may be moved.
    pub still: Option<Still>,
}

impl File {
    /// The clusters it has on the drive.
    pub fn clusters(&self) -> u64 {
        placed(&self.extents)
    }
}

fn placed(extents: &[Extent]) -> u64 {
    extents
        .iter()
        .filter(|e| e.lcn.is_some())
        .map(|e| e.len)
        .sum()
}

/// A drive as it was read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    /// Bytes in a cluster.
    pub cluster: u64,
    pub bitmap: Bitmap,
    /// The free clusters NTFS keeps for its file table.
    pub zone: Range<u64>,
    /// Where the files read lie, and what each is. Whole files are kept as this alone.
    pub(crate) runs: Vec<(Range<u64>, State)>,
    pub fragmented: Vec<File>,
    pub figures: Figures,
}

/// The most extents a file is read with: far more than a file system lets one have.
const MOST_EXTENTS: usize = 1 << 24;

/// Files between two looks at whether to go on.
const PACE: u64 = 64;

/// Reads the whole drive. `go_on` hears how far it is, and ends it by saying `false`.
pub fn analyze(
    volume: &dyn Volume,
    go_on: &mut dyn FnMut(Progress) -> bool,
) -> Result<Analysis, Stop> {
    let start = Progress {
        files: 0,
        clusters: 0,
        of: 0,
    };
    let bitmap = bitmap(volume, &mut || go_on(start))?;
    let clusters = bitmap.clusters();
    let zone = match volume.ntfs().map_err(Stop::Windows)? {
        Some(buf) => {
            let n = raw::ntfs(&buf)?;
            // The bitmap may round the size up to whole bytes; a smaller one is another drive.
            if n.clusters > clusters {
                return Err(Odd::Changed.into());
            }
            n.zone.0..n.zone.1
        }
        None => 0..0,
    };
    let mut out = Analysis {
        cluster: volume.cluster(),
        zone,
        ..Analysis::default()
    };
    out.figures.count_free(&bitmap);
    let mut progress = Progress {
        of: clusters - out.figures.free,
        ..start
    };
    let mut seen: HashSet<u128> = HashSet::new();
    let mut cancelled = !go_on(progress);
    if !cancelled {
        volume
            .files(&mut |file| {
                progress.files += 1;
                if progress.files.is_multiple_of(PACE) && !go_on(progress) {
                    cancelled = true;
                    return false;
                }
                if file.id.is_none_or(|id| seen.insert(id)) {
                    match out.add(volume, file, clusters, &mut || go_on(progress)) {
                        Some(n) => progress.clusters += n,
                        None => cancelled = true,
                    }
                }
                !cancelled
            })
            .map_err(Stop::Windows)?;
    }
    if cancelled || !go_on(progress) {
        return Err(Stop::Cancelled);
    }
    out.bitmap = bitmap;
    Ok(out)
}

impl Analysis {
    /// Reads where `file` lies; how many clusters it has there. None when `go_on` said to stop.
    fn add(
        &mut self,
        volume: &dyn Volume,
        file: Seen,
        clusters: u64,
        go_on: &mut dyn FnMut() -> bool,
    ) -> Option<u64> {
        let extents = match extents(volume, &file, clusters, go_on) {
            Ok(e) => e,
            Err(Stop::Cancelled) => return None,
            // One file that can't be read is no reason to give up the drive: it is counted.
            Err(_) => {
                self.figures.unread += 1;
                return Some(0);
            }
        };
        let (fragments, size) = (fragments(&extents), placed(&extents));
        if fragments == 0 {
            return Some(0);
        }
        let still = still(&file.path);
        let split = fragments > 1;
        let f = &mut self.figures;
        let state = match still {
            Some(why) => {
                f.still += 1;
                f.still_fragmented += u64::from(split);
                if why == Still::FileTable {
                    State::Table
                } else {
                    State::Still
                }
            }
            None => {
                f.files += 1;
                f.clusters += size;
                if split {
                    f.fragmented_files += 1;
                    f.fragmented_clusters += size;
                    f.fragments += fragments as u64;
                    State::Fragmented
                } else {
                    State::Whole
                }
            }
        };
        let runs = extents.iter().filter_map(|e| Some(e.lcn?..e.lcn? + e.len));
        self.runs.extend(runs.map(|r| (r, state)));
        if split {
            self.fragmented.push(File {
                path: file.path,
                size: file.size,
                extents,
                fragments,
                still,
            });
        }
        Some(size)
    }
}

/// The whole bitmap, part by part.
fn bitmap(volume: &dyn Volume, go_on: &mut dyn FnMut() -> bool) -> Result<Bitmap, Stop> {
    let mut bytes: Vec<u8> = Vec::new();
    let mut clusters = None;
    loop {
        if !go_on() {
            return Err(Stop::Cancelled);
        }
        let from = bytes.len() as u64 * 8;
        let (buf, more) = match volume.bitmap(from).map_err(Stop::Windows)? {
            Answer::Whole(b) => (b, false),
            Answer::More(b) => (b, true),
        };
        let part = raw::bitmap(&buf)?;
        // Windows rounds the start down, to a whole byte at the least.
        if part.start > from || !part.start.is_multiple_of(8) {
            return Err(Odd::Start.into());
        }
        let size = part.start + part.left;
        if *clusters.get_or_insert(size) != size {
            return Err(Odd::Changed.into());
        }
        let again = (from - part.start) / 8;
        let new = part.bits.get(again as usize..).unwrap_or_default();
        if more && new.is_empty() {
            return Err(Odd::Stuck.into());
        }
        bytes.extend_from_slice(new);
        if !more || bytes.len() as u64 >= size.div_ceil(8) {
            return Ok(Bitmap::from_bytes(&bytes, size).ok_or(Odd::Short)?);
        }
    }
}

/// All extents of a file, part by part, with a look at whether to go on between two parts.
fn extents(
    volume: &dyn Volume,
    file: &Seen,
    clusters: u64,
    go_on: &mut dyn FnMut() -> bool,
) -> Result<Vec<Extent>, Stop> {
    let mut out: Vec<Extent> = Vec::new();
    let mut from = 0;
    loop {
        let (buf, more) = match volume.extents(file, from).map_err(Stop::Windows)? {
            None => return Ok(out),
            Some(Answer::Whole(b)) => (b, false),
            Some(Answer::More(b)) => (b, true),
        };
        let part = raw::extents(&buf, clusters)?;
        if part.first().is_some_and(|e| e.vcn > from) {
            return Err(Odd::Start.into());
        }
        let had = out.len();
        for e in part {
            // Windows starts with the extent that holds `from`: what is known of it already goes.
            let known = from.saturating_sub(e.vcn);
            if known < e.len {
                out.push(Extent {
                    vcn: e.vcn + known,
                    lcn: e.lcn.map(|l| l + known),
                    len: e.len - known,
                });
            }
        }
        if !more {
            return Ok(out);
        }
        if out.len() == had {
            return Err(Odd::Stuck.into());
        }
        if out.len() > MOST_EXTENTS {
            return Err(Odd::TooMany.into());
        }
        from = out.last().map_or(0, |e| e.vcn + e.len);
        if !go_on() {
            return Err(Stop::Cancelled);
        }
    }
}
