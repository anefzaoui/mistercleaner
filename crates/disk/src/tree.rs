//! The folders as the rows of a tree: the one looked through first, under each open folder what is
//! in it.

use std::collections::HashSet;

use crate::report::{Report, Tally};

/// The most folders shown in one folder: the largest. The rest are one row together.
pub const MOST_IN_ONE: usize = 1000;

/// What a row stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Row {
    Folder(u32),
    /// The files directly in this folder, beside its folders.
    Files(u32),
    /// The folders of this one that are past [`MOST_IN_ONE`].
    Rest(u32),
}

impl Row {
    /// Its number in a list: the same for the same thing, whatever is open.
    pub fn id(self) -> usize {
        match self {
            Row::Folder(i) => i as usize * 3,
            Row::Files(i) => i as usize * 3 + 1,
            Row::Rest(i) => i as usize * 3 + 2,
        }
    }

    pub fn from_id(id: usize) -> Row {
        let i = (id / 3) as u32;
        match id % 3 {
            0 => Row::Folder(i),
            1 => Row::Files(i),
            _ => Row::Rest(i),
        }
    }

    /// What it stands for, together.
    pub fn tally(self, r: &Report) -> Tally {
        match self {
            Row::Folder(i) => r.folders[i as usize].total,
            Row::Files(i) => r.folders[i as usize].own(),
            Row::Rest(i) => {
                let mut all = Tally::default();
                for c in largest(r, i).iter().skip(MOST_IN_ONE) {
                    all.join(r.folders[*c as usize].total);
                }
                all
            }
        }
    }

    /// The folder it is in; none for the one looked through.
    pub fn parent(self, r: &Report) -> Option<u32> {
        match self {
            Row::Folder(i) => r.folders[i as usize].parent,
            Row::Files(i) | Row::Rest(i) => Some(i),
        }
    }

    /// Whether it has something to open.
    pub fn opens(self, r: &Report) -> bool {
        matches!(self, Row::Folder(i) if !r.folders[i as usize].children.is_empty())
    }
}

/// The folders in folder `i`, largest first.
fn largest(r: &Report, i: u32) -> Vec<u32> {
    let mut all = r.folders[i as usize].children.clone();
    let key = |c: &u32| {
        let f = &r.folders[*c as usize];
        (std::cmp::Reverse((f.total.on_disk, f.total.size)), &f.name)
    };
    all.sort_by(|a, b| key(a).cmp(&key(b)));
    all
}

/// Puts the rows in one folder in another order.
pub type Sort<'a> = &'a dyn Fn(&mut Vec<Row>);

/// The rows with the folders in `open` open, each with how deep it is. `sort` orders the rows in one
/// folder; without it the largest come first.
pub fn rows(r: &Report, open: &HashSet<u32>, sort: Option<Sort>) -> Vec<(Row, usize)> {
    let mut out = Vec::new();
    // What is still to be shown, the next one last: a tree can be deeper than a thread's stack.
    let mut todo = vec![(Row::Folder(0), 0)];
    while let Some((row, depth)) = todo.pop() {
        out.push((row, depth));
        let Row::Folder(i) = row else { continue };
        if !row.opens(r) || !open.contains(&i) {
            continue;
        }
        let folders = largest(r, i);
        let mut inside: Vec<Row> = folders
            .iter()
            .take(MOST_IN_ONE)
            .map(|c| Row::Folder(*c))
            .collect();
        let own = r.folders[i as usize].own();
        if own.files > 0 {
            let at = inside
                .iter()
                .position(|c| c.tally(r).on_disk < own.on_disk)
                .unwrap_or(inside.len());
            inside.insert(at, Row::Files(i));
        }
        if let Some(sort) = sort {
            sort(&mut inside);
        }
        if folders.len() > MOST_IN_ONE {
            inside.push(Row::Rest(i));
        }
        todo.extend(inside.into_iter().rev().map(|c| (c, depth + 1)));
    }
    out
}
