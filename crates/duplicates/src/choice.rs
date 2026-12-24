//! What the person ticked, and the plan made of it. One file of each group always stays: a tick that
//! would take the last one is refused here, and a [`Plan`] can't be made of anything else.

use std::collections::{BTreeMap, BTreeSet};

use crate::search::{Group, Twin};

/// A file by its place: its group's number and its own in it.
pub type At = (usize, usize);

/// The ticks. Empty at first: nothing is ticked by itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    ticked: BTreeSet<At>,
}

/// What became of files to tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticked {
    /// Newly ticked.
    pub done: usize,
    /// Groups of which nothing was ticked, as none of their files would have stayed.
    pub last: usize,
    /// Groups whose content wasn't compared: nothing in them can be ticked.
    pub possible: usize,
    /// Groups on a drive the change engine takes no file from.
    pub fixed: usize,
}

/// Why no plan is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nothing is ticked.
    Nothing,
    /// Every file of a group is ticked.
    NoneStays,
    /// The content of a group's files wasn't compared.
    NotCompared,
    /// A group's files can't be told for sure by the change engine (FAT, exFAT).
    NotRemovable,
    /// A tick on a file that isn't there: made for other results.
    Unknown,
    /// More files than are taken at once.
    TooMany,
}

/// The most files that go at once: each is open for a moment.
pub const MOST_AT_ONCE: usize = 10_000;

impl Choice {
    pub fn is_ticked(&self, at: At) -> bool {
        self.ticked.contains(&at)
    }

    pub fn is_empty(&self) -> bool {
        self.ticked.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ticked.len()
    }

    /// The room the ticked files take. One with another name elsewhere frees nothing.
    pub fn bytes(&self, groups: &[Group]) -> u64 {
        let twins = self
            .ticked
            .iter()
            .filter_map(|(g, f)| groups.get(*g)?.files().get(*f));
        twins
            .filter(|t| t.facts.links <= 1)
            .map(|t| t.facts.size)
            .sum()
    }

    /// Ticks `files`. A group that would have none left keeps its ticks as they were: which file
    /// stays is the person's to say.
    pub fn tick(&mut self, groups: &[Group], files: &[At]) -> Ticked {
        let mut out = Ticked::default();
        let mut by_group: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (g, f) in files {
            by_group.entry(*g).or_default().insert(*f);
        }
        for (g, wanted) in by_group {
            let Some(group) = groups.get(g) else { continue };
            if !group.compared() {
                out.possible += 1;
                continue;
            }
            if !group.removable() {
                out.fixed += 1;
                continue;
            }
            let count = group.files().len();
            let new: Vec<usize> = wanted
                .into_iter()
                .filter(|f| *f < count && !self.is_ticked((g, *f)))
                .collect();
            let before = self.ticked.range((g, 0)..=(g, usize::MAX)).count();
            if before + new.len() >= count {
                out.last += 1;
                continue;
            }
            out.done += new.len();
            self.ticked.extend(new.into_iter().map(|f| (g, f)));
        }
        out
    }

    pub fn untick(&mut self, files: &[At]) {
        for at in files {
            self.ticked.remove(at);
        }
    }

    /// The plan: what goes and what stays. Counted again from the groups themselves, whatever the
    /// ticks went through.
    pub fn plan(&self, groups: &[Group]) -> Result<Plan, Refused> {
        if self.ticked.is_empty() {
            return Err(Refused::Nothing);
        }
        if self.ticked.len() > MOST_AT_ONCE {
            return Err(Refused::TooMany);
        }
        let mut by_group: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (g, f) in &self.ticked {
            by_group.entry(*g).or_default().insert(*f);
        }
        let mut plan = Vec::new();
        for (g, ticked) in by_group {
            let group = groups.get(g).ok_or(Refused::Unknown)?;
            if ticked.iter().any(|f| *f >= group.files().len()) {
                return Err(Refused::Unknown);
            }
            if !group.compared() {
                return Err(Refused::NotCompared);
            }
            if !group.removable() {
                return Err(Refused::NotRemovable);
            }
            let (mut go, mut stay) = (Vec::new(), Vec::new());
            for (f, twin) in group.files().iter().enumerate() {
                if ticked.contains(&f) {
                    go.push(twin.clone());
                } else {
                    stay.push(twin.clone());
                }
            }
            if stay.is_empty() {
                return Err(Refused::NoneStays);
            }
            plan.push(Part { go, stay });
        }
        Ok(Plan { parts: plan })
    }

    /// A choice nobody could make by ticking, to try the plan's own check.
    #[cfg(test)]
    pub(crate) fn forced(files: &[At]) -> Choice {
        Choice {
            ticked: files.iter().copied().collect(),
        }
    }
}

/// A group's files that go, and the ones that stay: at least one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub go: Vec<Twin>,
    pub stay: Vec<Twin>,
}

/// What goes and what stays. Only [`Choice::plan`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub(crate) parts: Vec<Part>,
}

impl Plan {
    pub fn count(&self) -> usize {
        self.parts.iter().map(|p| p.go.len()).sum()
    }

    pub fn bytes(&self) -> u64 {
        let go = self.parts.iter().flat_map(|p| &p.go);
        go.filter(|t| t.facts.links <= 1)
            .map(|t| t.facts.size)
            .sum()
    }

    /// For the question: each file that goes, and one of its group that stays.
    pub fn lines(&self) -> Vec<(&Twin, &Twin)> {
        self.parts
            .iter()
            .flat_map(|p| p.go.iter().map(|t| (t, &p.stay[0])))
            .collect()
    }
}
