//! The drive in blocks of the same number of clusters, each with what is in it.

use std::ops::Range;

use crate::Analysis;

/// What a cluster is, the worst first: a block shows the first of these that is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Fragmented,
    /// A file that stays where it is, or in use by something that wasn't read.
    Still,
    Table,
    Whole,
    Free,
}

impl State {
    pub const ALL: [State; 5] = [
        State::Fragmented,
        State::Still,
        State::Table,
        State::Whole,
        State::Free,
    ];
}

/// A block of the map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Its clusters on the drive.
    pub at: Range<u64>,
    /// How many of them are in each state, in [`State::ALL`]'s order. Together: all of them.
    clusters: [u64; 5],
}

impl Cell {
    pub fn clusters(&self, state: State) -> u64 {
        self.clusters[state as usize]
    }

    /// The worst state in it.
    pub fn shows(&self) -> State {
        let worst = State::ALL.into_iter().find(|s| self.clusters(*s) > 0);
        worst.unwrap_or(State::Free)
    }
}

/// Block `i` of `n` on a drive of `clusters`.
fn range(i: u64, n: u64, clusters: u64) -> Range<u64> {
    let edge = |i: u64| (u128::from(i) * u128::from(clusters) / u128::from(n)) as u64;
    edge(i)..edge(i + 1)
}

/// The block of `n` that cluster `at` of `clusters` is in.
pub fn cell_at(at: u64, n: usize, clusters: u64) -> usize {
    if clusters == 0 {
        return 0;
    }
    ((u128::from(at) + 1) * n as u128)
        .saturating_sub(1)
        .div_euclid(u128::from(clusters)) as usize
}

/// The drive in `most` blocks, or in one for each cluster when it has fewer.
pub fn cells(a: &Analysis, most: usize) -> Vec<Cell> {
    let clusters = a.bitmap.clusters();
    let n = (most as u64).min(clusters);
    let mut out: Vec<Cell> = (0..n)
        .map(|i| Cell {
            at: range(i, n, clusters),
            clusters: [0; 5],
        })
        .collect();
    for (run, state) in &a.runs {
        let mut from = run.start;
        while from < run.end.min(clusters) {
            let cell = &mut out[cell_at(from, n as usize, clusters)];
            let to = run.end.min(cell.at.end);
            cell.clusters[*state as usize] += to - from;
            from = to;
        }
    }
    for cell in &mut out {
        let used = a.bitmap.used(cell.at.clone());
        let known: u64 = cell.clusters.iter().sum();
        // In use, and by no file that was read: nothing is known about it, so nothing touches it.
        cell.clusters[State::Still as usize] += used.saturating_sub(known);
        // A file that moved while the drive was read may be counted twice: the worst goes first, and
        // the block never holds more than it has.
        let mut room = cell.at.end - cell.at.start;
        for n in &mut cell.clusters {
            *n = (*n).min(room);
            room -= *n;
        }
        cell.clusters[State::Free as usize] = room;
    }
    out
}

/// The fragmented files that lie in `at`, by their place in [`Analysis::fragmented`].
pub fn fragmented_in(a: &Analysis, at: &Range<u64>) -> Vec<usize> {
    let inside = |e: &crate::Extent| e.lcn.is_some_and(|l| l < at.end && at.start < l + e.len);
    let files = a.fragmented.iter().enumerate();
    files
        .filter(|(_, f)| f.extents.iter().any(inside))
        .map(|(i, _)| i)
        .collect()
}
