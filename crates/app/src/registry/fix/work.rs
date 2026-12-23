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

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, BatchKind, BatchView, Change, Engine, ErrorKind, Exclusions, Outcome, Preview, Refusal,
    State, Status, SysError, System, UndoError, UndoOptions,
};
use mcl_registry::{Again, Entry, Finding, Pc, again};

use super::{Became, Ended, Fixed, Order, PutBack, StaysOut, Why};

/// The most entries of a group.
pub const GROUP: usize = 32;
/// A group whose judging took longer goes with what it has: the first judged would be old.
const LONG: Duration = Duration::from_secs(1);
const TITLE: &str = "Registry";

/// What a fix works with besides the engine.
pub struct With<'a> {
    pub pc: &'a dyn Pc,
    pub exclusions: Exclusions,
    pub now: &'a dyn Fn() -> Instant,
    /// Hears after each group how many entries are dealt with; `false` stops the fix.
    pub on: &'a mut dyn FnMut(usize) -> bool,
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
        if !(with.on)(entries.len() - waiting.len()) {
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
    loop {
        if group.is_empty() {
            return None;
        }
        let changes = group.iter().map(|i| entries[*i].change()).collect();
        let preview = engine
            .preview_excluding(TITLE, changes, with.exclusions.clone())
            .made_by(BatchKind::Registry)
            .of_run(fixed.run);
        let began = (with.now)();
        let mut good = Vec::new();
        let mut late = Vec::new();
        for (n, (i, item)) in group.iter().zip(preview.items()).enumerate() {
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
    let report = engine.run(preview, &mut |_: &SysError| false);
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
            // A value goes whole or not at all: something else took it out.
            Some(Status::Failed { partial: true }) if !is_key => Became::Gone,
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

/// The batches of the Registry section's fix `run`, the newest first.
fn batches_of<S: System>(engine: &Engine<S>, run: u64) -> Vec<u64> {
    let own = |b: &&BatchView| b.kind == BatchKind::Registry && b.run == Some(run);
    let mut ids: Vec<u64> = engine.batches().filter(own).map(|b| b.id).collect();
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids
}

/// Puts back what the fix `run` took out, the last first; with `only`, that entry alone. What is
/// in an entry's place again is left as it is.
pub fn undo<S: System>(engine: &mut Engine<S>, run: u64, only: Option<&Entry>) -> PutBack {
    let mut put_back = PutBack::default();
    for batch in batches_of(engine, run) {
        let report = match only {
            None => engine.undo_batch(batch, UndoOptions::default()),
            Some(entry) => {
                let Some(seq) = engine.batch(batch).and_then(|b| {
                    let mut steps = b.steps.values();
                    steps.find(|s| is_of(&s.step.change, entry)).map(|s| s.seq)
                }) else {
                    continue;
                };
                let mut report = mcl_changes::UndoReport::default();
                match engine.undo_change(batch, seq, UndoOptions::default()) {
                    Ok(()) => report.undone.push((batch, seq)),
                    Err(e) => report.failed.push((batch, seq, e)),
                }
                report
            }
        };
        put_back.back += report.undone.len();
        for (batch, seq, e) in report.failed {
            let step = engine.batch(batch).and_then(|b| b.steps.get(&seq));
            let name = step.map_or(String::new(), |s| name(&s.step.change));
            let why = match e {
                UndoError::AlreadyUndone | UndoError::NothingToUndo => continue,
                UndoError::Drifted(_) | UndoError::Conflict { .. } => StaysOut::InPlace,
                // Something made a key there at the last moment.
                UndoError::System(e) if e.kind == ErrorKind::AlreadyExists => StaysOut::InPlace,
                UndoError::HoldingMissing(_) | UndoError::Purged => StaysOut::NoCopy,
                UndoError::OtherAccount => StaysOut::OtherAccount,
                _ => StaysOut::Refused,
            };
            put_back.out.push((name, why));
        }
    }
    tracing::info!(
        run,
        back = put_back.back,
        out = put_back.out.len(),
        "Registry: undo ended"
    );
    put_back
}

fn is_of(change: &Change, entry: &Entry) -> bool {
    match (change, entry) {
        (
            Change::DeleteValue { key, name },
            Entry::Value {
                key: k, name: n, ..
            },
        ) => key == k && name == n,
        (Change::DeleteKey { key }, Entry::Key { key: k, .. }) => key == k,
        _ => false,
    }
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
