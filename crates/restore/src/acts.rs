//! What can be done with a restore point, each with its question and what is said afterwards. The app
//! starts none of them yet (`abilities.rs`).
//!
//! Removing a point has no way back: Windows keeps nothing of it, and no journal could bring it
//! back. So it isn't a change of the change engine's, which knows only what it can undo or put in the
//! preview as final; it has a question of its own, and its own checks right before and after.

use mcl_changes::{CancelledPoint, NoRestorePoint, RestorePointResult, RunProgress};

use crate::read::{Point, Points, Why};

/// The name a point made here gets.
pub const NAME: &str = "Mister Cleaner: made by hand";

/// The words before an act, for the app's shared box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub title: String,
    pub words: Vec<String>,
    /// The button that does it.
    pub button: &'static str,
}

/// Why a point isn't removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// It is the newest one.
    Newest,
    /// The list couldn't be read whole, so it can't say which one is the newest.
    NotWhole,
    /// It isn't in the list any more.
    Gone,
    /// Its number belongs to another point now.
    Changed,
    /// The list couldn't be read.
    Unread(Why),
}

impl Keep {
    pub fn says(self) -> String {
        match self {
            Keep::Newest => "The newest restore point always stays: it is your way back if \
                             something goes wrong next."
                .into(),
            Keep::NotWhole => "Windows didn't list every restore point whole, so it isn't sure \
                               which one is the newest. None is removed."
                .into(),
            Keep::Gone => "This restore point isn't there any more.".into(),
            Keep::Changed => {
                "The list has changed since it was read. Look at it again first.".into()
            }
            Keep::Unread(why) => format!("The restore points couldn't be read: {}.", why.says()),
        }
    }
}

/// Whether `point`, as the person saw it, may be removed, by the list `points`.
pub fn may_remove(points: &Points, point: &Point) -> Result<(), Keep> {
    if points.unread > 0 {
        return Err(Keep::NotWhole);
    }
    match points.by_number(point.number) {
        None => Err(Keep::Gone),
        Some(now) if now != point => Err(Keep::Changed),
        Some(_) if points.newest() == Some(point) => Err(Keep::Newest),
        Some(_) => Ok(()),
    }
}

/// The question before `point` is removed; `made`: its time as the page shows it.
pub fn ask_remove(point: &Point, made: &str) -> Question {
    let name = match point.description.as_str() {
        "" => format!("number {}", point.number),
        name => format!("\u{201c}{name}\u{201d}, number {}", point.number),
    };
    Question {
        title: "Remove this restore point for good?".into(),
        words: vec![
            format!("{name}, made {made}."),
            "This can't be undone. Windows can't be taken back to that day any more, and nothing \
             brings the point back."
                .into(),
            "The newer restore points and your own files stay as they are.".into(),
        ],
        button: "Remove for good",
    }
}

/// What a removal asks of Windows.
pub trait Remover {
    fn points(&mut self) -> Result<Points, Why>;
    /// Removes the point `number`: Windows' status, 0 for done.
    fn remove(&mut self, number: u32) -> u32;
}

/// How a removal ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// It is gone; `others`: how many other points went meanwhile.
    Done { others: usize },
    /// Windows wasn't asked.
    Kept(Keep),
    /// Windows refused, with its status, and the point is still there.
    Refused(u32),
    /// Windows said it was done, and the point is still in its list.
    StillThere,
    /// The list couldn't be read afterwards.
    NotKnown(Why),
}

/// Removes `point`, as the person saw it. The list is read once more right before: a point that has
/// become the newest, or another one under its number, stays. Between that look and the removal
/// another program could still remove a newer point; no program can prevent that. What is said
/// comes from the list read afterwards, never from Windows' answer alone.
pub fn remove(windows: &mut dyn Remover, point: &Point) -> Removed {
    let before = match windows.points() {
        Ok(points) => points,
        Err(why) => return Removed::Kept(Keep::Unread(why)),
    };
    if let Err(keep) = may_remove(&before, point) {
        return Removed::Kept(keep);
    }
    let status = windows.remove(point.number);
    let after = match windows.points() {
        Ok(points) if points.unread == 0 => points,
        Ok(_) => return Removed::NotKnown(Why::Failed(0)),
        Err(why) => return Removed::NotKnown(why),
    };
    match (after.by_number(point.number), status) {
        (None, _) => Removed::Done {
            others: gone(&before, &after).saturating_sub(1),
        },
        (Some(_), 0) => Removed::StillThere,
        (Some(_), status) => Removed::Refused(status),
    }
}

impl Removed {
    pub fn says(self) -> String {
        match self {
            Removed::Done { others: 0 } => "The restore point is removed.".into(),
            Removed::Done { others } => {
                format!(
                    "The restore point is removed. Meanwhile {} too.",
                    went(others)
                )
            }
            Removed::Kept(keep) => format!("Nothing was removed. {}", keep.says()),
            Removed::Refused(status) => {
                format!("Windows didn't remove the restore point (error {status}).")
            }
            Removed::StillThere => {
                "Windows said that it removed the restore point, but still lists it.".into()
            }
            Removed::NotKnown(_) => {
                "It isn't known whether the restore point is removed: the list \
                                     couldn't be read afterwards."
                    .into()
            }
        }
    }
}

/// How many points of `before` aren't in `after`.
fn gone(before: &Points, after: &Points) -> usize {
    let missing = |p: &&Point| after.by_number(p.number).is_none();
    before.all.iter().filter(missing).count()
}

fn went(n: usize) -> String {
    match n {
        1 => "1 older restore point went".into(),
        n => format!("{n} older restore points went"),
    }
}

/// The question before a point is made.
pub fn ask_make() -> Question {
    Question {
        title: "Make a restore point now?".into(),
        words: vec![
            format!(
                "Windows saves its system files and settings as they are now, as \u{201c}{NAME}\u{201d}."
            ),
            "It takes seconds on a fast disk and minutes on a slow one. You can cancel meanwhile."
                .into(),
            "When the room set aside for restore points is full, Windows removes the oldest one \
             to make place for the new one. That one can't be brought back."
                .into(),
            "Windows may make no point when there is one of the last 24 hours already.".into(),
        ],
        button: "Make it",
    }
}

/// What making a point asks of Windows.
pub trait Maker {
    fn points(&mut self) -> Result<Points, Why>;
    /// The change engine's own way (`System::create_restore_point`): a helper asks Windows, and a
    /// point is said to be made only once Windows lists it.
    fn make(&mut self, name: &str, progress: &RunProgress) -> RestorePointResult;
}

/// How making one ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub result: RestorePointResult,
    /// How many older points are gone since; none when that couldn't be told.
    pub older_gone: Option<usize>,
}

/// Makes a restore point, and counts the older ones that Windows removed for it.
pub fn make(windows: &mut dyn Maker, progress: &RunProgress) -> Made {
    let before = windows.points();
    let result = windows.make(NAME, progress);
    let after = windows.points();
    let older_gone = match (before, after) {
        (Ok(b), Ok(a)) if b.unread == 0 && a.unread == 0 => Some(gone(&b, &a)),
        _ => None,
    };
    Made { result, older_gone }
}

impl Made {
    pub fn says(&self) -> String {
        let mut text = match &self.result {
            Ok(_) => "The restore point is made.".to_string(),
            Err(NoRestorePoint::Failed(e)) => format!("No restore point was made: {e}."),
            Err(NoRestorePoint::Cancelled(CancelledPoint::NotAsked | CancelledPoint::NotMade)) => {
                "Cancelled. No restore point was made.".into()
            }
            Err(NoRestorePoint::Cancelled(point)) => format!("Cancelled: {point}."),
        };
        match self.older_gone {
            Some(0) => {}
            Some(n) => text += &format!(" {} to make room.", went(n)),
            None => text += " Whether an older one went to make room isn't known.",
        }
        text
    }
}
