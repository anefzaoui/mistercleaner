//! The earlier cleans: what they keep, their undo, and deleting that for good.

use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use mcl_changes::{
    BatchView, Change, ErrorKind, RegKey, RunProgress, State, Status, StepView, System, UndoError,
};

use mcl_cleaners::pattern::{Glob, PathPattern, expand};
use mcl_cleaners::{Env, Item, Rule};
use mcl_sysinfo::os::OsSystem;

use super::super::clean::{
    Cleaned, Day, Deleted, End, Failed, Fate, File, Held, Kept, Moment, NotDeleted, OpenProgram,
    Past, PastState, PutBack,
};
use super::super::plan::engine_key;
use super::look::{self, file};
use super::run::hold;
use super::{Ends, Mind, Places, Way, Work};
use crate::own_changes::Act;
use crate::own_changes::door::Own;
use crate::win32::running::Process;

/// What a change of an earlier clean is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    /// It never was: it failed, and nothing was changed.
    Nothing,
    Kept,
    /// Its kept copy is gone.
    Lost,
    Back,
    Deleted,
    /// Its deletion was begun and failed.
    Stuck,
    Unsure,
}

/// `names`: what is really kept; none when that can't be told, and then nothing is called lost.
fn is(step: &StepView, names: Option<&HashSet<OsString>>) -> Is {
    match &step.status {
        Status::Failed { partial: false } => Is::Nothing,
        Status::Done | Status::Failed { partial: true } => match (&step.step.holding, names) {
            (Some(at), Some(names)) => {
                let name = at.rsplit('/').next().unwrap_or(at);
                match names.contains(&OsString::from(name)) {
                    true => Is::Kept,
                    false => Is::Lost,
                }
            }
            _ => Is::Kept,
        },
        Status::Undone => Is::Back,
        Status::Purged => Is::Deleted,
        Status::Purging => Is::Stuck,
        Status::Pending | Status::Undoing | Status::Unknown(_) => Is::Unsure,
    }
}

fn bytes(step: &StepView) -> u64 {
    match &step.step.old {
        State::Path(Some(p)) => p.size,
        _ => 0,
    }
}

/// Counts what of a clean stays kept as a program of it runs.
fn stay_under(
    steps: &BTreeMap<u32, StepView>,
    names: Option<&HashSet<OsString>>,
    back: &mut PutBack,
) {
    for step in steps.values() {
        let why = match is(step, names) {
            Is::Nothing | Is::Back | Is::Deleted => continue,
            Is::Lost | Is::Stuck => Kept::Missing,
            Is::Unsure => Kept::Unknown,
            Is::Kept => Kept::Open,
        };
        one_more(left_of(back, &step.step.change), why);
    }
}

/// Where a change that wasn't undone is counted.
fn left_of<'a>(back: &'a mut PutBack, change: &Change) -> &'a mut Vec<(Kept, u64)> {
    match change {
        Change::Clean { .. } => &mut back.left,
        Change::RemoveEmptyFolder { .. } => &mut back.left_folders,
        _ => &mut back.left_registry,
    }
}

/// How much of a clean is what.
#[derive(Default)]
struct Sum {
    all: Held,
    kept: Held,
    lost: Held,
    back: Held,
    deleted: Held,
    stuck: Held,
    unsure: Held,
}

impl Sum {
    fn of(batch: &BatchView, names: Option<&HashSet<OsString>>) -> Sum {
        let mut sum = Sum::default();
        for step in batch.steps.values() {
            let part = match is(step, names) {
                Is::Nothing => continue,
                Is::Kept => &mut sum.kept,
                Is::Lost => &mut sum.lost,
                Is::Back => &mut sum.back,
                Is::Deleted => &mut sum.deleted,
                Is::Stuck => &mut sum.stuck,
                Is::Unsure => &mut sum.unsure,
            };
            hold(part, &step.step.change, bytes(step));
            hold(&mut sum.all, &step.step.change, bytes(step));
        }
        sum
    }

    fn state(&self) -> PastState {
        let (kept, stuck) = (self.kept, self.stuck);
        if stuck.any() || self.deleted.any() {
            return match kept.any() || stuck.any() {
                true => PastState::PartlyDeleted { kept, stuck },
                false => PastState::Deleted,
            };
        }
        match (self.back.any(), kept.any()) {
            (true, true) => PastState::PartlyUndone(kept),
            (true, false) => PastState::Undone,
            (false, _) => PastState::Kept,
        }
    }
}

/// A moment, given in milliseconds since 1970.
fn moment(ms: u64) -> Moment {
    let local = |s: u64| crate::win32::OsWin.local(i64::try_from(s).ok()?);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.ok().and_then(|now| local(now.as_secs()));
    let Some(at) = local(ms / 1000) else {
        return Moment::default();
    };
    let this_year = now.as_ref().is_some_and(|now| now.year == at.year);
    let day = Day {
        month: at.month,
        day: at.day,
    };
    Moment {
        year: at.year,
        day,
        hour: at.hour,
        minute: at.minute,
        today: this_year && now.is_some_and(|now| (now.month, now.day) == (at.month, at.day)),
        this_year,
    }
}

/// Why a change of `clean` wasn't put back. One that another change of the same clean is in the way of (its
/// folder, that couldn't go back) has that one's reason: no later clean took it.
fn own_reason<'a>(
    clean: u64,
    why: &'a UndoError,
    failed: &'a [(u64, u32, UndoError)],
) -> &'a UndoError {
    match why {
        UndoError::Conflict { batch, seq } if *batch == clean => {
            let of = failed.iter().find(|(b, n, _)| (b, n) == (batch, seq));
            // What is in the way comes later in the clean, so this ends.
            of.map_or(&UndoError::Pending, |(_, _, why)| {
                own_reason(clean, why, failed)
            })
        }
        why => why,
    }
}

/// Why something wasn't put back. None: there was nothing to put back.
fn stays(why: &UndoError) -> Option<Kept> {
    Some(match why {
        UndoError::AlreadyUndone | UndoError::NothingToUndo => return None,
        UndoError::Drifted(_) => Kept::Newer,
        UndoError::Conflict { .. } => Kept::Later,
        UndoError::HoldingMissing(_) | UndoError::Purged | UndoError::NoSuchChange => Kept::Missing,
        UndoError::Refused(_) => Kept::Unsafe,
        UndoError::OtherAccount => Kept::OtherAccount,
        UndoError::Pending | UndoError::NotKnownYet => Kept::Unknown,
        UndoError::System(e) if e.kind == ErrorKind::AlreadyExists => Kept::Newer,
        UndoError::System(_)
        | UndoError::NotBack(_)
        | UndoError::NotOnDisk(_)
        | UndoError::NotUndoable(_)
        // The caller tells this one by itself.
        | UndoError::Journal(_) => Kept::Denied,
    })
}

fn one_more(left: &mut Vec<(Kept, u64)>, why: Kept) {
    match left.iter_mut().find(|(w, _)| *w == why) {
        Some((_, n)) => *n += 1,
        None => left.push((why, 1)),
    }
}

/// What a running program's items take: folders with names in them, and registry keys.
struct Takes {
    program: OpenProgram,
    files: Vec<(PathPattern, Vec<Glob>, bool)>,
    keys: Vec<RegKey>,
}

impl Takes {
    /// Of an item with a program that runs. Filters that only narrow it down are left out: too many
    /// are put back later, never one too early.
    fn of(item: &Item, env: &Env, running: &[Process]) -> Option<Takes> {
        let background = look::Program::of(&item.application, [item])?.runs(running)?;
        let mut takes = Takes {
            program: OpenProgram::new(&item.application, background),
            files: Vec::new(),
            keys: Vec::new(),
        };
        for rule in &item.rules {
            match rule {
                Rule::Files(rule) => {
                    let names = rule.names.iter().map(|n| Glob::parse(n, rule.dialect));
                    let names: Vec<Glob> = names.collect();
                    // One that doesn't resolve now took nothing here.
                    for folder in expand(&rule.folder, env, rule.dialect).unwrap_or_default() {
                        takes.files.push((folder, names.clone(), rule.recurse));
                    }
                }
                Rule::Registry { key, .. } => takes.keys.push(engine_key(key)),
                Rule::InFile { .. } => {}
            }
        }
        Some(takes)
    }

    fn takes(&self, change: &Change) -> bool {
        let key = match change {
            Change::DeleteKey { key } | Change::DeleteValue { key, .. } => key,
            other => return other.path().is_some_and(|(path, _)| self.path(path)),
        };
        let below = |top: &RegKey| {
            let (key, top) = (key.path.to_lowercase(), top.path.to_lowercase());
            key.strip_prefix(&top)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
        };
        self.keys
            .iter()
            .any(|top| top.root == key.root && below(top))
    }

    fn path(&self, path: &Path) -> bool {
        let path = path.to_string_lossy();
        let mut names = path.split('\\');
        let drive = names.next().unwrap_or_default();
        let names: Vec<&str> = names.collect();
        self.files.iter().any(|(folder, files, below)| {
            let depth = folder.names.len();
            let there = folder.drive.eq_ignore_ascii_case(drive)
                && names.len() >= depth
                && folder.names.iter().zip(&names).all(|(g, n)| g.matches(n));
            // The folder itself, one that was emptied below it, or a file with one of the names.
            there
                && (names.len() == depth
                    || (*below || names.len() == depth + 1)
                        && (files.is_empty()
                            || names
                                .last()
                                .is_some_and(|n| files.iter().any(|g| g.matches(n)))))
        })
    }
}

/// The steps of these cleans before something is done with them: each clean's changes by number.
type Before = Vec<(u64, BTreeMap<u32, StepView>)>;

fn before<S: System>(engine: &Own<S>, cleans: &[u64]) -> Before {
    let of = |clean: &u64| Some((*clean, engine.batch(*clean)?.steps.clone()));
    cleans.iter().filter_map(of).collect()
}

impl<W: Way> Mind<W> {
    /// Only to read. None: there is no journal, and none is made for it.
    fn opened(&self) -> Result<Option<Own<W::S>>, Ends> {
        if !self.way.any() {
            return Ok(None);
        }
        let (_, places) = self.places()?;
        Ok(Some(self.open(Act::Clean, &places)?))
    }

    pub(super) fn past(&mut self) -> Result<Vec<Past>, Ends> {
        let Some(engine) = self.opened()? else {
            return Ok(Vec::new());
        };
        let mut all: Vec<Past> = engine
            .batches()
            .filter_map(|batch| {
                let sum = Sum::of(batch, engine.kept_names(batch.id).as_ref());
                sum.all.any().then(|| Past {
                    clean: batch.id,
                    at: moment(batch.time),
                    files: sum.all.files,
                    bytes: sum.all.bytes,
                    registry: sum.all.registry,
                    folders: sum.all.folders,
                    state: sum.state(),
                    gone: sum.lost,
                    unsure: sum.unsure,
                })
            })
            .collect();
        all.sort_by_key(|p| std::cmp::Reverse(p.clean));
        Ok(all)
    }

    pub(super) fn files_of(&self, clean: u64) -> Result<Vec<File>, Ends> {
        let engine = self.opened()?.ok_or(Failed::Inside)?;
        let batch = engine.batch(clean).ok_or(Failed::Inside)?;
        let names = engine.kept_names(clean);
        let told = batch.steps.values().filter_map(|step| {
            let fate = match is(step, names.as_ref()) {
                Is::Nothing => return None,
                Is::Kept => Fate::Kept,
                Is::Lost => Fate::Lost,
                Is::Back => Fate::Back,
                Is::Deleted => Fate::Deleted,
                Is::Stuck => Fate::Stuck,
                Is::Unsure => Fate::Unknown,
            };
            Some(file(&step.step.change, &step.step.old, fate))
        });
        Ok(told.collect())
    }

    /// The newest first, whatever order they are given in: a later clean can have taken the same file.
    pub(super) fn undo(&mut self, mut cleans: Vec<u64>, work: &Work) -> Result<PutBack, Ends> {
        cleans.sort_unstable_by(|a, b| b.cmp(a));
        cleans.dedup();
        let (account, places) = self.places()?;
        let defs = (self.defs)();
        let mut engine = self.open(Act::Clean, &places)?;
        let was = before(&engine, &cleans);
        let todo = |steps: &BTreeMap<u32, StepView>| {
            let done = |s: &&StepView| {
                matches!(s.status, Status::Undone | Status::Failed { partial: false })
            };
            steps.values().filter(|s| !done(s)).count() as u64
        };
        let all = was.iter().map(|(_, steps)| todo(steps)).sum();
        let mut so_far = 0;
        let mut back = PutBack::default();
        for (clean, steps) in &was {
            let progress = work.part(so_far, all);
            so_far += todo(steps);
            // Asked anew before each: under a running program nothing of a clean is put back, as it
            // would find a part of its files changed.
            let running = match self.running() {
                Ok(running) => running,
                // An earlier one of them is back already.
                Err(why) if *clean != was[0].0 => return Err(Ends::Unfinished(why)),
                Err(why) => return Err(why.into()),
            };
            let open = defs.iter().filter_map(|item| {
                let takes = Takes::of(item, &account.env, &running)?;
                let has = |s: &StepView| takes.takes(&s.step.change);
                steps.values().any(has).then_some(takes.program)
            });
            let open: Vec<OpenProgram> = open.collect();
            if !open.is_empty() && !progress.is_stopping() {
                tracing::info!(clean, "cleaning: not undone: a program of it runs");
                stay_under(steps, engine.kept_names(*clean).as_ref(), &mut back);
                for program in open {
                    if !back.open.iter().any(|p| p.name == program.name) {
                        back.open.push(program);
                    }
                }
                continue;
            }
            let names = engine.kept_names(*clean);
            let report = engine.undo_counted(*clean, &progress);
            let mut held = Held::default();
            for (_, n) in &report.undone {
                let step = &steps[n];
                hold(&mut held, &step.step.change, 0);
            }
            back.files += held.files;
            back.registry += held.registry;
            back.folders += held.folders;
            for (_, n) in &report.not_begun {
                let step = &steps[n];
                hold(&mut back.rest, &step.step.change, bytes(step));
            }
            for (_, n, why) in &report.failed {
                let why = own_reason(*clean, why, &report.failed);
                if let UndoError::Journal(_) = why {
                    // Whether that one is back isn't written down: the next opening finds it out.
                    tracing::warn!("cleaning: an undo couldn't be written down");
                    return Err(Ends::Unfinished(Failed::Unwritten));
                }
                let Some(step) = steps.get(n) else {
                    continue;
                };
                let Some(why) = stays(why) else {
                    continue;
                };
                let why = match step.status {
                    Status::Unknown(_) => Kept::Unknown,
                    // The engine only says that it isn't as it was left.
                    _ if is(step, names.as_ref()) == Is::Lost => Kept::Missing,
                    _ => why,
                };
                one_more(left_of(&mut back, &step.step.change), why);
            }
        }
        engine.tidy();
        Ok(back)
    }

    pub(super) fn delete(&mut self, cleans: &[u64], work: &Work) -> Result<Deleted, Ends> {
        if !self.way.deletes() {
            tracing::warn!("cleaning: deleting for good is closed");
            return Err(Failed::Inside.into());
        }
        let (_, places) = self.places()?;
        let mut engine = self.open(Act::DeleteCleans, &places)?;
        let was = before(&engine, cleans);
        let all = was.iter().map(|(_, steps)| steps.len() as u64).sum();
        let mut so_far = 0;
        let mut deleted = Deleted::default();
        for (clean, steps) in &was {
            let progress = work.part(so_far, all);
            so_far += steps.len() as u64;
            let one = self.delete_one(&mut engine, *clean, steps, &progress);
            let one = one.map_err(|ends| match ends {
                // An earlier one of them is deleted already.
                Ends::Failed(why) if so_far > steps.len() as u64 => Ends::Unfinished(why),
                ends => ends,
            })?;
            deleted.files += one.files.files;
            deleted.bytes += one.files.bytes;
            deleted.registry += one.files.registry;
            deleted.rest = deleted.rest.and(one.rest);
            deleted.still_told |= one.still_told;
            for (why, n) in [
                (NotDeleted::Unknown, one.stuck),
                (NotDeleted::Unsettled, one.unsure),
            ] {
                let n = n.files + n.registry;
                match deleted.left.iter_mut().find(|(w, _)| *w == why) {
                    _ if n == 0 => {}
                    Some((_, all)) => *all += n,
                    None => deleted.left.push((why, n)),
                }
            }
        }
        engine.tidy();
        Ok(deleted)
    }

    /// Deletes what one clean keeps. What became of each change is read from the journal after it, not
    /// from the engine's report: that also counts what it only wrote off.
    fn delete_one(
        &self,
        engine: &mut Own<W::S>,
        clean: u64,
        steps: &BTreeMap<u32, StepView>,
        progress: &Arc<RunProgress>,
    ) -> Result<One, Ends> {
        // Without these nobody could say what really was there to delete.
        let names = engine.kept_names(clean).ok_or(Failed::InUse)?;
        let report = engine.delete_for_good(clean, progress).map_err(|cut| {
            // From its first line on, what was begun can't be undone any more.
            Ends::Unfinished(self.told(cut.why))
        })?;
        let mut one = One {
            still_told: report.still_told,
            ..One::default()
        };
        let now = engine.batch(clean);
        for (n, step) in steps {
            let was = is(step, Some(&names));
            // Taken out of the journal: that was the last of it.
            let after = now.and_then(|b| b.steps.get(n));
            let after = after.map_or(Is::Deleted, |s| is(s, None));
            let part = match (was, after) {
                (Is::Nothing | Is::Back | Is::Deleted | Is::Lost, _) => continue,
                (Is::Unsure, _) | (_, Is::Unsure) => &mut one.unsure,
                (_, Is::Deleted) => &mut one.files,
                (_, Is::Stuck) => &mut one.stuck,
                _ => &mut one.rest,
            };
            hold(part, &step.step.change, bytes(step));
        }
        // What the drive really got back.
        one.files.bytes = report.bytes;
        Ok(one)
    }

    /// The second half of a clean with "Delete them now": all of it is kept, and goes for good.
    pub(super) fn delete_now(
        &mut self,
        clean: u64,
        look: &look::Kept,
        cleaned: &mut Cleaned,
        progress: &Arc<RunProgress>,
    ) -> Result<(), Ends> {
        let all = cleaned.all.held();
        let places: &Places = &look.places;
        let opened = self.way.open(Act::DeleteCleans, places);
        let mut engine = match opened {
            Ok(engine) => engine,
            // Nothing of it is deleted: it is kept, as any other clean.
            Err(why) => {
                cleaned.kept = all;
                cleaned.end = End::Broke {
                    why: self.told(why),
                    rest: Held::default(),
                };
                return Ok(());
            }
        };
        let was = before(&engine, &[clean]);
        let Some((_, steps)) = was.first() else {
            return Err(Ends::Unfinished(Failed::Inside));
        };
        let one = self.delete_one(&mut engine, clean, steps, progress);
        let one = one.map_err(|ends| match ends {
            Ends::Failed(why) => Ends::Unfinished(why),
            ends => ends,
        })?;
        engine.tidy();
        (cleaned.kept, cleaned.stuck) = (one.rest, one.stuck);
        if progress.is_stopping() && one.rest.any() {
            cleaned.end = End::Stopped(Held::default());
        }
        let left = one.rest.any() || one.stuck.any() || cleaned.unknown.any() || cleaned.half > 0;
        cleaned.clean = left.then_some(clean);
        self.last_deleted(&one);
        Ok(())
    }

    /// The files of the last clean's items are deleted now, or its list is read from the journal.
    fn last_deleted(&mut self, one: &One) {
        let whole = !one.rest.any() && !one.stuck.any() && !one.unsure.any();
        for file in self
            .last
            .iter_mut()
            .flatten()
            .filter(|f| f.fate == Fate::Kept)
        {
            // Which of them stayed isn't told apart here: Past cleans has each.
            file.fate = if whole { Fate::Deleted } else { Fate::Unknown };
        }
    }
}

/// What a deletion of one clean did.
#[derive(Default)]
struct One {
    /// Deleted.
    files: Held,
    rest: Held,
    stuck: Held,
    unsure: Held,
    still_told: bool,
}
