//! Cleaning what a look told, and nothing else.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use mcl_changes::{Ask, BatchReport, Change, Halt, Left, Outcome, SysError};

use super::super::clean::{
    Cleaned, Counts, End, Failed, Fate, File, Held, How, ItemCleaned, OpenProgram, Why,
};
use super::super::hold::NotHeld;
use super::look::{self, Kept, at, count, file};
use super::{Ends, Mind, Way, Work};
use crate::own_changes::Act;
use crate::win32::running::Process;

/// How old the list of programs may be when a program's file is about to move. What a program that was
/// started since then has open stays by itself: the engine opens each file alone. Tests ask before each.
const FRESH: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 250 });

/// What is asked right before a set moves, and a program's files are sets of one.
struct Last<'a, W> {
    way: &'a W,
    look: &'a Kept,
    /// Which programs ran, and when that was; none when it couldn't be told.
    seen: (Instant, Option<Vec<Process>>),
    /// What of `seen` is told of each row's program already.
    rows: HashMap<usize, Option<OpenProgram>>,
    stayed: Stayed,
}

/// What stayed for something that the engine has no word for, by the changes' numbers.
#[derive(Default)]
struct Stayed {
    /// The program that had been started, and the row that belongs to it.
    under: HashMap<u32, (usize, OpenProgram)>,
    /// It couldn't be told whether its program runs, or whether it is what it was.
    untold: HashSet<u32>,
}

impl<W: Way> Last<'_, W> {
    /// Whether the programs of all rows that name one of `set` are closed: whichever row it counts for,
    /// each of them would find it gone.
    fn closed(&mut self, set: &[u32]) -> Result<(), (Left, String)> {
        let look = self.look;
        let mut rows: Vec<usize> = Vec::new();
        for row in set.iter().flat_map(|n| look.rows_of(at(*n))) {
            if look.rows[row].program.is_some() && !rows.contains(&row) {
                rows.push(row);
            }
        }
        if rows.is_empty() {
            return Ok(());
        }
        if self.seen.0.elapsed() > FRESH {
            self.seen = (Instant::now(), self.way.running().ok());
            self.rows.clear();
        }
        let Some(running) = &self.seen.1 else {
            self.stayed.untold.extend(set);
            return Err((Left::Refused, "whether its program runs isn't known".into()));
        };
        for row in rows {
            let program = look.rows[row].program.as_ref();
            let runs = self.rows.entry(row);
            let runs = runs.or_insert_with(|| program.and_then(|p| p.runs(running)));
            if let Some(program) = runs {
                let of = set.iter().map(|n| (*n, (row, program.clone())));
                self.stayed.under.extend(of);
                return Err((Left::InUse, "its program runs now".into()));
            }
        }
        Ok(())
    }
}

impl<W: Way> Ask for Last<'_, W> {
    /// The person's side makes no restore point, so this is never asked.
    fn continue_without_restore_point(&mut self, _: &SysError) -> bool {
        false
    }

    fn before_set(&mut self, set: &[u32]) -> Result<Box<dyn Any>, (Left, String)> {
        self.closed(set)?;
        let look = self.look;
        let Some(files) = look.set_of[at(set[0])].map(|n| &look.sets[n]) else {
            return Ok(Box::new(()));
        };
        // Whole or not at all: one that stays by now keeps the others.
        if set.len() != (files.last - files.first + 1) as usize {
            return Err((Left::ItsSet, "a file it belongs to stays".into()));
        }
        match files.hold() {
            Ok(held) => Ok(Box::new(held)),
            Err(NotHeld::InUse) => Err((Left::InUse, "a program has it open".into())),
            Err(NotHeld::Changed) => Err((Left::Changed, "it isn't as it was planned".into())),
            Err(NotHeld::Unknown) => {
                self.stayed.untold.extend(set);
                Err((Left::Refused, "it couldn't be looked at".into()))
            }
        }
    }
}

/// What became of one change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Became {
    Done,
    Left(Why),
    /// A registry entry that had changed since.
    Skipped,
    /// A key of which a part is gone.
    Half,
    Unknown,
    /// Not looked at any more.
    Rest,
}

/// What became of each change that was to be made, by its number.
fn became(report: &BatchReport, look: &Kept) -> HashMap<u32, Became> {
    let mut all: HashMap<u32, Became> = HashMap::new();
    all.extend(
        report
            .left
            .iter()
            .map(|(n, left)| (*n, Became::Left(look::why(*left)))),
    );
    all.extend(report.done.iter().map(|n| (*n, Became::Done)));
    all.extend(report.unknown.iter().map(|(n, _)| (*n, Became::Unknown)));
    // The last one that something is said of by itself. After a stop or a failure the rest of its chunk
    // is skipped too, without a word for why.
    let last = match report.outcome {
        Outcome::Complete | Outcome::Unsettled => u32::MAX,
        Outcome::Halted { at, .. } => at,
        _ => all.keys().copied().max().unwrap_or(0),
    };
    let halted = match report.outcome {
        Outcome::Halted { at, .. } => Some(at),
        _ => None,
    };
    let skipped: HashSet<u32> = report.skipped.iter().map(|(n, _)| *n).collect();
    for item in look.preview.to_apply() {
        let n = item.seq;
        let file = item.change.path().is_some();
        all.entry(n).or_insert_with(|| {
            if report.partial == Some(n) {
                match file {
                    true => Became::Unknown,
                    false => Became::Half,
                }
            } else if !skipped.contains(&n) || n > last || Some(n) == halted {
                Became::Rest
            } else if file {
                Became::Left(Why::Refused)
            } else {
                Became::Skipped
            }
        });
    }
    all
}

/// One change, among what is told together.
pub(super) fn hold(held: &mut Held, change: &Change, bytes: u64) {
    match change {
        Change::Clean { .. } => {
            held.files += 1;
            held.bytes += bytes;
        }
        Change::RemoveEmptyFolder { .. } => held.folders += 1,
        _ => held.registry += 1,
    }
}

/// What the look told of the file at `path`, that it stays, was wrong.
fn take_back((counts, files): &mut (Counts, Vec<File>), path: &str) {
    let Some(n) = files.iter().position(|f| f.path == path) else {
        return;
    };
    if let Fate::Stayed(why) = files.remove(n).fate
        && let Some(left) = counts.left.iter_mut().find(|(w, _)| *w == why)
    {
        left.1 -= 1;
        counts.left.retain(|(_, n)| *n > 0);
    }
}

/// The result, and each item's files.
fn told(
    look: &Kept,
    report: &BatchReport,
    broke: Option<Failed>,
    stayed: &Stayed,
) -> (Cleaned, Vec<Vec<File>>) {
    let became = became(report, look);
    let mut cleaned = Cleaned {
        rest: look.rest,
        databases: look.databases,
        ..Cleaned::default()
    };
    let mut rest = Held::default();
    let mut rows: Vec<(Counts, Vec<File>)> = look
        .rows
        .iter()
        .map(|row| {
            let counts = Counts {
                left: row.left.clone(),
                left_registry: row.left_registry.clone(),
                ..Counts::default()
            };
            (counts, row.stay.clone())
        })
        .collect();
    // What of a row stayed for its own program, that was started since the look.
    let mut own: HashMap<usize, Vec<OpenProgram>> = HashMap::new();
    let mut shared = vec![0; look.rows.len()];
    for item in look.preview.to_apply() {
        let n = look.row_of[at(item.seq)];
        let row = &mut rows[n];
        let mut here = file(&item.change, &item.old, Fate::Kept);
        if look.stays(item.seq) {
            if let Became::Left(_) | Became::Skipped | Became::Rest = became[&item.seq] {
                // As the look told, and it is counted there.
                continue;
            }
            take_back(row, &here.path);
        }
        match became[&item.seq] {
            Became::Done => {
                count(&mut row.0, &item.change, &item.old);
                if let Change::Clean { .. } = &item.change {
                    for other in &look.also[at(item.seq)] {
                        shared[*other] += 1;
                    }
                }
            }
            Became::Left(why) => {
                let why = match stayed.untold.contains(&item.seq) {
                    true => Why::Untold,
                    false => why,
                };
                here.fate = Fate::Stayed(why);
                let folder = matches!(item.change, Change::RemoveEmptyFolder { .. });
                let left = match here.registry {
                    true => &mut row.0.left_registry,
                    false => &mut row.0.left,
                };
                match stayed.under.get(&item.seq) {
                    // Only that something is still in it is said of folders.
                    _ if folder && why != Why::NotEmpty => {}
                    Some((of, program)) => {
                        let program = OpenProgram {
                            files: u64::from(!here.registry),
                            bytes: here.bytes,
                            registry: u64::from(here.registry),
                            ..program.clone()
                        };
                        if *of == n {
                            program.add_to(own.entry(n).or_default());
                        } else {
                            Why::add(left, why, 1);
                            program.add_to(&mut cleaned.started);
                        }
                    }
                    None => Why::add(left, why, 1),
                }
            }
            Became::Skipped => {
                Why::add(&mut row.0.left_registry, Why::Changed, 1);
                here.fate = Fate::Stayed(Why::Changed);
            }
            Became::Half => {
                cleaned.half += 1;
                here.fate = Fate::Half;
            }
            Became::Unknown => {
                hold(&mut cleaned.unknown, &item.change, here.bytes);
                here.fate = Fate::Unknown;
            }
            Became::Rest => {
                hold(&mut rest, &item.change, here.bytes);
                here.fate = Fate::NotBegun;
            }
        }
        row.1.push(here);
    }
    let mut files = Vec::new();
    for (n, (mut counts, all)) in rows.into_iter().enumerate() {
        let row = &look.rows[n];
        let mut open = row.open.clone();
        let mine = own.remove(&n).unwrap_or_default();
        match &mine[..] {
            // "Its program ran" is said only of an item of which nothing went.
            [program] if !counts.any() => open = Some(program.clone()),
            some => {
                for program in some {
                    for (left, n) in [
                        (&mut counts.left, program.files),
                        (&mut counts.left_registry, program.registry),
                    ] {
                        if n > 0 {
                            Why::add(left, Why::InUse, n);
                        }
                    }
                    program.add_to(&mut cleaned.started);
                }
            }
        }
        let left = !counts.left.is_empty() || !counts.left_registry.is_empty();
        let nothing = !counts.any() && !left && open.is_none();
        if nothing && row.missing.is_empty() && all.is_empty() && shared[n] == 0 {
            continue;
        }
        cleaned.items.push(ItemCleaned {
            label: row.label.clone(),
            counts,
            open,
            missing: row.missing.clone(),
            shared: shared[n],
        });
        files.push(all);
    }
    cleaned.all = Counts::of(&cleaned.items);
    let begun = cleaned.all.any() || cleaned.half > 0 || cleaned.unknown.any();
    cleaned.clean = report.batch.filter(|_| begun);
    cleaned.end = match (broke, &report.outcome) {
        (Some(why), _) => End::Broke { why, rest },
        // One that was through already is whole.
        (None, Outcome::Stopped | Outcome::Cancelled) if rest.any() => End::Stopped(rest),
        _ => End::Whole,
    };
    (cleaned, files)
}

impl<W: Way> Mind<W> {
    pub(super) fn clean(&mut self, number: u64, how: How, work: &Work) -> Result<Cleaned, Ends> {
        let started = Instant::now();
        // Once only: whatever comes of it, what it saw isn't true any more.
        let Some(look) = self.look.take().filter(|l| l.number == number) else {
            tracing::warn!("cleaning: the look {number} isn't there any more: nothing is cleaned");
            return Err(Failed::Inside.into());
        };
        self.last.clear();
        if how == How::DeleteNow && !self.way.deletes() {
            tracing::warn!("cleaning: deleting for good is closed: nothing is cleaned");
            return Err(Failed::Inside.into());
        }
        let all = look.preview.to_apply().count() as u64;
        // With a deletion after it, that is the second half.
        let parts = if how == How::DeleteNow { 2 } else { 1 };
        work.items(ends(&look));
        let progress = work.part(0, all * parts);
        // A new list: the last one was read before the person answered.
        let running = self.running()?;
        let mut last = Last {
            way: &self.way,
            look: &look,
            seen: (Instant::now(), Some(running)),
            rows: HashMap::new(),
            stayed: Stayed::default(),
        };
        let mut engine = self.open(Act::Clean, &look.places)?;
        let ran = engine.run_asking(&look.preview, &mut last, &progress);
        let (report, broke) = match ran {
            Ok(report) => {
                let broke = match report.halt {
                    None => None,
                    Some(Halt::Full) => Some(Failed::NoRoom(self.way.drive())),
                    Some(Halt::Broke) => Some(Failed::Inside),
                };
                engine.tidy();
                (report, broke)
            }
            Err(cut) => match cut.done {
                // It did something: that is told, never that nothing was changed.
                Some(report) => (*report, Some(self.told(cut.why))),
                None => return Err(self.told(cut.why).into()),
            },
        };
        drop(engine);
        let (mut cleaned, files) = told(&look, &report, broke, &last.stayed);
        self.last = files;
        if how == How::DeleteNow
            && cleaned.end == End::Whole
            && !work.stopped()
            && let Some(clean) = cleaned.clean
        {
            cleaned.how = How::DeleteNow;
            work.items(Vec::new());
            let progress = work.part(all, all * parts);
            self.delete_now(clean, &look, &mut cleaned, &progress)?;
        }
        cleaned.seconds = started.elapsed().as_secs_f32();
        Ok(cleaned)
    }
}

/// The items in the order they are cleaned, each with how many changes are done at its end.
fn ends(look: &Kept) -> Vec<(u64, String)> {
    let mut all: Vec<(u64, String)> = Vec::new();
    let mut of = None;
    for (n, item) in (1..).zip(look.preview.to_apply()) {
        let row = look.row_of[at(item.seq)];
        match all.last_mut().filter(|_| of == Some(row)) {
            Some(last) => last.0 = n,
            None => all.push((n, look.rows[row].label.clone())),
        }
        of = Some(row);
    }
    all
}
