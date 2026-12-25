//! What a page shows while a batch runs, and its Cancel.
//!
//! A page runs the engine on a thread of its own with an [`Arc`] of a [`RunProgress`]
//! ([`Engine::run_with_progress`](crate::Engine::run_with_progress)), reads [`RunProgress::stage`]
//! each frame to say what is going on, and offers Cancel while [`RunProgress::can_cancel`] says
//! so. Neither ever waits. What became of the restore point is in the batch's report
//! ([`RestorePointRecord`](crate::RestorePointRecord)); [`CancelledPoint`]'s text says it.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::system::{RestorePoint, SysError};

/// How far a batch is. Making a restore point takes seconds on a fast disk, minutes on a slow
/// one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunStage {
    /// The restore point is about to be asked for: Windows' list is read, the helper started.
    Asking,
    /// Windows is making the restore point.
    Making,
    /// Windows answered; the point is waited for in its list, where it shows once it is whole.
    Listing,
    /// The changes are being made: no Cancel any more.
    Changing,
}

/// A batch's progress and its Cancel, shared between the thread that runs it and a page.
#[derive(Debug, Default)]
pub struct RunProgress {
    /// The stage, and [`CANCELLED`] when Cancel was pressed: one value, so that a Cancel either
    /// comes before the changes start or is refused, never lost in between.
    state: AtomicU8,
    stop: AtomicBool,
    /// How many changes were dealt with, and of how many.
    done: AtomicUsize,
    of: AtomicUsize,
}

/// One change being dealt with: counted when it is over, however it ends.
pub(crate) struct One<'a>(&'a RunProgress);

impl Drop for One<'_> {
    fn drop(&mut self) {
        self.0.done.fetch_add(1, Ordering::SeqCst);
    }
}

const CANCELLED: u8 = 0x80;

/// How often a wait looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

impl RunStage {
    fn from(state: u8) -> RunStage {
        match state & !CANCELLED {
            0 => RunStage::Asking,
            1 => RunStage::Making,
            2 => RunStage::Listing,
            _ => RunStage::Changing,
        }
    }
}

impl RunProgress {
    pub fn new() -> Arc<RunProgress> {
        Arc::new(RunProgress::default())
    }

    pub fn stage(&self) -> RunStage {
        RunStage::from(self.state.load(Ordering::SeqCst))
    }

    /// Whether [`RunProgress::cancel`] would still stop the batch.
    pub fn can_cancel(&self) -> bool {
        let state = self.state.load(Ordering::SeqCst);
        state & CANCELLED == 0 && RunStage::from(state) != RunStage::Changing
    }

    /// Asks the batch to stop before it changes anything. False when it is too late: the changes
    /// have started, and go on.
    pub fn cancel(&self) -> bool {
        self.state
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |s| {
                (RunStage::from(s) != RunStage::Changing).then_some(s | CANCELLED)
            })
            .is_ok()
    }

    /// How many changes were looked at, made, undone or deleted for good so far, and of how many:
    /// each piece of work counts from 0. For a page to read at every frame.
    pub fn counted(&self) -> (usize, usize) {
        let of = self.of.load(Ordering::SeqCst);
        (self.done.load(Ordering::SeqCst).min(of), of)
    }

    pub(crate) fn count_from_0(&self, of: usize) {
        self.done.store(0, Ordering::SeqCst);
        self.of.store(of, Ordering::SeqCst);
    }

    /// So many are dealt with, whatever became of them.
    pub(crate) fn count_is(&self, done: usize) {
        self.done.store(done, Ordering::SeqCst);
    }

    /// One more, once this is dropped.
    pub(crate) fn one(&self) -> One<'_> {
        One(self)
    }

    /// Asks the batch to end where it is, whenever that is: before its changes as
    /// [`RunProgress::cancel`], among them after the one being made, or after its set.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.cancel();
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::SeqCst) & CANCELLED != 0
    }

    /// A [`System`](crate::System) says how far its restore point is.
    pub fn at(&self, stage: RunStage) {
        let _ = self
            .state
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |s| {
                Some(s & CANCELLED | stage as u8)
            });
    }

    /// The changes start, unless the batch was cancelled (false).
    pub(crate) fn start_changes(&self) -> bool {
        self.state
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |s| {
                (s & CANCELLED == 0).then_some(RunStage::Changing as u8)
            })
            .is_ok()
    }

    /// Waits `time`, or until the batch is cancelled.
    pub fn pause(&self, time: Duration) {
        let started = Instant::now();
        while !self.is_cancelled() {
            let left = time.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(LOOK));
        }
    }
}

/// What became of the restore point of a batch cancelled while it was being made. Only what is
/// known: a point is never said to be gone or whole on a guess.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "point", rename_all = "snake_case")]
pub enum CancelledPoint {
    /// Windows wasn't asked for one.
    #[default]
    NotAsked,
    /// Windows was asked and made none (System Restore off, its daily limit, an error).
    NotMade,
    /// Windows was still making it. Once it is whole, its removal is tried, with nobody waiting;
    /// where that can't be done, or Windows deleted an older one to make room for it, it stays,
    /// whole.
    BeingMade { sequence: Option<u64> },
    /// It was made before the Cancel was seen, and stays.
    Made { sequence: u64 },
    /// It couldn't be found out.
    Unknown { sequence: Option<u64> },
}

impl fmt::Display for CancelledPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CancelledPoint::NotAsked => f.write_str("no restore point was asked for"),
            CancelledPoint::NotMade => f.write_str("Windows made no restore point"),
            CancelledPoint::BeingMade { sequence } => {
                f.write_str("Windows was still making the restore point")?;
                if let Some(n) = sequence {
                    write!(f, " (number {n})")?;
                }
                f.write_str(
                    "; once it is finished, Mister Cleaner tries to remove it, unless an older one \
                     was lost to it",
                )
            }
            CancelledPoint::Made { sequence } => {
                write!(
                    f,
                    "the restore point was made (number {sequence}) and stays"
                )
            }
            CancelledPoint::Unknown { sequence } => {
                f.write_str("it isn't known whether Windows made the restore point")?;
                match sequence {
                    Some(n) => write!(f, " (number {n})"),
                    None => Ok(()),
                }
            }
        }
    }
}

/// Why [`System::create_restore_point`](crate::System::create_restore_point) made none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRestorePoint {
    Failed(SysError),
    /// The batch was cancelled meanwhile.
    Cancelled(CancelledPoint),
}

impl From<SysError> for NoRestorePoint {
    fn from(e: SysError) -> NoRestorePoint {
        NoRestorePoint::Failed(e)
    }
}

/// A restore point's answer: made, or why not.
pub type RestorePointResult = Result<RestorePoint, NoRestorePoint>;
