//! The writer thread: the newest content handed over replaces an older one not yet written, and
//! is written once changes settle ([`Timing`]). Adapted from Mister Download Manager's `Saver`
//! (`crates/app/src/store.rs`, GPL-3.0-or-later): there a flush on the window's thread froze the
//! window for seconds while the disk held its writes.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

use crate::Timing;
use crate::file::{self, Disk};
use crate::mark::{Found, Mark};

/// What the store starts with.
pub(crate) struct Begin {
    /// What the file holds ([`crate::mark::of`]).
    pub(crate) saved: u64,
    pub(crate) mark: Found,
    /// The mark tells of a change that was lost.
    pub(crate) lost: bool,
}

/// Content to write, and what its mark says.
type Content = (Vec<u8>, u64);

pub(crate) struct Saver {
    shared: Arc<Shared>,
    /// The thread couldn't be started: writes happen on the caller's thread.
    inline: Option<Mutex<Disk>>,
    path: PathBuf,
}

pub(crate) struct Shared {
    state: Mutex<State>,
    cv: Condvar,
}

impl Shared {
    fn flush(&self, deadline: Option<Instant>) -> bool {
        let mut s = lock(&self.state);
        s.hurry = true;
        self.cv.notify_all();
        while s.busy() {
            // A change handed over since the writer took the last one is waited for too. (Only when it
            // isn't asked for yet: two that wait would wake each other for ever.)
            if s.waiting.is_some() && !s.hurry {
                s.hurry = true;
                self.cv.notify_all();
            }
            s = match deadline {
                None => self.cv.wait(s).unwrap_or_else(|e| e.into_inner()),
                Some(d) => {
                    let left = d.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        // What waits is still written as soon as the disk lets it.
                        s.hurry = s.waiting.is_some();
                        // The mark may not be taken away yet: it says what the file holds, so no
                        // start takes it for a loss.
                        return !s.unwritten();
                    }
                    self.cv
                        .wait_timeout(s, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
            };
        }
        s.hurry = false;
        true
    }

    /// [`Shared::flush`], with what the last write couldn't save handed over again. True when
    /// nothing is left to write.
    pub(crate) fn last_call(&self, deadline: Instant) -> bool {
        let mut s = lock(&self.state);
        if s.waiting.is_none()
            && let Some(bytes) = s.failed.take()
        {
            s.waiting = Some(bytes);
            s.first_change = Some(Instant::now());
            s.last_change = s.first_change;
        }
        drop(s);
        self.flush(Some(deadline)) && lock(&self.state).failed.is_none()
    }
}

#[derive(Default)]
struct State {
    /// What to write next.
    waiting: Option<Content>,
    /// When the oldest change not yet written was handed over, and the newest.
    first_change: Option<Instant>,
    last_change: Option<Instant>,
    writing: bool,
    /// Write what is waiting now ([`Saver::flush`]), also when nobody waits for it any more.
    hurry: bool,
    /// The store is going: write what is waiting, then end.
    stop: bool,
    /// The last write's outcome, not yet taken.
    outcome: Option<Result<(), String>>,
    /// What the last write couldn't save.
    failed: Option<Content>,
    /// How many times the file was written.
    writes: u64,
    /// The new file to start with in place of one never saved over ([`file::start_fresh`]).
    fresh: Option<Content>,
    /// How that went, not yet taken: the names the old files have now.
    fresh_outcome: Option<Result<Vec<PathBuf>, String>>,
    /// Called after each outcome ([`Saver::on_outcome`]).
    wake: Option<Wake>,
    /// What the file holds, for the mark.
    saved: u64,
    /// What the mark is to say; none: it goes.
    mark: Option<u64>,
    /// The mark isn't so yet.
    mark_due: bool,
    /// Nobody keeps the mark: its thread couldn't be started.
    no_marks: bool,
    /// The writer thread has ended.
    ended: bool,
}

type Wake = Arc<dyn Fn() + Send + Sync>;

impl State {
    fn begin(begin: &Begin) -> State {
        State {
            saved: begin.saved,
            mark: match begin.mark {
                Found::Change(change) if begin.lost => Some(change),
                // Not what it says, but there.
                Found::Unclear => Some(!begin.saved),
                _ => None,
            },
            // One that tells of no loss goes.
            mark_due: !begin.lost && begin.mark != Found::None,
            ..State::default()
        }
    }

    /// Whether something handed over isn't written yet.
    fn unwritten(&self) -> bool {
        self.waiting.is_some() || self.fresh.is_some() || self.writing
    }

    /// Whether something handed over isn't done yet, its mark included.
    fn busy(&self) -> bool {
        self.unwritten() || self.mark_due
    }

    fn mark(&mut self, says: Option<u64>) {
        if self.mark != says && !self.no_marks {
            self.mark = says;
            self.mark_due = true;
        }
    }

    /// `change` was handed over. Marked, unless it is what the file holds and stays so: while an
    /// earlier change is on its way to the file, its going back is a change as well.
    fn handed(&mut self, change: u64) {
        if change != self.saved || self.unwritten() || self.mark.is_some() {
            self.mark(Some(change));
        }
    }

    /// The file holds `change` now; what was handed over since still waits.
    fn wrote(&mut self, change: u64) {
        self.saved = change;
        let waits = self.waiting.as_ref().map(|(_, waits)| *waits);
        self.mark(waits.filter(|waits| *waits != change));
    }
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Saver {
    pub(crate) fn start(path: PathBuf, disk: Disk, timing: Timing, begin: Begin) -> Saver {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::begin(&begin)),
            cv: Condvar::new(),
        });
        // The disk goes to the thread; it comes back if the thread can't be started.
        let handoff = Arc::new(Mutex::new(Some(disk)));
        let (worker, taken, p) = (shared.clone(), handoff.clone(), path.clone());
        let started = std::thread::Builder::new()
            .name("settings saver".into())
            .spawn(move || {
                let disk = taken.lock().unwrap_or_else(|e| e.into_inner()).take();
                if let Some(disk) = disk {
                    run(&worker, &p, disk, timing);
                }
                lock(&worker.state).ended = true;
                worker.cv.notify_all();
            });
        let inline = match started {
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("settings: no writer thread ({e}); writing on the caller's");
                handoff
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take()
                    .map(Mutex::new)
            }
        };
        let (keeper, p) = (shared.clone(), path.clone());
        let kept = match &inline {
            None => std::thread::Builder::new()
                .name("settings mark".into())
                .spawn(move || keep_mark(&keeper, Mark::beside(&p)))
                .map(drop),
            Some(_) => Err(std::io::Error::other("no writer thread")),
        };
        if let Err(e) = kept {
            tracing::warn!("settings: changes aren't marked ({e})");
            let mut s = lock(&shared.state);
            (s.no_marks, s.mark_due) = (true, false);
        }
        Saver {
            shared,
            inline,
            path,
        }
    }

    /// Hand `bytes` over to be written once changes settle.
    pub(crate) fn queue(&self, bytes: Vec<u8>, change: u64) {
        if let Some(disk) = &self.inline {
            let mut disk = disk.lock().unwrap_or_else(|e| e.into_inner());
            let mut mark = Mark::beside(&self.path);
            mark.set(change);
            let r = file::write(&self.path, &bytes, &mut disk);
            if r.is_ok() {
                mark.clear(change);
            }
            let mut s = lock(&self.shared.state);
            s.writes += u64::from(matches!(r, Ok(true)));
            s.outcome = Some(r.map(drop).map_err(|e| e.to_string()));
            return;
        }
        let now = Instant::now();
        let mut s = lock(&self.shared.state);
        s.handed(change);
        s.waiting = Some((bytes, change));
        s.first_change.get_or_insert(now);
        s.last_change = Some(now);
        self.shared.cv.notify_all();
    }

    /// Set the old file and its backups aside and write `bytes` as the new one, at once
    /// ([`file::start_fresh`]).
    pub(crate) fn start_fresh(&self, bytes: Vec<u8>, change: u64) {
        if let Some(disk) = &self.inline {
            let mut disk = disk.lock().unwrap_or_else(|e| e.into_inner());
            let r = file::start_fresh(&self.path, &bytes, &mut disk);
            let mut s = lock(&self.shared.state);
            s.writes += u64::from(r.is_ok());
            s.fresh_outcome = Some(r.map_err(|e| e.to_string()));
            return;
        }
        lock(&self.shared.state).fresh = Some((bytes, change));
        self.shared.cv.notify_all();
    }

    /// The person has seen what the mark told: it goes, unless it tells of this run by now.
    pub(crate) fn loss_seen(&self) {
        if self.inline.is_some() {
            Mark::beside(&self.path).clear(lock(&self.shared.state).saved);
            return;
        }
        let mut s = lock(&self.shared.state);
        if !s.unwritten() && s.failed.is_none() {
            s.mark(None);
            self.shared.cv.notify_all();
        }
    }

    pub(crate) fn fresh_outcome(&self) -> Option<Result<Vec<PathBuf>, String>> {
        lock(&self.shared.state).fresh_outcome.take()
    }

    /// Call `wake` after each outcome, on the writer thread (a window with nothing to draw
    /// doesn't look for one by itself).
    pub(crate) fn on_outcome(&self, wake: Wake) {
        lock(&self.shared.state).wake = Some(wake);
    }

    pub(crate) fn outcome(&self) -> Option<Result<(), String>> {
        lock(&self.shared.state).outcome.take()
    }

    pub(crate) fn writes(&self) -> u64 {
        lock(&self.shared.state).writes
    }

    /// Write what is waiting now and wait for it, until `deadline`. True when all was written.
    pub(crate) fn flush(&self, deadline: Option<Instant>) -> bool {
        self.shared.flush(deadline)
    }

    pub(crate) fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    /// Wait until `deadline` for everything handed over to be written and counted. Unlike
    /// [`Saver::flush`], it doesn't ask for the write: the thread writes when it is due.
    #[cfg(test)]
    pub(crate) fn wait_until_idle(&self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        let busy = |s: &mut State| s.busy();
        let (state, waited) = self
            .shared
            .cv
            .wait_timeout_while(lock(&self.shared.state), left, busy)
            .unwrap_or_else(|e| e.into_inner());
        drop(state);
        !waited.timed_out()
    }

    /// Write what is waiting, and once more what the last write couldn't save (until `deadline`),
    /// then end the thread once it has nothing left. True when all was written.
    pub(crate) fn stop(&self, deadline: Instant) -> bool {
        let written = self.shared.last_call(deadline);
        lock(&self.shared.state).stop = true;
        self.shared.cv.notify_all();
        written
    }
}

/// The writer thread's loop.
fn run(shared: &Shared, p: &std::path::Path, mut disk: Disk, timing: Timing) {
    let mut s = lock(&shared.state);
    loop {
        if let Some((bytes, change)) = s.fresh.take() {
            s.writing = true;
            drop(s);
            let r = file::start_fresh(p, &bytes, &mut disk);
            if let Err(e) = &r {
                tracing::warn!("settings: {} not started anew ({e})", p.display());
            }
            s = lock(&shared.state);
            s.writes += u64::from(r.is_ok());
            if r.is_ok() {
                s.wrote(change);
            }
            s.fresh_outcome = Some(r.map_err(|e| e.to_string()));
            s = said(shared, s);
            continue;
        }
        let Some(first) = s.first_change.filter(|_| s.waiting.is_some()) else {
            if s.stop {
                return;
            }
            s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        let last = s.last_change.unwrap_or(first);
        let due = (last + timing.settle).min(first + timing.longest);
        let now = Instant::now();
        if !(s.hurry || s.stop) && now < due {
            s = shared
                .cv
                .wait_timeout(s, due - now)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            continue;
        }
        let Some((bytes, change)) = s.waiting.take() else {
            continue;
        };
        s.first_change = None;
        s.hurry = false;
        s.writing = true;
        drop(s);
        let r = file::write(p, &bytes, &mut disk);
        if let Err(e) = &r {
            tracing::warn!("settings: {} not saved ({e})", p.display());
        }
        s = lock(&shared.state);
        s.writes += u64::from(matches!(r, Ok(true)));
        if r.is_ok() {
            s.wrote(change);
        }
        s.failed = r.is_err().then_some((bytes, change));
        s.outcome = Some(r.map(drop).map_err(|e| e.to_string()));
        s = said(shared, s);
    }
}

/// The mark thread's loop: the mark says what [`State::mark`] does, until the writer thread has ended.
fn keep_mark(shared: &Shared, mut mark: Mark) {
    let mut s = lock(&shared.state);
    loop {
        if s.mark_due {
            let (says, saved) = (s.mark, s.saved);
            drop(s);
            match says {
                Some(change) => mark.set(change),
                None => mark.clear(saved),
            }
            s = lock(&shared.state);
            if s.mark == says {
                s.mark_due = false;
                shared.cv.notify_all();
            }
        } else if s.ended {
            return;
        } else {
            s = shared.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// An outcome is there: whoever waits for it is told, and the window woken (without the lock).
fn said<'a>(shared: &'a Shared, mut s: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
    s.writing = false;
    shared.cv.notify_all();
    let Some(wake) = s.wake.clone() else {
        return s;
    };
    drop(s);
    wake();
    lock(&shared.state)
}
