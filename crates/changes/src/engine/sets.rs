//! Sets: files that are worth something only together (a database with its `-wal`, a LevelDB folder, a
//! registry hive with its logs). They go together or stay, come back together or not at all, and one
//! that a crash cut in two is made whole at the next start. docs/ARCHITECTURE.md says why ("A database
//! goes through the change engine like everything else, as one set").
//!
//! Where a set stands is always asked of the disk, by the id of each file, never told from the journal's
//! last word: a file is held, or at its place as it was, or neither.

use super::*;
use crate::names::{Names, in_the_way};
use crate::system::{Coming, Going, SetError, Staying};

/// A set of a preview.
#[derive(Clone, Debug)]
pub(super) struct SetOf {
    pub(super) first: u32,
    pub(super) last: u32,
    names: Vec<Names>,
    /// The lock files of its program ([`Preview::locked_by`]).
    locks: Vec<PathBuf>,
}

/// A set of which a part is held and the rest isn't, which neither a start nor an undo makes whole: its
/// program made a new database, or deleted a file of the old one, before Mister Cleaner started again.
/// Nothing of it is deleted by a purge. It can be undone once nothing is in the way, or its held
/// files taken out ([`Engine::take_out`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HalfSet {
    pub batch: u64,
    /// The first change of the set: what [`Engine::take_out`] asks for.
    pub set: u32,
    /// The files that are held, by the places they came from.
    pub held: Vec<PathBuf>,
    /// Those that aren't: at their places still, or gone.
    pub not_held: Vec<PathBuf>,
    /// Not settled yet, since its program is open or a file couldn't be looked at: the next start tries
    /// again.
    pub waiting: bool,
}

/// A change of a chunk about to be made: its number, its step, and what the preview saw.
pub(super) type Made3 = (u32, Step, Option<OnDisk>);

impl Preview {
    /// The same preview, its changes `first` to `last` one set, in the order they go: all of them go or
    /// none does, they come back together or not at all, and none is deleted for good before all are
    /// held. Only for files to clean ([`Change::Clean`]). When the preview refuses one, or one is
    /// gone, all stay; when one of them didn't fit, all wait for the next clean.
    ///
    /// What else belongs to it is told by [`Preview::belongs`], and what shows that its program is open by
    /// [`Preview::locked_by`]. A file is in one set: one that shares a file with an earlier one is
    /// none, and all of both stays ([`Refusal::TwoSets`]).
    pub fn together(mut self, first: u32, last: u32) -> Preview {
        // Those there are share no file, so the last ones say all.
        let shared = self.sets.range(..=last).rev();
        let shared: Vec<(u32, u32)> = shared
            .map(|(_, s)| (s.first, s.last))
            .take_while(|(_, end)| *end >= first)
            .collect();
        if !shared.is_empty() {
            for (first, last) in shared.into_iter().chain([(first, last)]) {
                let of_set = self.items_of(first, last);
                for item in &mut self.items[of_set] {
                    if item.action == Action::Apply {
                        item.action = Action::Refused(Refusal::TwoSets);
                    }
                }
            }
            return self;
        }
        let of_set = self.items_of(first, last);
        if self.rest > 0 && of_set.len() < (last - first + 1) as usize {
            for item in &mut self.items[of_set.clone()] {
                if item.action == Action::Apply {
                    item.action = Action::Refused(Refusal::NoRoom);
                    self.rest += 1;
                }
            }
        }
        for item in &mut self.items[of_set] {
            let file = matches!(item.change, Change::Clean { .. })
                && item.seen.is_none_or(|s| s.kind == EntryKind::File);
            if item.action == Action::Apply && !file {
                item.action = Action::Refused(Refusal::NotAFile);
            }
        }
        self.keep_whole(first, last);
        let set = SetOf {
            first,
            last,
            names: Vec::new(),
            locks: Vec::new(),
        };
        self.sets.insert(first, set);
        self
    }

    /// Where the items of these changes are: a list has them in the order of their numbers.
    pub(super) fn items_of(&self, first: u32, last: u32) -> std::ops::Range<usize> {
        let start = self.items.partition_point(|i| i.seq < first);
        start..self.items.partition_point(|i| i.seq <= last).max(start)
    }

    /// Where one of a set stays, by now, all of it does.
    pub(super) fn keep_sets_whole(&mut self) {
        let sets: Vec<(u32, u32)> = self.sets.values().map(|s| (s.first, s.last)).collect();
        for (first, last) in sets {
            self.keep_whole(first, last);
        }
    }

    fn keep_whole(&mut self, first: u32, last: u32) {
        let of_set = self.items_of(first, last);
        #[cfg(test)]
        LOOKED.set(LOOKED.get() + of_set.len());
        let items = &mut self.items[of_set];
        let stays = items.iter().find_map(|i| {
            let left = i.left().or(match &i.action {
                Action::Refused(r) => Some(r.into()),
                _ => None,
            })?;
            Some((i.seq, left))
        });
        let Some((seq, left)) = stays else { return };
        for item in items {
            if item.action == Action::Apply {
                item.action = Action::Refused(Refusal::OfSet(seq, left));
            }
        }
    }

    /// The same preview, with the names of everything that belongs to the set that starts with change
    /// `first` ([`Preview::together`]), its own files and any its program could make beside them.
    /// One that is there and isn't a file of the set means that the database changed: the set doesn't
    /// go, and doesn't come back, `force` or not. Kept in the journal. A database whose names weren't
    /// told stays ([`Preview::known_database`]).
    pub fn belongs(mut self, first: u32, names: Vec<Names>) -> Preview {
        if let Some(set) = self.sets.get_mut(&first) {
            set.names = names;
        }
        self
    }

    /// The same preview, with the lock files of the program whose set starts with change `first`: it has
    /// one of them open as long as it runs. They are opened alone before anything of the set is, and kept
    /// until the last of it has moved; while one can't be, the set stays. Kept in the journal: an undo and
    /// the start after a crash ask them too ([`System::closed`]). None of them may be a file of the
    /// set.
    pub fn locked_by(mut self, first: u32, locks: Vec<PathBuf>) -> Preview {
        if let Some(set) = self.sets.get_mut(&first) {
            set.locks = locks;
        }
        self
    }

    pub(super) fn set_at(&self, seq: u32) -> Option<&SetOf> {
        let (_, set) = self.sets.range(..=seq).next_back()?;
        (seq <= set.last).then_some(set)
    }

    /// The first change of the set `seq` belongs to.
    pub(super) fn set_of(&self, seq: u32) -> Option<u32> {
        self.set_at(seq).map(|s| s.first)
    }

    /// Why a file stays about which not enough was told: of a database without names nothing would notice
    /// what came beside it since, and a lock file the journal can't name couldn't be asked again.
    pub(super) fn not_told(&self, seq: u32) -> Option<String> {
        let written = |p: &PathBuf| path_text(p).is_some() && protect::absolute(p);
        if !self.set_at(seq).is_none_or(|s| s.locks.iter().all(written)) {
            return Some("its program's lock file has no full path: left as it is".to_owned());
        }
        let names = self.set_at(seq).map_or(&[][..], |s| &s.names);
        let told = !names.is_empty()
            && names
                .iter()
                .all(|n| path_text(&n.folder).is_some() && protect::absolute(&n.folder));
        (self.is_database(seq) && !told)
            .then(|| "what else belongs to its database wasn't told: left as it is".to_owned())
    }

    /// Writes into a step what its undo needs to know of its set.
    pub(super) fn tell_set(&self, seq: u32, step: &mut Step) {
        let Some(set) = self.set_at(seq) else { return };
        // All of its files go, or none: which there are is known by now.
        let items = self.items[self.items_of(set.first, set.last)].iter();
        let members: Vec<u32> = items
            .filter(|i| i.action == Action::Apply)
            .map(|i| i.seq)
            .collect();
        if members.first() == Some(&seq) {
            step.belongs.clone_from(&set.names);
            step.locks.clone_from(&set.locks);
        }
        step.members = Some(members.len() as u32);
    }

    /// The sets of a chunk that need more than what is done for a single file, by their first change.
    pub(super) fn sets_in(&self, steps: &[Made3]) -> BTreeMap<u32, Vec<Made3>> {
        let mut sets: BTreeMap<u32, Vec<Made3>> = BTreeMap::new();
        for one in steps {
            if let Some(set) = one.1.set
                && !by_itself(&one.1)
            {
                sets.entry(set).or_default().push(one.clone());
            }
        }
        sets
    }
}

/// Whether a step needs nothing of what is done for a set: a set of one file, beside which nothing
/// matters.
fn by_itself(step: &Step) -> bool {
    let alone = step.members == Some(1) && step.belongs.is_empty() && step.locks.is_empty();
    step.set.is_none() || alone
}

#[cfg(test)]
thread_local! {
    /// How many items were gone through for their sets.
    pub(crate) static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where a file of a set is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Where {
    /// In the holding area, by its id.
    Held,
    /// At its place, by its id, and as it was.
    Here,
    /// Neither; whether something else is at its place.
    Neither { taken: bool },
}

/// A file of a set, and where it is.
#[derive(Clone, Debug)]
struct Member {
    seq: u32,
    step: Step,
    at: Where,
}

impl Member {
    fn place(&self) -> &Path {
        self.step
            .change
            .path()
            .map_or(Path::new(""), |(path, _)| path)
    }
}

/// A set that can come back: all its files, and what belongs to it.
#[derive(Clone, Debug)]
pub(super) struct WayBack {
    members: Vec<Member>,
    names: Vec<Names>,
}

impl WayBack {
    /// Whether this file is held: else it lies at its place already.
    pub(super) fn holds(&self, seq: u32) -> bool {
        let mut members = self.members.iter();
        members.any(|m| m.seq == seq && m.at == Where::Held)
    }
}

/// How the way back of a set ended when it didn't come back.
pub(super) enum NotBack {
    /// All of it is held as before; the lines about its rights.
    Held(UndoError, Vec<Record>),
    /// It is in two halves: the next start settles it.
    Apart(UndoError),
}

impl<S: System> Engine<S> {
    // ---- Going ----

    /// Leaves whole each set of a chunk of which something was left before any was made: `before` has the
    /// lines to be written, `steps` what is to be made after.
    pub(super) fn leave_broken_sets(
        &self,
        batch: u64,
        preview: &Preview,
        chunk: &[&PreviewItem],
        before: &mut Vec<Record>,
        steps: &mut Vec<Made3>,
        report: &mut BatchReport,
    ) {
        let mut wanted: BTreeMap<u32, usize> = BTreeMap::new();
        for item in chunk {
            if let Some(set) = preview.set_of(item.seq) {
                *wanted.entry(set).or_default() += 1;
            }
        }
        for (set, wanted) in wanted {
            let ready: Vec<u32> = steps
                .iter()
                .filter(|(_, step, _)| step.set == Some(set))
                .map(|(seq, ..)| *seq)
                .collect();
            if ready.len() == wanted {
                continue;
            }
            steps.retain(|(seq, ..)| !ready.contains(seq));
            before.retain(|r| !matches!(r, Record::Intent { seq, .. } if ready.contains(seq)));
            let cause = report
                .left
                .iter()
                .find(|(seq, _)| preview.set_of(*seq) == Some(set))
                .copied();
            for seq in ready {
                before.push(self.left_with(batch, seq, cause, report));
            }
        }
    }

    /// A file of a set that stays because of another one.
    fn left_with(
        &self,
        batch: u64,
        seq: u32,
        cause: Option<(u32, Left)>,
        report: &mut BatchReport,
    ) -> Record {
        let reason = match cause {
            Some((of, _)) => format!("change {of}, which belongs to it, stays: left with it"),
            None => "not all that belongs to it could go: left as it is".to_owned(),
        };
        let why = cause.map_or(Left::Refused, |(_, why)| why);
        self.skipped((batch, seq), reason, Some(why), report)
    }

    /// All of a set stays, because of `cause`.
    fn leave_set(
        &self,
        batch: u64,
        set: &[Made3],
        (cause, why, reason): (u32, Left, String),
        report: &mut BatchReport,
    ) -> Vec<Record> {
        tracing::info!(batch, set = set[0].0, ?why, "set left as it is");
        set.iter()
            .map(|(seq, ..)| match *seq == cause {
                true => self.skipped((batch, *seq), reason.clone(), Some(why), report),
                false => self.left_with(batch, *seq, Some((cause, why)), report),
            })
            .collect()
    }

    /// Takes one set, all or none; the lines that say so, and why the batch stops here, if it does.
    pub(super) fn take_set(
        &mut self,
        batch: u64,
        set: &[Made3],
        preview: &Preview,
        guard: &Guard,
        progress: &RunProgress,
        report: &mut BatchReport,
    ) -> (Vec<Record>, Option<(u32, String)>) {
        let _counted: Vec<_> = set.iter().map(|_| progress.one()).collect();
        let first = set[0].0;
        let of = preview.set_at(first);
        // Before anything of the set is opened, and until all of it has moved.
        let _closed = match self.sys.closed(of.map_or(&[][..], |s| &s.locks)) {
            Ok(closed) => closed,
            Err(e) => {
                let cause = (first, Left::InUse, format!("{e}: left as it is"));
                return (self.leave_set(batch, set, cause, report), None);
            }
        };
        let names = of.map_or(&[][..], |s| &s.names);
        let into = match self.way_out(batch, set, guard) {
            Ok(into) => into,
            Err(cause) => return (self.leave_set(batch, set, cause, report), None),
        };
        let taken = self.move_out(batch, set, into, names, &|seq| preview.is_database(seq));
        let failed = match taken {
            Ok(()) => {
                let time = self.now();
                let done = |(seq, ..): &Made3| Record::Done {
                    batch,
                    seq: *seq,
                    time,
                };
                report.done.extend(set.iter().map(|(seq, ..)| *seq));
                return (set.iter().map(done).collect(), None);
            }
            Err(e) => e,
        };
        let at = set[failed.at].0;
        if !failed.apart.is_empty() {
            // Nothing is written of it: the next start finds it open and looks where each file is.
            tracing::error!(batch, set = first, error = %failed.error.log_form(), "set in two halves");
            let why = "a part of what belongs together was moved and couldn't be put back: Mister \
                       Cleaner puts it right at its next start";
            let unknown = set.iter().map(|(seq, ..)| (*seq, why.to_owned()));
            report.unknown.extend(unknown);
            return (Vec::new(), Some((at, format!("{why} ({})", failed.error))));
        }
        let reason = match &failed.other {
            Some(_) => "something that belongs to it came since: left as it is".to_owned(),
            None => format!("{}: left as it is", failed.error),
        };
        let cause = (at, Left::of(&failed.error), reason);
        let halt = stuck(&failed.error).then(|| (at, failed.error.to_string()));
        (self.leave_set(batch, set, cause, report), halt)
    }

    /// Each file of the set checked at its place, with nothing remembered from before; the folder all
    /// go into. An error: which one keeps the set where it is, and why.
    fn way_out(
        &self,
        batch: u64,
        set: &[Made3],
        guard: &Guard,
    ) -> Result<FileId, (u32, Left, String)> {
        for (seq, step, _) in set {
            let (why, reason) = match self.check(&step.change, guard, &mut IdCache::default()) {
                Err(r) => ((&r).into(), r.to_string()),
                Ok(c) if c.target.is_none() => (Left::Gone, "gone since the preview".to_owned()),
                Ok(c) if !same_file(step.id, c.target) => {
                    (Left::Changed, "replaced since the preview".to_owned())
                }
                Ok(_) => continue,
            };
            return Err((*seq, why, format!("{reason}: left untouched")));
        }
        let (seq, step, _) = &set[0];
        self.held_or_err((batch, *seq), step)
            .and_then(|to| self.nearest_folder(&to))
            .map_err(|e| (*seq, Left::of(&e), format!("{e}: left as it is")))
    }

    /// The move itself.
    fn move_out(
        &mut self,
        batch: u64,
        set: &[Made3],
        into: FileId,
        names: &[Names],
        database: &dyn Fn(u32) -> bool,
    ) -> Result<(), SetError> {
        let mut held = Vec::new();
        for (at, (seq, step, seen)) in set.iter().enumerate() {
            let to = self.held_or_err((batch, *seq), step);
            let missing = || SysError::new(ErrorKind::Changed, "it wasn't there at the preview");
            let seen = seen.as_ref().ok_or_else(missing);
            held.push(
                to.and_then(|to| Ok((to, seen?)))
                    .map_err(|e| SetError::at(at, e))?,
            );
        }
        let going: Vec<Going<'_>> = set
            .iter()
            .zip(&held)
            .map(|((seq, step, _), (to, seen))| Going {
                from: step.change.path().map_or(Path::new(""), |(path, _)| path),
                to,
                seen,
                security: step.security.as_deref(),
                // One with other names isn't locked: they share its rights.
                lock: (self.places.is_none() && seen.id.links <= 1).then_some(HELD_SECURITY),
                database: database(*seq),
            })
            .collect();
        self.sys.take_set(&going, into, names)
    }

    // ---- Where it is ----

    /// The set a change of the journal belongs to, when it needs more than what is done for one file.
    pub(super) fn in_set(&self, batch: u64, seq: u32) -> Option<u32> {
        let step = &self.step(batch, seq)?.step;
        step.set.filter(|_| !by_itself(step))
    }

    /// The changes of a set, in the order they went.
    fn steps_of(&self, batch: u64, set: u32) -> impl Iterator<Item = &StepView> {
        // A set is called by its first change, and its changes follow each other.
        let steps = self.batches.get(&batch).into_iter();
        steps
            .flat_map(move |b| b.steps.range(set..))
            .map(|(_, s)| s)
            .take_while(move |s| s.step.set == Some(set))
    }

    /// Whether the journal has all of the set.
    fn all_told(&self, batch: u64, set: u32) -> bool {
        let count = self.steps_of(batch, set).count() as u32;
        self.steps_of(batch, set)
            .all(|s| s.step.members == Some(count))
    }

    /// Where each file of the set is, by its id. An error: it can't be told now.
    fn members(&self, batch: u64, set: u32) -> SysResult<Vec<Member>> {
        self.steps_of(batch, set)
            .map(|s| {
                let (seq, step) = (s.seq, s.step.clone());
                let mine = |id: Option<FileId>| {
                    step.id
                        .zip(id)
                        .is_some_and(|(want, found)| want.same(&found))
                };
                let held = match self.held((batch, seq), &step) {
                    Some(item) => mine(self.sys.file_id(&item)?),
                    None => false,
                };
                let at = if held {
                    Where::Held
                } else {
                    let (path, _) = step.change.path().ok_or_else(|| {
                        SysError::new(ErrorKind::Invalid, "a set with something that is no file")
                    })?;
                    let now = self.sys.path_info(path)?;
                    match now {
                        Some(_)
                            if State::Path(now) == step.old && mine(self.sys.file_id(path)?) =>
                        {
                            Where::Here
                        }
                        _ => Where::Neither {
                            taken: now.is_some(),
                        },
                    }
                };
                Ok(Member { seq, step, at })
            })
            .collect()
    }

    // ---- Coming back ----

    /// The list with every set in it whole, the last of its files first: the one its program looks for
    /// went first and comes back last.
    pub(super) fn whole_sets(&self, list: &[(u64, u32)]) -> Vec<(u64, u32)> {
        let mut seen = HashSet::new();
        let mut all = Vec::with_capacity(list.len());
        for &(batch, seq) in list {
            match self.in_set(batch, seq) {
                None => all.push((batch, seq)),
                Some(set) if seen.insert((batch, set)) => {
                    let mut members: Vec<_> =
                        self.steps_of(batch, set).map(|s| (batch, s.seq)).collect();
                    members.reverse();
                    all.append(&mut members);
                }
                Some(_) => {}
            }
        }
        all
    }

    /// Whether a set can come back now, whole: `force` changes nothing about it, since nothing of it
    /// may lie beside what isn't its own.
    pub(super) fn way_back(
        &self,
        (batch, set): (u64, u32),
        options: UndoOptions,
        standing: &TargetIndex,
        guard: &Guard,
    ) -> Result<WayBack, UndoError> {
        let is = |f: fn(&Status) -> bool| self.steps_of(batch, set).any(|s| f(&s.status));
        if is(|s| matches!(s, Status::Purging | Status::Purged)) {
            return Err(UndoError::Purged);
        }
        if is(|s| matches!(s, Status::Pending | Status::Undoing)) {
            return Err(UndoError::Pending);
        }
        if !is(|s| !matches!(s, Status::Undone | Status::Failed { partial: false })) {
            return Err(match is(|s| *s == Status::Undone) {
                true => UndoError::AlreadyUndone,
                false => UndoError::NothingToUndo,
            });
        }
        for s in self.steps_of(batch, set) {
            let b = &self.batches[&batch];
            let said = b.account.is_none() && options.force;
            if self.foreign(b, &s.step, false) && !said {
                return Err(UndoError::OtherAccount);
            }
            // A later change that still stands on one of its places comes first.
            let target = s.step.change.target(&self.hives);
            if let Some((batch, seq)) = standing.find(&target, (batch, s.seq)) {
                return Err(UndoError::Conflict { batch, seq });
            }
        }
        self.free_way(batch, set, guard)
    }

    /// Whether every place of the set is free, or has the file itself, and nothing else of its names is
    /// there.
    fn free_way(&self, batch: u64, set: u32, guard: &Guard) -> Result<WayBack, UndoError> {
        if !self.all_told(batch, set) {
            let why = "the journal lost a part of what belongs together";
            return Err(UndoError::HoldingMissing(why.to_owned()));
        }
        for s in self.steps_of(batch, set) {
            // Before anything is read there.
            self.check(&s.step.change, guard, &mut IdCache::default())
                .map_err(UndoError::Refused)?;
        }
        let members = self.members(batch, set).map_err(UndoError::System)?;
        let shown = |m: &Member| m.place().display().to_string();
        for m in &members {
            let taken = match m.at {
                Where::Held => self
                    .sys
                    .path_info(m.place())
                    .map_err(UndoError::System)?
                    .is_some(),
                Where::Here => false,
                Where::Neither { taken } => taken,
            };
            if taken {
                return Err(UndoError::InTheWay(shown(m)));
            }
        }
        if let Some(m) = members
            .iter()
            .find(|m| matches!(m.at, Where::Neither { .. }))
        {
            return Err(UndoError::HoldingMissing(format!(
                "{} is neither held nor at its place",
                shown(m)
            )));
        }
        let names: Vec<Names> = members
            .iter()
            .flat_map(|m| m.step.belongs.clone())
            .collect();
        let own: Vec<&Path> = members.iter().map(Member::place).collect();
        match in_the_way(&names, &own, |folder, below| {
            self.sys.entries(folder, below)
        }) {
            Ok(None) => Ok(WayBack { members, names }),
            Ok(Some(found)) => Err(UndoError::InTheWay(found.display().to_string())),
            Err(e) => Err(UndoError::System(e)),
        }
    }

    /// What shows whether the program of a set is open.
    fn locks_of(&self, batch: u64, set: u32) -> Vec<PathBuf> {
        let locks = self.steps_of(batch, set).flat_map(|s| &s.step.locks);
        locks.cloned().collect()
    }

    /// The undo of a set: its program has to be closed, and stays so until the last file is back.
    pub(super) fn undo_set(
        &mut self,
        (batch, set): (u64, u32),
        way: &WayBack,
        guard: &Guard,
    ) -> Result<(), NotBack> {
        let _closed = match self.sys.closed(&self.locks_of(batch, set)) {
            Ok(closed) => closed,
            Err(e) => return Err(NotBack::Held(UndoError::System(e), Vec::new())),
        };
        self.bring_back(batch, way, guard)
    }

    /// Puts a set back; its files that never went stay as they are.
    fn bring_back(&mut self, batch: u64, way: &WayBack, guard: &Guard) -> Result<(), NotBack> {
        // Right before it, as for a single file: a folder swapped for a link since.
        let mut parts = Vec::new();
        for m in way.members.iter().rev().filter(|m| m.at == Where::Held) {
            let ready = self
                .check(&m.step.change, guard, &mut IdCache::default())
                .map_err(UndoError::Refused)
                .and_then(|checked| {
                    self.for_the_way(batch, m, checked.parent)
                        .map_err(UndoError::System)
                });
            match ready {
                Ok(part) => parts.push((m, part)),
                Err(e) => return Err(NotBack::Held(e, Vec::new())),
            }
        }
        let coming: Vec<Coming<'_>> = parts
            .iter()
            .map(|(m, (from, id, into, locked))| Coming {
                from,
                to: m.place(),
                id: *id,
                into: *into,
                security: m.step.security.as_deref().filter(|_| *locked),
                lock: locked.then_some(HELD_SECURITY),
            })
            .collect();
        let own: SysResult<Vec<Staying<'_>>> = way
            .members
            .iter()
            .filter(|m| m.at == Where::Here)
            .map(|m| {
                let id = expect_id(m.step.id)?;
                Ok(Staying {
                    path: m.place(),
                    id,
                })
            })
            .collect();
        let own = own.map_err(|e| NotBack::Held(UndoError::System(e), Vec::new()))?;
        if coming.is_empty() {
            return Ok(());
        }
        let Err(failed) = self.sys.put_back_set(&coming, &way.names, &own) else {
            return Ok(());
        };
        let why = match (&failed.other, failed.error.kind) {
            (Some(found), _) => UndoError::InTheWay(found.display().to_string()),
            (None, ErrorKind::AlreadyExists) => {
                UndoError::InTheWay(coming[failed.at].to.display().to_string())
            }
            _ => UndoError::System(failed.error.clone()),
        };
        tracing::warn!(batch, error = %failed.error.log_form(), apart = failed.apart.len(), "set not put back");
        if !failed.apart.is_empty() {
            return Err(NotBack::Apart(why));
        }
        // Held, whole: it stands, locked down again.
        let locks = way
            .members
            .iter()
            .filter_map(|m| self.lock_again((batch, m.seq), &m.step))
            .collect();
        Err(NotBack::Held(why, locks))
    }

    /// Where a held file is, its id, the folder it goes back into, and whether it is locked down.
    fn for_the_way(
        &self,
        batch: u64,
        m: &Member,
        into: Option<FileId>,
    ) -> SysResult<(PathBuf, FileId, FileId, bool)> {
        let at = (batch, m.seq);
        let from = self.held_or_err(at, &m.step)?;
        let id = expect_id(m.step.id)?;
        // One with other names may never have been locked, and they may have been given another since.
        let shared = self.moved(at, &m.step).is_some_and(|now| now.links > 1);
        let locked = self.places.is_none() && (!shared || self.sys.has_held_security(&from, id)?);
        Ok((from, id, expect_id(into)?, locked))
    }

    // ---- After a crash ----

    /// The sets of the journal that need more than what is done for a single file, and are the account's.
    fn sets_told(&self) -> Vec<(u64, u32)> {
        let mut all: Vec<(u64, u32)> = Vec::new();
        for b in self.batches.values() {
            for s in b.steps.values() {
                let own = || b.account.is_none() || !self.foreign(b, &s.step, false);
                if let Some(set) = self.in_set(b.id, s.seq)
                    && all.last() != Some(&(b.id, set))
                    && own()
                {
                    all.push((b.id, set));
                }
            }
        }
        all
    }

    /// Whether the disk says something else of a set than its last lines: they reached it and the moves they
    /// tell of didn't, as a power cut can leave it. One look at each file, two at one that isn't held.
    fn contradicted(&self, batch: u64, set: u32) -> bool {
        let going = |s: &StepView| matches!(s.status, Status::Purging | Status::Purged);
        !self.steps_of(batch, set).any(going)
            && self.steps_of(batch, set).any(|s| {
                let held = || self.moved((batch, s.seq), &s.step).is_some();
                match s.status {
                    Status::Undone | Status::Failed { partial: false } => held(),
                    Status::Done => !held() && self.lies_here(&s.step).unwrap_or(false),
                    _ => false,
                }
            })
    }

    /// Whether the very file lies at its place, with the size and the write time it had.
    fn lies_here(&self, step: &Step) -> SysResult<bool> {
        let Some((path, _)) = step.change.path() else {
            return Ok(false);
        };
        let now = self.sys.path_info(path)?;
        Ok(now.is_some()
            && State::Path(now) == step.old
            && step
                .id
                .zip(self.sys.file_id(path)?)
                .is_some_and(|(want, found)| want.same(&found)))
    }

    /// Whether a part of a set is held and the rest isn't. None is while it is being deleted.
    pub(super) fn is_half(&self, batch: u64, set: u32) -> bool {
        let going = |s: &StepView| matches!(s.status, Status::Purging | Status::Purged);
        if !self.all_told(batch, set) || self.steps_of(batch, set).any(going) {
            return false;
        }
        let held = |s: &StepView| self.moved((batch, s.seq), &s.step).is_some();
        let count = self.steps_of(batch, set).filter(|s| held(s)).count();
        0 < count && count < self.steps_of(batch, set).count()
    }

    /// The sets of which a part is held and the rest isn't, as they are now.
    pub fn half_sets(&self) -> Vec<HalfSet> {
        let halves = self.sets_told().into_iter();
        halves
            .filter(|(batch, set)| self.is_half(*batch, *set))
            .map(|(batch, set)| {
                let (mut held, mut not_held) = (Vec::new(), Vec::new());
                for s in self.steps_of(batch, set) {
                    let place = s.step.change.path().map(|(path, _)| path.to_owned());
                    match self.moved((batch, s.seq), &s.step) {
                        Some(_) => held.extend(place),
                        None => not_held.extend(place),
                    }
                }
                let open = |s: &StepView| matches!(s.status, Status::Pending | Status::Undoing);
                HalfSet {
                    batch,
                    set,
                    held,
                    not_held,
                    waiting: self.steps_of(batch, set).any(open),
                }
            })
            .collect()
    }

    /// Takes what is held of a set out of the holding area, for a set that can't come back where it was:
    /// copies of it are made in `folder`, which has to be empty or not there yet, so that no old file
    /// ever lies over or beside a new one. Only when all copies are on the disk are the held files deleted
    /// for good, and with them the set's undo. The files keep their names, and the folders they were in
    /// below the one they shared. An error: no copy is left, and all is held as before. (Cut by a crash
    /// while it copies, some copies are left, and all is held.)
    pub fn take_out(
        &mut self,
        batch: u64,
        set: u32,
        folder: &Path,
    ) -> Result<Vec<PathBuf>, UndoError> {
        let first = self.step(batch, set).ok_or(UndoError::NoSuchChange)?;
        if self.in_set(batch, set) != Some(set) {
            return Err(UndoError::NoSuchChange);
        }
        if self.foreign(&self.batches[&batch], &first.step, false) {
            return Err(UndoError::OtherAccount);
        }
        let is = |f: fn(&Status) -> bool| self.steps_of(batch, set).any(|s| f(&s.status));
        if is(|s| matches!(s, Status::Purging | Status::Purged)) {
            return Err(UndoError::Purged);
        }
        if is(|s| matches!(s, Status::Pending | Status::Undoing)) {
            return Err(UndoError::Pending);
        }
        self.free_folder(folder)?;
        let members = self.members(batch, set).map_err(UndoError::System)?;
        let shared = shared_folder(&members);
        let mut copies = Vec::new();
        for m in members.iter().filter(|m| m.at == Where::Held) {
            let name = m.place().strip_prefix(&shared).unwrap_or(m.place());
            let from = self.held_or_err((batch, m.seq), &m.step);
            let id = expect_id(m.step.id);
            let to = folder.join(name);
            let copied = from.and_then(|from| self.sys.copy_file(&from, &to, id?));
            if let Err(e) = copied {
                for copy in &copies {
                    if let Err(e) = delete_copy(&mut self.sys, copy) {
                        tracing::warn!(batch, set, error = %e.log_form(), "a copy taken out is left");
                    }
                }
                return Err(UndoError::System(e));
            }
            copies.push(to);
        }
        if copies.is_empty() {
            let why = "nothing of it is held";
            return Err(UndoError::HoldingMissing(why.to_owned()));
        }
        let time = self.now();
        let over = |s: &Status| matches!(s, Status::Undone | Status::Failed { partial: false });
        let going: Vec<u32> = self
            .steps_of(batch, set)
            .filter(|s| !over(&s.status))
            .map(|s| s.seq)
            .collect();
        let intents = going
            .iter()
            .map(|seq| Record::PurgeIntent {
                batch,
                seq: *seq,
                time,
            })
            .collect();
        if let Err(e) = self.append_intents(intents, true) {
            for copy in &copies {
                let _ = delete_copy(&mut self.sys, copy);
            }
            return Err(UndoError::Journal(e.to_string()));
        }
        // The person has all of it: what can't be deleted now, or be written, the next start goes on with.
        let mut after = Vec::new();
        for m in members.iter().filter(|m| going.contains(&m.seq)) {
            match self.delete_holding((batch, m.seq), &m.step) {
                Ok(_) => after.push(Record::Purged {
                    batch,
                    seq: m.seq,
                    time,
                }),
                Err(e) => {
                    tracing::warn!(batch, seq = m.seq, error = %e.log_form(), "taken out, still held");
                }
            }
        }
        if let Err(e) = self.append_all(after) {
            tracing::warn!(batch, set, error = %e, "taken out, not written down");
        }
        tracing::info!(batch, set, files = copies.len(), "set taken out");
        Ok(copies)
    }

    /// Whether a set can be taken out into this folder.
    fn free_folder(&self, folder: &Path) -> Result<(), UndoError> {
        let refused = |r| Err(UndoError::Refused(r));
        if path_text(folder).is_none() {
            return refused(Refusal::NotUnicode);
        }
        if !protect::absolute(folder) {
            return refused(Refusal::NotAbsolute);
        }
        if protect::has_dot_part(folder) {
            return refused(Refusal::DotPart);
        }
        if protect::names_stream(folder) {
            return refused(Refusal::Stream);
        }
        let real = self.sys.canonical_path(folder).ok();
        let forms = real.iter().map(PathBuf::as_path).chain([folder]);
        if forms
            .into_iter()
            .any(|p| self.protected.path(&protect::normal(p)))
        {
            return refused(Refusal::OwnFiles);
        }
        match self.sys.link_on_path(folder) {
            Ok(None) => {}
            Ok(Some(_)) => return refused(Refusal::Link),
            Err(e) => return Err(UndoError::System(e)),
        }
        let there = self.sys.entries(folder, false);
        match there.map_err(UndoError::System)?.first() {
            Some(found) => Err(UndoError::InTheWay(found.path.display().to_string())),
            None => Ok(()),
        }
    }

    /// Makes whole each set that a crash cut, one way or the other, and writes down which; also one whose
    /// last lines say what the disk doesn't. Nothing of it moves while its program is open. Back is tried
    /// first: every place must be free. If one isn't, the files still at their places go too, when they
    /// are as they were: an old log must not lie beside a new database. Where neither can be done,
    /// each file is written down as what it is, held or never gone; the person's undo looks at all of
    /// them, and can still bring the set back once the way is free. A set that a program has open is left for the next start. These sets, and only
    /// these, are given back: nothing else may settle their files one by one.
    pub(super) fn settle_sets(
        &mut self,
        recovery: &mut Recovery,
    ) -> Result<HashSet<(u64, u32)>, EngineError> {
        let open = |s: &StepView| matches!(s.status, Status::Pending | Status::Undoing);
        let cut: Vec<(u64, u32)> = self
            .sets_told()
            .into_iter()
            // Of a set with lines lost, each file is settled by itself, and none of them moves.
            .filter(|(batch, set)| self.all_told(*batch, *set))
            .filter(|(batch, set)| {
                self.steps_of(*batch, *set).any(open) || self.contradicted(*batch, *set)
            })
            .collect();
        let mut open = HashSet::new();
        for at in cut {
            if !self.settle_set(at, recovery)? {
                tracing::warn!(batch = at.0, set = at.1, "set can't be settled now");
                open.insert(at);
            }
        }
        Ok(open)
    }

    /// One set of [`Engine::settle_sets`]; false when it can't be told or done now.
    fn settle_set(
        &mut self,
        (batch, set): (u64, u32),
        recovery: &mut Recovery,
    ) -> Result<bool, EngineError> {
        let Ok(before) = self.members(batch, set) else {
            return Ok(false);
        };
        let held = before.iter().filter(|m| m.at == Where::Held).count();
        if 0 < held && held < before.len() {
            let exclusions = self.batches[&batch].exclusions.clone();
            let guard = self.guard(&exclusions);
            match self.make_whole(batch, set, &guard) {
                Ok(()) => {}
                // The reason names a file, so the log doesn't have it: the undo tells the person.
                Err(Some(_)) => tracing::error!(batch, set, "set stays in two halves"),
                Err(None) => return Ok(false),
            }
        }
        let Ok(now) = self.members(batch, set) else {
            return Ok(false);
        };
        // Of a set that never went, its program may delete a file. Else nobody can tell how one went.
        let never =
            now.iter().all(|m| m.at != Where::Held) && now.iter().any(|m| m.at == Where::Here);
        let undoing = self
            .steps_of(batch, set)
            .any(|s| s.status == Status::Undoing);
        let mut records = Vec::new();
        for m in &now {
            let status = self.batches[&batch].steps[&m.seq].status.clone();
            let found = match m.at {
                Where::Held if undoing => Found::NotUndone,
                Where::Held => Found::Applied,
                Where::Neither { taken: false } if !never => {
                    Found::Unknown("neither at its place nor in the holding area".to_owned())
                }
                _ if undoing => Found::Undone,
                _ => Found::NotApplied,
            };
            if m.at == Where::Held {
                records.extend(self.lock_again((batch, m.seq), &m.step));
            }
            let known = match &found {
                Found::Applied | Found::NotUndone => status == Status::Done,
                Found::Undone => status == Status::Undone,
                Found::NotApplied => {
                    matches!(status, Status::Undone | Status::Failed { partial: false })
                }
                _ => false,
            };
            if known {
                continue;
            }
            tracing::warn!(
                batch,
                seq = m.seq,
                found = found.label(),
                "file of a set settled after a crash"
            );
            recovery.found.push((batch, m.seq, found.clone()));
            records.push(Record::Recovered {
                batch,
                seq: m.seq,
                time: self.now(),
                found,
            });
        }
        self.append_all(records)?;
        Ok(true)
    }

    /// Makes one of two halves. An error says why it can't be done, or nothing when a later try may
    /// do it.
    fn make_whole(&mut self, batch: u64, set: u32, guard: &Guard) -> Result<(), Option<String>> {
        let later = |e: &SysError| matches!(e.kind, ErrorKind::InUse | ErrorKind::Other);
        let Ok(_closed) = self.sys.closed(&self.locks_of(batch, set)) else {
            return Err(None);
        };
        let why = match self.free_way(batch, set, guard) {
            Ok(way) => match self.bring_back(batch, &way, guard) {
                Ok(()) => return Ok(()),
                Err(NotBack::Apart(_)) => return Err(None),
                Err(NotBack::Held(UndoError::System(e), _)) if later(&e) => return Err(None),
                Err(NotBack::Held(e, _)) => e,
            },
            Err(UndoError::System(e)) if later(&e) => return Err(None),
            Err(e) => e,
        };
        // The way back is closed: the rest goes too, when it is as it was.
        let why = Some(why.to_string());
        let Ok(members) = self.members(batch, set) else {
            return Err(None);
        };
        let mut rest: Vec<Made3> = Vec::new();
        for m in members.into_iter().filter(|m| m.at != Where::Held) {
            if m.at != Where::Here {
                return Err(why);
            }
            // Its content is told by its size and write time; its id was compared.
            let seen = match self.sys.look(m.place()) {
                // Marked since as one to keep: as for a clean, it stays.
                Ok(Some(seen)) if !seen.read_only && !seen.cloud => seen,
                Ok(_) => return Err(why),
                Err(_) => return Err(None),
            };
            rest.push((m.seq, m.step, Some(seen)));
        }
        let Ok(into) = self.way_out(batch, &rest, guard) else {
            return Err(why);
        };
        match self.move_out(batch, &rest, into, &[], &|_| true) {
            Ok(()) => Ok(()),
            Err(e) if !e.apart.is_empty() || later(&e.error) => Err(None),
            Err(_) => Err(why),
        }
    }
}

/// The folder all files of a set were in, themselves or in folders below it.
fn shared_folder(members: &[Member]) -> PathBuf {
    let mut places = members.iter().map(Member::place);
    let first = places.next().and_then(Path::parent);
    let mut shared = first.unwrap_or(Path::new("")).to_owned();
    for place in places {
        while !place.starts_with(&shared) && shared.pop() {}
    }
    shared
}
