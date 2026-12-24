//! A plan carried out by the change engine.
//!
//! Between the search and the act anything may have changed, so nothing the search said is taken for
//! granted. For each group, one file that stays is held: nobody can write, rename or delete it
//! until the act is over. Each file that goes is held too and compared with it once more, byte for
//! byte, and let go only after the engine's preview has seen it: the engine then takes that very
//! file as it was seen, or leaves it. So at every moment one whole copy of each group is there.
//!
//! The files go to the engine's holding area, in one batch, and its undo moves them back.

use std::collections::HashMap;

use mcl_changes::{Action, Ask, BatchKind, BatchReport, Change, Engine, EngineError, Left};
use mcl_changes::{Preview, RunProgress, System};

use crate::choice::Plan;
use crate::disk::{Content, Disk, Fail};
use crate::search::{Same, Twin, same_bytes};

/// Why a file stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// None of its group's files that were to stay is there any more as it was: this may be the
    /// last copy.
    NoneStays,
    /// It isn't what was compared any more.
    Changed,
    /// Its drive can't tell one file from another, so it could be the one that stays.
    NoIdentity,
    InUse,
    Unread,
    /// The holding area has no room for more files.
    NoRoom,
    /// The change engine left it, and why.
    Engine(Left),
}

impl From<Fail> for Why {
    fn from(f: Fail) -> Why {
        match f {
            Fail::Gone | Fail::Other => Why::Changed,
            Fail::InUse => Why::InUse,
            Fail::Unread => Why::Unread,
        }
    }
}

/// How the act went.
#[derive(Debug, Default)]
pub struct Removed {
    pub gone: Vec<Twin>,
    pub stayed: Vec<(Twin, Why)>,
    /// The engine's own report, with the batch its undo is asked for by. None: no batch was made.
    pub report: Option<BatchReport>,
    /// Stopped by the person before the batch: nothing was changed.
    pub cancelled: bool,
}

/// A file that goes, held until the engine's preview has seen it.
struct Going<'d> {
    twin: Twin,
    held: Box<dyn Content + 'd>,
}

/// The person stopped it.
struct Cancelled;

/// Carries `plan` out. `tell` hears the bytes compared and stops it with `false`, as long as nothing
/// was changed; `progress` is the engine's own, for the batch.
///
/// The caller asks its ability's constant before it calls this, and has asked the person.
pub fn remove<S: System>(
    engine: &mut Engine<S>,
    plan: &Plan,
    disk: &dyn Disk,
    ask: &mut dyn Ask,
    progress: &RunProgress,
    tell: &mut dyn FnMut(u64) -> bool,
) -> Result<Removed, EngineError> {
    let mut out = Removed::default();
    let Ok((keepers, going)) = check(plan, disk, tell, &mut out.stayed) else {
        out.stayed.clear();
        out.cancelled = true;
        return Ok(out);
    };
    if going.is_empty() {
        return Ok(out);
    }
    let preview = preview(engine, &going);
    // The engine opens the files for itself now. It holds each to what its preview saw, which
    // nobody could change up to here.
    let twins: Vec<Twin> = going
        .into_iter()
        .map(|g| {
            drop(g.held);
            g.twin
        })
        .collect();
    let report = engine.run_with_progress(&preview, ask, progress);
    // Only now may the files that stay be changed again.
    drop(keepers);
    let report = report?;
    let items: HashMap<_, _> = preview
        .items()
        .iter()
        .filter_map(|i| Some((i.change.path()?.0, i)))
        .collect();
    for twin in twins {
        let Some(item) = items.get(twin.path.as_path()) else {
            out.stayed.push((twin, Why::NoRoom));
            continue;
        };
        if report.done.contains(&item.seq) {
            out.gone.push(twin);
            continue;
        }
        let left = report.left.iter().find(|l| l.0 == item.seq).map(|l| l.1);
        let why = left.or_else(|| item.left()).unwrap_or(match item.action {
            Action::Missing => Left::Gone,
            _ => Left::Refused,
        });
        out.stayed.push((twin, Why::Engine(why)));
    }
    out.report = Some(report);
    Ok(out)
}

/// The engine's preview: each file by its exact path, inside the folder that was searched.
fn preview<S: System>(engine: &Engine<S>, going: &[Going]) -> Preview {
    let changes = going
        .iter()
        .map(|g| Change::Clean {
            path: g.twin.path.clone(),
            root: g.twin.root.as_ref().clone(),
        })
        .collect();
    // Not a clean: the undo of those ends by itself after some days.
    engine
        .preview("Duplicate files", changes)
        .made_by(BatchKind::Other)
}

type Held<'d> = Vec<Box<dyn Content + 'd>>;

/// Looks at every file of the plan again: the ones that stay, held, and the ones that may go.
fn check<'d>(
    plan: &Plan,
    disk: &'d dyn Disk,
    tell: &mut dyn FnMut(u64) -> bool,
    stayed: &mut Vec<(Twin, Why)>,
) -> Result<(Held<'d>, Vec<Going<'d>>), Cancelled> {
    let mut keepers: Held = Vec::new();
    let mut going = Vec::new();
    let mut say = |n: u64| if tell(n) { Ok(()) } else { Err(Cancelled) };
    for part in &plan.parts {
        say(0)?;
        // The first that is still there as it was.
        let keeper = part
            .stay
            .iter()
            .find_map(|t| hold(disk, t).ok().map(|held| (t, held)));
        let Some((stays, mut keeper)) = keeper else {
            let all = part.go.iter().cloned();
            stayed.extend(all.map(|t| (t, Why::NoneStays)));
            continue;
        };
        for twin in &part.go {
            let why = match (twin.facts.identity, stays.facts.identity) {
                (Some(a), Some(b)) if a != b => match hold(disk, twin) {
                    Ok(mut held) => match same_bytes(keeper.as_mut(), held.as_mut(), &mut say)? {
                        Same::Yes => {
                            going.push(Going {
                                twin: twin.clone(),
                                held,
                            });
                            continue;
                        }
                        Same::No => Why::Changed,
                        Same::First => Why::NoneStays,
                        Same::Second => Why::Unread,
                    },
                    Err(why) => why.into(),
                },
                _ => Why::NoIdentity,
            };
            stayed.push((twin.clone(), why));
        }
        keepers.push(keeper);
    }
    Ok((keepers, going))
}

/// Holds a file, when it is the one that was compared, as it was.
fn hold<'d>(disk: &'d dyn Disk, twin: &Twin) -> Result<Box<dyn Content + 'd>, Fail> {
    let held = disk.hold(&twin.path)?;
    if held.facts()? == twin.facts {
        Ok(held)
    } else {
        Err(Fail::Gone)
    }
}
