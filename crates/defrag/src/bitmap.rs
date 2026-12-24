//! Which clusters of a drive are in use, a bit for each.

use std::ops::Range;

/// A drive's clusters: in use, or free.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bitmap {
    /// Cluster 0 is the lowest bit of the first word. Bits past the last cluster are 0.
    words: Vec<u64>,
    clusters: u64,
}

impl Bitmap {
    /// `clusters` free clusters.
    pub fn free(clusters: u64) -> Bitmap {
        Bitmap {
            words: vec![0; clusters.div_ceil(64) as usize],
            clusters,
        }
    }

    /// From bytes as Windows gives them: cluster 0 is the lowest bit of the first byte. None when
    /// there are too few for `clusters`; what is past them is dropped.
    pub(crate) fn from_bytes(bytes: &[u8], clusters: u64) -> Option<Bitmap> {
        let bytes = bytes.get(..usize::try_from(clusters.div_ceil(8)).ok()?)?;
        let mut words: Vec<u64> = bytes
            .chunks(8)
            .map(|c| {
                let mut w = [0; 8];
                w[..c.len()].copy_from_slice(c);
                u64::from_le_bytes(w)
            })
            .collect();
        if let (Some(last), over @ 1..) = (words.last_mut(), clusters % 64) {
            *last &= (1 << over) - 1;
        }
        Some(Bitmap { words, clusters })
    }

    /// Bytes as Windows gives them, `most` at most, from cluster `from` (a multiple of 64) on.
    pub(crate) fn bytes(&self, from: u64, most: usize) -> Vec<u8> {
        let left = (self.clusters - from).div_ceil(8);
        let words = &self.words[(from / 64) as usize..];
        let bytes = words.iter().flat_map(|w| w.to_le_bytes());
        bytes.take(most.min(left as usize)).collect()
    }

    pub fn clusters(&self) -> u64 {
        self.clusters
    }

    /// Calls `f` with each word `at` touches and the bits of it that are in `at`.
    fn words(at: Range<u64>, mut f: impl FnMut(usize, u64)) {
        let mut from = at.start;
        while from < at.end {
            let to = at.end.min((from / 64 + 1) * 64);
            let n = to - from;
            let ones = if n == 64 { u64::MAX } else { (1 << n) - 1 };
            f((from / 64) as usize, ones << (from % 64));
            from = to;
        }
    }

    fn within(&self, at: Range<u64>) -> Range<u64> {
        at.start.min(self.clusters)..at.end.min(self.clusters)
    }

    /// Marks clusters as in use; what is past the drive's end is left out.
    pub fn take(&mut self, at: Range<u64>) {
        Bitmap::words(self.within(at), |i, bits| self.words[i] |= bits);
    }

    /// How many clusters of `at` are in use.
    pub fn used(&self, at: Range<u64>) -> u64 {
        let mut n = 0;
        Bitmap::words(self.within(at), |i, bits| {
            n += u64::from((self.words[i] & bits).count_ones());
        });
        n
    }

    /// The first cluster from `from` on that is in use (`used`) or free; the drive's end when there
    /// is none.
    fn next(&self, from: u64, used: bool) -> u64 {
        let flip = if used { 0 } else { u64::MAX };
        let mut at = from;
        while at < self.clusters {
            let rest = (self.words[(at / 64) as usize] ^ flip) >> (at % 64);
            if rest != 0 {
                return (at + u64::from(rest.trailing_zeros())).min(self.clusters);
            }
            at = (at / 64 + 1) * 64;
        }
        self.clusters
    }

    /// The runs of free clusters, from the drive's start.
    pub fn free_runs(&self) -> impl Iterator<Item = Range<u64>> + '_ {
        let mut at = 0;
        std::iter::from_fn(move || {
            let start = self.next(at, false);
            if start >= self.clusters {
                return None;
            }
            at = self.next(start, true);
            Some(start..at)
        })
    }
}
