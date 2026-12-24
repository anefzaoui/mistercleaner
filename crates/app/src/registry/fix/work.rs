//! A fix over the change engine. Built for tests only: nothing a person starts opens the engine
//! for the Registry section yet.
//!
//! Entries go in groups. Of each group a preview is made, then the rules judge each entry again,
//! and only a preview whose every entry leads nowhere, judged after it was made, is run: the
//! engine makes all that a preview allows, and a file that is back leaves the entry's bytes as
//! they were. The engine compares the bytes itself. What remains is the moment between the
//! judging and the removal; the undo is for that.
//!
//! The engine stops a batch at the first change that fails. The rest then goes on in a new batch
//! with the same run number.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, BatchKind, BatchView, Change, Engine, ErrorKind, Exclusions, NamedValue, Outcome,
    Preview, Refusal, RegTree, RunProgress, State, Status, Step, StepView, SysError, System,
    UndoError, UndoOptions,
};
use mcl_registry::{Again, Entry, Finding, Pc, again, real_key};

use super::{Became, Ended, Fixed, Order, PutBack, StaysOut, Why};
use crate::cleaning::clean::{Fate, File, Moment, Past};

/// The most entries of a group.
pub const GROUP: usize = 32;
/// A group whose judging took longer goes with what it has: the first judged would be old.
const LONG: Duration = Duration::from_secs(1);
/// What the journal calls a fix.
const TITLE: &str = "Registry";
/// The same with a backup file, its name after it: an undo can say where else an entry is.
const WITH_FILE: &str = "Registry, backup file ";

/// What a fix works with besides the engine.
pub struct With<'a> {
    pub pc: &'a dyn Pc,
    pub exclusions: Exclusions,
    /// The name of the backup file that has the entries, when one was made.
    pub file: Option<&'a str>,
    pub now: &'a dyn Fn() -> Instant,
    /// Its stop ends the fix after the entry it is at.
    pub progress: &'a RunProgress,
    /// Hears before each group how many entries are dealt with.
    pub on: &'a mut dyn FnMut(usize),
}

/// Takes the entries of `order` out, each with its undo.
pub fn fix<S: System>(engine: &mut Engine<S>, order: &Order, with: With) -> Fixed {
    let entries = order.entries();
    let run = 1 + engine.batches().filter_map(|b| b.run).max().unwrap_or(0);
    let mut fixed = Fixed {
        run,
        became: vec![Became::NotReached; entries.len()],
        ended: None,
    };
    let mut waiting: VecDeque<usize> = (0..entries.len()).collect();
    while !waiting.is_empty() && fixed.ended.is_none() {
        (with.on)(entries.len() - waiting.len());
        if with.progress.is_stopping() {
            fixed.ended = Some(Ended::Stopped);
            break;
        }
        let group: Vec<usize> = waiting.drain(..waiting.len().min(GROUP)).collect();
        let Some((group, preview)) =
            judged(engine, entries, group, &with, &mut waiting, &mut fixed)
        else {
            continue;
        };
        make(
            engine,
            entries,
            &group,
            &preview,
            &with,
            &mut waiting,
            &mut fixed,
        );
    }
    // Stopped while the last group was judged.
    if with.progress.is_stopping() && fixed.count(Became::NotReached) > 0 {
        fixed.ended.get_or_insert(Ended::Stopped);
    }
    let count = |b| fixed.count(b);
    tracing::info!(
        run,
        entries = entries.len(),
        fixed = count(Became::Fixed),
        partly = count(Became::Partly),
        gone = count(Became::Gone),
        not_reached = count(Became::NotReached),
        ended = ?fixed.ended,
        "Registry: fix ended"
    );
    fixed
}

/// The part of `group` that may go, with a preview of exactly these, each judged after it was
/// made. None: nothing of it may. What there was no time for goes back to `waiting`.
fn judged<S: System>(
    engine: &Engine<S>,
    entries: &[Finding],
    mut group: Vec<usize>,
    with: &With,
    waiting: &mut VecDeque<usize>,
    fixed: &mut Fixed,
) -> Option<(Vec<usize>, Preview)> {
    let title = match with.file {
        Some(file) => format!("{WITH_FILE}{file}"),
        None => TITLE.to_owned(),
    };
    loop {
        if group.is_empty() {
            return None;
        }
        let changes = group.iter().map(|i| entries[*i].change()).collect();
        let preview = engine
            .preview_excluding(&title, changes, with.exclusions.clone())
            .made_by(BatchKind::Registry)
            .of_run(fixed.run);
        let began = (with.now)();
        let mut good = Vec::new();
        let mut late = Vec::new();
        for (n, (i, item)) in group.iter().zip(preview.items()).enumerate() {
            // Judging can take long too. What was judged isn't dealt with.
            if with.progress.is_stopping() {
                return None;
            }
            // At least one a round, so that every group comes to an end.
            if n > 0 && (with.now)().duration_since(began) > LONG {
                late = group[n..].to_vec();
                break;
            }
            let said = match &item.action {
                Action::Apply => now(with.pc, &entries[*i]),
                Action::Missing | Action::AlreadyDone => Some(Became::Gone),
                Action::Unreadable(_) => Some(Became::Left(Why::Unread)),
                Action::Refused(why) => Some(Became::Left(match why {
                    Refusal::Excluded => Why::Excluded,
                    Refusal::OwnFiles => Why::Own,
                    Refusal::Overlaps(_) => Why::Overlaps,
                    _ => Why::Refused,
                })),
            };
            // What the engine will hold it to is what was listed.
            let same = match (&entries[*i].entry, &item.old) {
                (Entry::Value { value, .. }, State::Value(Some(old))) => value == old,
                _ => true,
            };
            match said {
                None if same => good.push(*i),
                None => fixed.became[*i] = Became::Left(Why::Changed),
                Some(b) => fixed.became[*i] = b,
            }
        }
        if good.len() == group.len() {
            return Some((group, preview));
        }
        for i in late.into_iter().rev() {
            waiting.push_front(i);
        }
        group = good;
    }
}

/// None: the entry is the one listed, and still leads nowhere.
fn now(pc: &dyn Pc, finding: &Finding) -> Option<Became> {
    match again(pc, finding) {
        Again::Same => None,
        Again::Changed => Some(Became::Left(Why::Changed)),
        Again::Gone => Some(Became::Gone),
        Again::Unread => Some(Became::Left(Why::Unread)),
    }
}

/// Runs a judged preview and notes what became of its entries.
fn make<S: System>(
    engine: &mut Engine<S>,
    entries: &[Finding],
    group: &[usize],
    preview: &Preview,
    with: &With,
    waiting: &mut VecDeque<usize>,
    fixed: &mut Fixed,
) {
    let last = engine.batches().map(|b| b.id).max().unwrap_or(0);
    // On the person's side no restore point is made, so nothing is asked.
    let report = engine.run_with_progress(preview, &mut |_: &SysError| false, with.progress);
    let batch = engine.batches().filter(|b| b.id > last).last();
    let step = |n: usize| batch.and_then(|b| b.steps.get(&(n as u32 + 1)));
    // The first entry that wasn't dealt with.
    let mut end = group.len();
    let why = |i: usize| now(with.pc, &entries[i]).unwrap_or(Became::Left(Why::Refused));
    match &report {
        Ok(r) => match &r.outcome {
            Outcome::Complete | Outcome::NothingToDo => {}
            Outcome::Halted { at, .. } => {
                end = *at as usize;
                let i = group[end - 1];
                // Nothing noted of it, and it is as it was: what its undo needs couldn't be saved.
                if step(end - 1).is_none() && why(i) == Became::Left(Why::Refused) {
                    end -= 1;
                    fixed.ended = Some(Ended::NoCopy);
                }
            }
            Outcome::Stopped | Outcome::Cancelled => {
                end = 0;
                fixed.ended = Some(Ended::Stopped);
            }
        },
        Err(_) => {
            end = 0;
            fixed.ended = Some(Ended::Engine);
        }
    }
    for (n, i) in group.iter().enumerate() {
        let status = step(n).map(|s| &s.status);
        let is_key = matches!(entries[*i].entry, Entry::Key { .. });
        fixed.became[*i] = match status {
            Some(Status::Done) => Became::Fixed,
            // A value goes whole or not at all: something else changed it or took it out, or it
            // couldn't be read after the try.
            Some(Status::Failed { partial: true }) if !is_key => why(*i),
            Some(Status::Failed { partial: true } | Status::Unknown(_) | Status::Pending) => {
                Became::Partly
            }
            _ if n < end => why(*i),
            _ => Became::NotReached,
        };
    }
    if fixed.ended.is_none() {
        for i in group[end..].iter().rev() {
            if fixed.became[*i] == Became::NotReached {
                waiting.push_front(*i);
            }
        }
    }
}

/// The entries of the Registry section's fix `run` that went or may have, the first first: each
/// with its batch.
fn steps_of<S: System>(engine: &Engine<S>, run: u64) -> Vec<(u64, &StepView)> {
    let own = |b: &&BatchView| b.kind == BatchKind::Registry && b.run == Some(run);
    let mut all: Vec<(u64, &StepView)> = engine
        .batches()
        .filter(own)
        .flat_map(|b| b.steps.values().map(|s| (b.id, s)))
        .filter(|(_, s)| s.status != Status::Failed { partial: false })
        .collect();
    all.sort_by_key(|(batch, s)| (*batch, s.seq));
    all
}

/// What can still be done with an entry that went.
fn fate(status: &Status) -> Fate {
    match status {
        Status::Undone => Fate::Back,
        Status::Purging | Status::Purged => Fate::Deleted,
        _ => Fate::Kept,
    }
}

/// The earlier fixes, the newest first; `moment` gives a time of the journal on this PC's clock.
pub fn past<S: System>(engine: &Engine<S>, moment: &dyn Fn(u64) -> Moment) -> Vec<Past> {
    let own = engine.batches().filter(|b| b.kind == BatchKind::Registry);
    let mut runs: BTreeMap<u64, u64> = BTreeMap::new();
    for (run, time) in own.filter_map(|b| Some((b.run?, b.time))) {
        let first = runs.entry(run).or_insert(time);
        *first = time.min(*first);
    }
    let of = |(run, time): (u64, u64)| {
        let fates: Vec<Fate> = steps_of(engine, run)
            .iter()
            .map(|(_, s)| fate(&s.status))
            .collect();
        // Of a fix that took nothing out there is nothing to tell.
        (!fates.is_empty()).then(|| super::past(run, moment(time), &fates))
    };
    runs.into_iter().rev().filter_map(of).collect()
}

/// The entries of an earlier fix, in the order they went.
pub fn entries<S: System>(engine: &Engine<S>, run: u64) -> Vec<File> {
    let file = |(_, s): &(u64, &StepView)| {
        let (path, value) = match &s.step.change {
            Change::DeleteValue { key, name } => (key.to_string(), Some(name.clone())),
            Change::DeleteKey { key } => (key.to_string(), None),
            _ => return None,
        };
        Some(File {
            path,
            value,
            registry: true,
            bytes: 0,
            fate: fate(&s.status),
        })
    };
    steps_of(engine, run).iter().filter_map(file).collect()
}

/// Why an entry of which a part is there doesn't get the rest. None: all that is there is in the
/// engine's own copy too, so the undo goes on over it and nothing of anyone else's is lost.
///
/// A key is cut in the middle by an undo that failed, or by the end of the program in a fix or an
/// undo. The engine can't tell such a part from what another program made there.
fn part<S: System>(engine: &Engine<S>, pc: &dyn Pc, step: &Step) -> Option<StaysOut> {
    match (&step.change, &step.old) {
        (Change::DeleteKey { key }, _) => {
            let Ok(there) = real_key(pc, key).and_then(|key| pc.tree(&key)) else {
                return Some(StaysOut::Unread);
            };
            // Only to compare: the engine takes the copy from where it put it, and checks it.
            let copy = step.holding.as_ref().map(|h| engine.holding_dir().join(h));
            let copy = copy.and_then(|p| std::fs::read(p).ok());
            let copy = copy.and_then(|b| serde_json::from_slice::<RegTree>(&b).ok());
            let Some(copy) = copy else {
                return Some(StaysOut::NoCopy);
            };
            let own = there.is_none_or(|there| within(&there, &copy));
            (!own).then_some(StaysOut::Mixed)
        }
        (Change::DeleteValue { key, name }, State::Value(Some(old))) => {
            let Ok(there) = real_key(pc, key).and_then(|key| pc.values(&key)) else {
                return Some(StaysOut::Unread);
            };
            let mut there = there.items.iter();
            let there = there.find(|v| v.name.to_lowercase() == name.to_lowercase());
            let own = there.is_none_or(|v| v.value == *old);
            (!own).then_some(StaysOut::InPlace)
        }
        _ => Some(StaysOut::Refused),
    }
}

/// Whether `copy` has every value of `part`, with the same data, and every key.
fn within(part: &RegTree, copy: &RegTree) -> bool {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    let value = |v: &NamedValue| {
        let mut all = copy.values.iter();
        all.any(|c| same(&c.name, &v.name) && c.value == v.value)
    };
    let key = |k: &RegTree| {
        let mut all = copy.subkeys.iter();
        all.any(|c| same(&c.name, &k.name) && within(k, c))
    };
    part.values.iter().all(value) && part.subkeys.iter().all(key)
}

/// Puts back what the fix `run` took out, the last first; with `only`, those of its [`entries`]
/// alone. What is in an entry's place again is left as it is; a part of the entry itself gets the
/// rest. `pc` reads what is there.
pub fn undo<S: System>(
    engine: &mut Engine<S>,
    pc: &dyn Pc,
    run: u64,
    only: Option<&[usize]>,
) -> PutBack {
    let steps = steps_of(engine, run);
    let names: BTreeMap<(u64, u32), String> = steps
        .iter()
        .map(|(batch, s)| ((*batch, s.seq), name(&s.step.change)))
        .collect();
    // Those of which a part may be there: an undo or a removal of theirs was cut off.
    let cut: BTreeSet<(u64, u32)> = steps
        .iter()
        .filter(|(_, s)| {
            let part = Status::Failed { partial: true };
            s.status == part || matches!(s.status, Status::Unknown(_))
        })
        .map(|(batch, s)| (*batch, s.seq))
        .collect();
    let mut wanted: Vec<(u64, u32)> = match only {
        Some(only) => only.iter().filter_map(|n| steps.get(*n)).collect(),
        None => steps.iter().collect::<Vec<_>>(),
    }
    .into_iter()
    .map(|(batch, s)| (*batch, s.seq))
    .collect();
    wanted.sort_unstable_by(|a, b| b.cmp(a));
    let mut back = 0;
    let mut failed = Vec::new();
    if only.is_some() || !cut.is_empty() {
        for at in wanted {
            match undo_one(engine, pc, at, cut.contains(&at)) {
                Ok(()) => back += 1,
                Err(why) => failed.push((at, why)),
            }
        }
    } else {
        // A batch at a time: the engine puts what belongs together on the disk at once.
        let batches: BTreeSet<u64> = names.keys().map(|(batch, _)| *batch).collect();
        for batch in batches.into_iter().rev() {
            let part = engine.undo_batch(batch, UndoOptions::default());
            back += part.undone.len();
            for (batch, seq, e) in part.failed {
                failed.push(((batch, seq), stays_out(engine, (batch, seq), e)));
            }
        }
    }
    let named = |(at, why): ((u64, u32), Option<StaysOut>)| {
        Some((names.get(&at).cloned().unwrap_or_default(), why?))
    };
    let out: Vec<_> = failed.into_iter().filter_map(named).collect();
    let put_back = PutBack { back, out };
    tracing::info!(
        run,
        back = put_back.back,
        out = put_back.out.len(),
        "Registry: undo ended"
    );
    put_back
}

/// Undoes one entry; `cut`: a part of it may be there. The error is as [`stays_out`] says it.
fn undo_one<S: System>(
    engine: &mut Engine<S>,
    pc: &dyn Pc,
    at: (u64, u32),
    cut: bool,
) -> Result<(), Option<StaysOut>> {
    if cut {
        // Before the engine is asked, too: nothing newer is written over, whatever it does with a
        // change that failed half way.
        let view = engine.batch(at.0).and_then(|b| b.steps.get(&at.1));
        let stays = view.map_or(Some(StaysOut::Refused), |v| part(engine, pc, &v.step));
        if stays.is_some() {
            return Err(stays);
        }
    }
    let mut done = engine.undo_change(at.0, at.1, UndoOptions::default());
    if cut && matches!(done, Err(UndoError::Drifted(_))) {
        // Over what was just seen to be the entry's own; all else is checked as always.
        done = engine.undo_change(at.0, at.1, UndoOptions { force: true });
    }
    done.map_err(|e| stays_out(engine, at, e))
}

/// Why an entry whose undo failed stays out. None: there was nothing to put back.
fn stays_out<S: System>(engine: &Engine<S>, at: (u64, u32), e: UndoError) -> Option<StaysOut> {
    let (batch, seq) = at;
    let status = engine.batch(batch).and_then(|b| b.steps.get(&seq));
    let cut = status.is_some_and(|s| matches!(s.status, Status::Unknown(_)));
    Some(match e {
        UndoError::AlreadyUndone | UndoError::NothingToUndo => return None,
        UndoError::Conflict { .. } => StaysOut::Later,
        UndoError::Drifted(_) => StaysOut::InPlace,
        // Something made a key there at the last moment.
        UndoError::System(e) if e.kind == ErrorKind::AlreadyExists => StaysOut::InPlace,
        UndoError::HoldingMissing(_) | UndoError::Purged => StaysOut::NoCopy,
        UndoError::OtherAccount => StaysOut::OtherAccount,
        // It stopped in the middle.
        UndoError::System(_) if cut => StaysOut::Partly,
        UndoError::Journal(_) => StaysOut::Notes,
        // A link or another account's folder on its way by now, for example.
        UndoError::Refused(_) => StaysOut::Unsafe,
        _ => StaysOut::Refused,
    })
}

/// The backup file of a fix, by its name; none when none was made.
pub fn backup_of<S: System>(engine: &Engine<S>, run: u64) -> Option<String> {
    let mut own = engine.batches().filter(|b| b.run == Some(run));
    let title = own.find(|b| b.kind == BatchKind::Registry)?.title.as_str();
    title.strip_prefix(WITH_FILE).map(str::to_owned)
}

/// An entry as the result names it: its key, and its value's name.
fn name(change: &Change) -> String {
    match change {
        Change::DeleteValue { key, name } if name.is_empty() => format!("{key}, (Default)"),
        Change::DeleteValue { key, name } => format!("{key}, {name}"),
        Change::DeleteKey { key } => key.to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests;
