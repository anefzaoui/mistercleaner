//! How fragmented a drive is, and what exactly that means.

use crate::Bitmap;
use crate::raw::Extent;

/// How many fragments a file is in: runs of clusters that lie one after the other on the drive. Two
/// extents that touch are one. A hole has no place on the drive, so it is skipped and splits nothing.
/// A file with no cluster of its own (empty, or kept in the file table) has none.
pub fn fragments(extents: &[Extent]) -> usize {
    let mut n = 0;
    let mut end = None;
    for e in extents {
        let Some(lcn) = e.lcn else { continue };
        if end != Some(lcn) {
            n += 1;
        }
        end = Some(lcn + e.len);
    }
    n
}

/// A part of a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    pub part: u64,
    pub whole: u64,
}

impl Share {
    /// 0 to 1; 0 of nothing.
    pub fn fraction(self) -> f32 {
        if self.whole == 0 {
            0.0
        } else {
            (self.part as f64 / self.whole as f64).clamp(0.0, 1.0) as f32
        }
    }

    /// "23 %". Never "0 %" for some, never "100 %" for less than all.
    pub fn text(self) -> String {
        let Share { part, whole } = self;
        if part == 0 || whole == 0 {
            return "0 %".into();
        }
        if part >= whole {
            return "100 %".into();
        }
        let rounded = (u128::from(part) * 200 + u128::from(whole)) / (u128::from(whole) * 2);
        match rounded {
            0 => "under 1 %".into(),
            n => format!("{} %", n.min(99)),
        }
    }
}

/// A drive's figures. Sizes are in clusters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    /// The files that may be moved and have a cluster of their own, and those of them in two
    /// fragments or more.
    pub files: u64,
    pub fragmented_files: u64,
    /// The clusters of both.
    pub clusters: u64,
    pub fragmented_clusters: u64,
    /// The fragments of the fragmented ones.
    pub fragments: u64,
    /// The files that stay where they are, and those of them in two fragments or more.
    pub still: u64,
    pub still_fragmented: u64,
    /// The files Windows didn't let be read, or gave an answer for that can't be right.
    pub unread: u64,
    pub free: u64,
    pub free_runs: u64,
    pub largest_free: u64,
}

impl Figures {
    /// The drive's fragmentation: the clusters of the fragmented files, as a share of the clusters of
    /// all files that may be moved.
    pub fn fragmentation(&self) -> Share {
        Share {
            part: self.fragmented_clusters,
            whole: self.clusters,
        }
    }

    pub(crate) fn count_free(&mut self, bitmap: &Bitmap) {
        for run in bitmap.free_runs() {
            let len = run.end - run.start;
            self.free += len;
            self.free_runs += 1;
            self.largest_free = self.largest_free.max(len);
        }
    }
}
