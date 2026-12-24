//! Making a plan's changes through the change engine, and taking them back. Whether the program may
//! do it at all is not decided here: whoever calls [`make`] asks its own switch first.

use std::fmt;

use mcl_changes::{Action, Ask, BatchKind, Engine, Outcome, System, UndoOptions};

use crate::plan::Plan;

/// The engines a plan needs, one for each side; `admin` says which: with an administrator's rights,
/// or the person's own.
pub trait Engines {
    type System: System;
    fn engine(&mut self, admin: bool) -> Result<&mut Engine<Self::System>, String>;
}

/// The batches a switch made, in order: what its undo takes back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Made {
    /// The side and the batch's number in that side's journal.
    pub batches: Vec<(bool, u64)>,
}

/// Why a switch wasn't made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// Known before anything was changed: what can't be changed, with why.
    Refused(Vec<String>),
    /// There was no restore point and the person didn't want to go on, or cancelled.
    Cancelled,
    /// A change failed. What was made before it was taken back; `left` is what couldn't be.
    Failed { why: String, left: Vec<String> },
}

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stopped::Refused(why) => {
                write!(f, "Nothing was changed: {}", why.join("; "))
            }
            Stopped::Cancelled => f.write_str("Nothing was changed."),
            Stopped::Failed { why, left } if left.is_empty() => {
                write!(
                    f,
                    "It didn't work, and everything is as it was before: {why}"
                )
            }
            Stopped::Failed { why, left } => write!(
                f,
                "It didn't work ({why}), and this couldn't be put back: {}",
                left.join("; ")
            ),
        }
    }
}

/// Makes the plan's changes. All of them or none: each side is previewed before the first change,
/// and when one fails, what was made is undone.
pub fn make<E: Engines>(plan: &Plan, engines: &mut E, ask: &mut dyn Ask) -> Result<Made, Stopped> {
    let mut previews = Vec::new();
    let mut refused = Vec::new();
    for part in &plan.parts {
        let engine = engines
            .engine(part.admin)
            .map_err(|e| Stopped::Refused(vec![e]))?;
        let preview = engine
            .preview(&plan.title, part.changes.clone())
            .made_by(BatchKind::Tweak);
        for item in preview.items() {
            if matches!(item.action, Action::Refused(_) | Action::Unreadable(_)) {
                refused.push(item.text());
            }
        }
        previews.push((part.admin, preview));
    }
    if !refused.is_empty() {
        return Err(Stopped::Refused(refused));
    }
    let mut made = Made::default();
    for (i, (admin, preview)) in previews.into_iter().enumerate() {
        let ran = match engines.engine(admin) {
            Ok(engine) => engine.run(&preview, ask).map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        let why = match ran {
            Ok(report) => {
                if let Some(batch) = report.batch {
                    made.batches.push((admin, batch));
                }
                match report.outcome {
                    Outcome::Complete | Outcome::NothingToDo if report.skipped.is_empty() => {
                        continue;
                    }
                    // Before the first change: there is nothing to take back.
                    Outcome::Cancelled if i == 0 => {
                        return Err(Stopped::Cancelled);
                    }
                    Outcome::Halted { error, .. } => error,
                    // Something else changed it between the preview and the change.
                    _ if !report.skipped.is_empty() => report.skipped[0].1.clone(),
                    _ => "it was stopped".to_owned(),
                }
            }
            Err(e) => e,
        };
        let left = take_back(&made, engines).err().unwrap_or_default();
        return Err(Stopped::Failed { why, left });
    }
    Ok(made)
}

/// Undoes a switch, last batch first: every value, service and task as it was before it. What
/// couldn't be put back is said, one line each.
pub fn take_back<E: Engines>(made: &Made, engines: &mut E) -> Result<(), Vec<String>> {
    let mut left = Vec::new();
    for (admin, batch) in made.batches.iter().rev() {
        match engines.engine(*admin) {
            Ok(engine) => {
                let report = engine.undo_batch(*batch, UndoOptions::default());
                left.extend(report.failed.iter().map(|(_, _, e)| e.to_string()));
            }
            Err(e) => left.push(e),
        }
    }
    if left.is_empty() { Ok(()) } else { Err(left) }
}
