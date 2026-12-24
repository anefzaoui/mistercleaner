//! The person's own changes (#18): the one place that opens the change engine with the person's
//! own rights, for every page. Never in a Mister Cleaner with more rights than the account's other
//! programs: any of them can write this journal, and acting on it would lend them those rights.
//! What is the whole computer's is another process's work.
//!
//! - [`open`] starts a [`Session`] on a thread of its own, one at a time in this process. The
//!   engine stays open, and its journal locked, until the session is dropped.
//! - [`Session::look_at`] tells what each change is about now: whose record it writes.
//! - [`Session::preview`] says what would happen; [`Session::run`] then makes exactly that preview,
//!   after the person said yes. [`Session::undo`] takes changes back.
//! - Both look again right before and right after: the engine compares the record, and a record says
//!   nothing of the entry it belongs to. If that is another one by then, nothing is written, or what
//!   was written is taken back at once.
//! - The window calls [`Session::look`] once a frame and never waits.
//! - A session that is dropped (the page closed) finishes what it is at, then ends. As Mister
//!   Cleaner ends, [`finish`] ends one that is still there, with a question open for example.
//!
//! Only the changes of [`allowed`] pass, for a preview, a run and an undo: the journal is in the
//! person's own folder, so what it says isn't trusted either.
//!
//! **Not in a release yet:** [`open`] is compiled into debug and `dev` builds only, and there it
//! opens in a test machine alone ([`closed`]).

#![cfg_attr(
    not(any(test, debug_assertions, feature = "dev")),
    allow(dead_code, reason = "a release has no way in yet")
)]

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, BatchKind, BatchReport, BatchView, Change, Config, Engine, EngineError, Exclusions,
    JournalError, Preview, Recovery, RegRoot, RunProgress, Side, Status, SysError, System,
    UndoError, UndoOptions,
};

use crate::tools::startup::switch::{Now, wants};

/// Where a startup entry's switch is kept, in the account's own registry.
const STARTUP_RECORDS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// Whether a change is one of those made from here. One more kind is one more line.
fn allowed(change: &Change) -> bool {
    match change {
        Change::SetValue { key, .. } | Change::DeleteValue { key, .. } => {
            let path = key.path.to_lowercase();
            let below = path.strip_prefix(&STARTUP_RECORDS.to_lowercase());
            let below = below.and_then(|p| p.strip_prefix('\\'));
            key.root == RegRoot::CurrentUser
                && below.is_some_and(|k| ["run", "startupfolder"].contains(&k))
        }
        _ => false,
    }
}

/// Why something wasn't started. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another session is open in this Mister Cleaner.
    Busy,
    /// A change of a kind that isn't made from here.
    NotAllowed,
    /// There is no thread for it, or the session has ended.
    NoThread,
}

/// Why the session ended, or an order wasn't carried out: each needs something else of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Another Mister Cleaner has the journal open: try again later.
    InUse,
    /// The folder can be written by other accounts: not used.
    Insecure(String),
    /// Lines of the journal are damaged: the person decides what to do with it.
    Damaged(String),
    /// Started as administrator: a normal start can do this.
    Raised,
    Other(String),
}

impl From<EngineError> for Failure {
    fn from(e: EngineError) -> Failure {
        let words = e.to_string();
        match e {
            EngineError::Raised => Failure::Raised,
            EngineError::Insecure(_) => Failure::Insecure(words),
            EngineError::Journal(JournalError::Busy) => Failure::InUse,
            EngineError::Journal(JournalError::Corrupt { .. }) => Failure::Damaged(words),
            _ => Failure::Other(words),
        }
    }
}

/// What a session tells, in order.
#[derive(Debug)]
pub enum News {
    /// The engine is open: what a crash had cut, and what can be undone.
    Opened(Recovery, Vec<BatchView>),
    /// What each change is about, in the order they were given.
    Looked(Vec<Now>),
    Previewed(Box<Preview>),
    /// Nothing was written: these changes, by their numbers, are about something else by now.
    Stale(Vec<u32>),
    /// How the run ended, what the look after it found for each change that was made, and the
    /// batches as they are now.
    Ran(BatchReport, Vec<(u32, After)>, Vec<BatchView>),
    /// What came of each change that was to be undone.
    Undone(Vec<(u32, Undid)>, Vec<BatchView>),
    /// The order wasn't carried out, or the session couldn't start.
    Failed(Failure),
    /// Nothing comes any more.
    Ended,
}

/// What the look right after a change found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum After {
    /// The same entry, and Windows shows it as it was asked for.
    AsAsked,
    /// The same entry, and Windows doesn't show it so.
    NotShown,
    /// Another entry, or none: the change was taken back at once.
    TakenBack,
    /// The same, and it couldn't be taken back.
    Left(UndoError),
}

/// What came of undoing one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undid {
    Done,
    /// It is undone, and there was no such entry any more, before and after.
    Gone,
    /// It is undone, and Windows doesn't show the entry so.
    NotShown,
    /// It is undone, and in that very moment the entry became another one: this.
    Replaced(Now),
    /// The entry isn't the one of the question any more: not undone.
    Stale,
    Failed(UndoError),
}

/// Tells what a change is about, on the session's thread.
pub type Watch = Arc<dyn Fn(&Change) -> Now + Send + Sync>;

/// What the person said yes to: each change's number and what it was about then.
pub type Agreed = Vec<(u32, Now)>;

/// Whether change `n` is still about what was agreed; one that nobody looked at isn't.
fn as_agreed(agreed: &Agreed, n: u32, now: &Now) -> bool {
    agreed.iter().any(|(of, was)| *of == n && was.same(now))
}

enum Order {
    Look(Vec<Change>, Watch),
    Preview(String, BatchKind, Vec<Change>, Exclusions),
    Run(Box<Preview>, Agreed, Watch, Arc<RunProgress>),
    Undo(u64, Agreed, Watch),
    /// Nothing comes after it: the session ends.
    End,
}

/// The session that is open: how to stop its run, and how to end it.
struct Open {
    progress: Arc<RunProgress>,
    orders: Sender<Order>,
}

/// The session there may be in this process, for [`open`] and [`finish`].
struct One {
    open: Mutex<Option<Open>>,
    ended: Condvar,
}

impl One {
    const fn new() -> One {
        One {
            open: Mutex::new(None),
            ended: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static ONE: One = One::new();

/// The session's place, given back when its thread ends, by a panic too.
struct Place(&'static One);

impl Drop for Place {
    fn drop(&mut self) {
        *self.0.lock() = None;
        self.0.ended.notify_all();
    }
}

/// The engine, open for one page.
pub struct Session {
    one: &'static One,
    orders: Sender<Order>,
    news: Receiver<News>,
    progress: Arc<RunProgress>,
    ended: bool,
}

// The change that sets the constant opens the door below for a release too: set alone, it would say
// that people can switch entries while they can't.
const _: () = assert!(
    !crate::abilities::SWITCH_STARTUP,
    "entries are switched in a test machine only"
);

/// Why no real change can be made by this Mister Cleaner; none when it can. Until the rounds in the
/// test machines have passed, a release has no way in, and a build for tests opens only when it was
/// asked to and runs in a test machine: the switch alone would do nothing on a person's own PC.
pub fn closed() -> Option<&'static str> {
    let built = cfg!(all(windows, any(debug_assertions, feature = "dev")));
    let asked = || std::env::var_os("MCL_STARTUP_SWITCH").is_some_and(|v| v == "1");
    #[cfg(windows)]
    let machine = crate::win32::in_a_virtual_machine;
    #[cfg(not(windows))]
    let machine = || false;
    closed_for(built, asked, machine)
}

fn closed_for(
    built: bool,
    asked: impl FnOnce() -> bool,
    machine: impl FnOnce() -> bool,
) -> Option<&'static str> {
    if !built {
        return Some("Switching an entry comes in a later version.");
    }
    if !asked() || !machine() {
        return Some("This test build switches entries only in a test machine.");
    }
    None
}

/// Opens the engine for a page. `wake` is called after each piece of news.
#[cfg(all(windows, not(test), any(debug_assertions, feature = "dev")))]
pub fn open(wake: impl Fn() + Send + 'static) -> Result<Session, Refused> {
    if closed().is_some() {
        return Err(Refused::NotAllowed);
    }
    let make = || {
        let dir = crate::own_places::person_changes_dir().map_err(|e| {
            tracing::warn!("own changes: no place for the journal: {e:?}");
            Failure::Other("Windows didn't say where this account's folders are".into())
        })?;
        let config = Config {
            side: Side::Person {
                places: Vec::new(),
                personal: Vec::new(),
            },
            dir,
            protected_paths: mcl_ipc::data_dir().into_iter().collect(),
            protected_keys: Vec::new(),
        };
        Ok((crate::win32::changes::Win32System::new(), config))
    };
    Session::start(&ONE, make, wake)
}

/// As Mister Cleaner ends: asks a run to stop after the change it is at, and waits for the session
/// to end, at most `limit`. What is cut anyway is settled when the engine opens next. True when
/// nothing is left running.
pub fn finish(limit: Duration) -> bool {
    finish_one(&ONE, limit)
}

fn finish_one(one: &One, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let mut open = one.lock();
    loop {
        let Some(session) = &*open else {
            return true;
        };
        // An undo can't be stopped: it is waited for. One that has no order ends at once.
        session.progress.stop();
        let _ = session.orders.send(Order::End);
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            tracing::warn!("own changes: still at work after {} s", limit.as_secs());
            return false;
        }
        // Asked again now and then: a run that had just been ordered has a progress of its own.
        let wait = left.min(Duration::from_millis(100));
        open = one
            .ended
            .wait_timeout(open, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// Tests of the pages: a session over a made-up Windows, its journal in `dir`.
#[cfg(test)]
pub fn made_up(
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
) -> Result<Session, Refused> {
    let config = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: dir.join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    };
    Session::start(
        Box::leak(Box::new(One::new())),
        move || Ok((system, config)),
        || {},
    )
}

/// Whether there is a journal to look into, so that a look alone makes none.
pub fn any() -> bool {
    crate::own_places::person_changes_dir().is_ok_and(|f| f.is_dir())
}

impl Session {
    fn start<S: System>(
        one: &'static One,
        make: impl FnOnce() -> Result<(S, Config), Failure> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Session, Refused> {
        let progress = RunProgress::new();
        let (orders, ordered) = mpsc::channel();
        {
            let mut open = one.lock();
            if open.is_some() {
                return Err(Refused::Busy);
            }
            *open = Some(Open {
                progress: progress.clone(),
                orders: orders.clone(),
            });
        }
        let place = Place(one);
        let (tell, news) = mpsc::channel();
        let work = move || {
            let place = place;
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            let say = |n: News| {
                // Nobody listens any more once the page is closed.
                let _ = tell.send(n);
                wake();
            };
            let done = crate::caught::catch(|| match make() {
                Ok((system, config)) => serve(system, config, &ordered, &say),
                Err(e) => say(News::Failed(e)),
            });
            if let Err(panic) = done {
                tracing::error!("own changes: a panic: {}", crate::caught::text(&*panic));
                say(News::Failed(Failure::Other(
                    "Mister Cleaner failed in the middle of this.".into(),
                )));
            }
            // The place is free before the page hears that the session ended.
            drop(place);
            say(News::Ended);
        };
        std::thread::Builder::new()
            .name("mcl-own-changes".into())
            .spawn(work)
            .map_err(|e| {
                tracing::error!("own changes: no thread: {e}");
                Refused::NoThread
            })?;
        Ok(Session {
            one,
            orders,
            news,
            progress,
            ended: false,
        })
    }

    fn order(&self, order: Order) -> Result<(), Refused> {
        self.orders.send(order).map_err(|_| Refused::NoThread)
    }

    /// Asks what each of `changes` is about now.
    pub fn look_at(&self, changes: Vec<Change>, watch: &Watch) -> Result<(), Refused> {
        self.order(Order::Look(changes, watch.clone()))
    }

    /// Asks what `changes` would do. Nothing is changed.
    pub fn preview(
        &self,
        title: &str,
        kind: BatchKind,
        changes: Vec<Change>,
        exclusions: Exclusions,
    ) -> Result<(), Refused> {
        if !changes.iter().all(allowed) {
            return Err(Refused::NotAllowed);
        }
        self.order(Order::Preview(title.into(), kind, changes, exclusions))
    }

    /// Makes exactly what `preview` says, once the person agreed to it for what `agreed` says each
    /// change is about.
    pub fn run(&mut self, preview: Preview, agreed: Agreed, watch: &Watch) -> Result<(), Refused> {
        if !preview.items().iter().all(|i| allowed(&i.change)) {
            return Err(Refused::NotAllowed);
        }
        // A cancelled one stays cancelled: each run has its own.
        self.progress = RunProgress::new();
        if let Some(open) = &mut *self.one.lock() {
            open.progress = self.progress.clone();
        }
        let progress = self.progress.clone();
        self.order(Order::Run(
            Box::new(preview),
            agreed,
            watch.clone(),
            progress,
        ))
    }

    /// Takes back the changes of `batch` that `agreed` names.
    pub fn undo(&self, batch: u64, agreed: Agreed, watch: &Watch) -> Result<(), Refused> {
        self.order(Order::Undo(batch, agreed, watch.clone()))
    }

    /// How far the run is; [`RunProgress::cancel`] before its changes start, [`RunProgress::stop`]
    /// after the change it is at.
    #[expect(dead_code, reason = "Run Cleaner's progress (#19)")]
    pub fn progress(&self) -> &RunProgress {
        &self.progress
    }

    /// The next piece of news, if there is one.
    pub fn look(&mut self) -> Option<News> {
        if self.ended {
            return None;
        }
        let news = match self.news.try_recv() {
            Ok(n) => n,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => News::Ended,
        };
        self.ended = matches!(news, News::Ended);
        Some(news)
    }
}

impl Drop for Session {
    /// What was ordered before is still done.
    fn drop(&mut self) {
        let _ = self.orders.send(Order::End);
    }
}

/// The session's work: opens the engine, then does each order until nobody can give one.
fn serve<S: System>(system: S, config: Config, orders: &Receiver<Order>, say: &dyn Fn(News)) {
    let (mut engine, recovery) = match Engine::open(system, config) {
        Ok(open) => open,
        Err(e) => {
            tracing::warn!("own changes: the engine didn't open");
            return say(News::Failed(e.into()));
        }
    };
    say(News::Opened(recovery, batches(&engine)));
    while let Ok(order) = orders.recv() {
        match order {
            Order::End => return,
            Order::Look(changes, watch) => {
                say(News::Looked(changes.iter().map(|c| watch(c)).collect()));
            }
            Order::Preview(title, kind, changes, exclusions) => {
                let preview = engine
                    .preview_excluding(&title, changes, exclusions)
                    .made_by(kind);
                say(News::Previewed(Box::new(preview)));
            }
            Order::Run(preview, agreed, watch, progress) => {
                let stale: Vec<u32> = (1..)
                    .zip(preview.items())
                    .filter(|(_, i)| matches!(i.action, Action::Apply))
                    .filter(|(n, i)| !as_agreed(&agreed, *n, &watch(&i.change)))
                    .map(|(n, _)| n)
                    .collect();
                if !stale.is_empty() {
                    say(News::Stale(stale));
                    continue;
                }
                // The person's side makes no restore point, so this is never asked.
                let mut ask = |_: &SysError| false;
                match engine.run_with_progress(&preview, &mut ask, &progress) {
                    Ok(report) => {
                        let after = looked_after(&mut engine, &preview, &report, &agreed, &watch);
                        say(News::Ran(report, after, batches(&engine)));
                    }
                    // It writes nothing more until it is opened again.
                    Err(e) => return say(News::Failed(e.into())),
                }
            }
            Order::Undo(batch, agreed, watch) => {
                let ours = engine
                    .batch(batch)
                    .is_some_and(|b| b.steps.values().all(|s| allowed(&s.step.change)));
                if ours {
                    let done = undo(&mut engine, batch, &agreed, &watch);
                    say(News::Undone(done, batches(&engine)));
                } else {
                    tracing::warn!(batch, "own changes: not undone: not one of ours");
                    say(News::Failed(Failure::Other(
                        "This isn't a change Mister Cleaner makes from here, so it isn't undone."
                            .into(),
                    )));
                }
            }
        }
    }
}

/// Looks at each change that was made: one that hit another entry than the agreed one is taken back.
fn looked_after<S: System>(
    engine: &mut Engine<S>,
    preview: &Preview,
    report: &BatchReport,
    agreed: &Agreed,
    watch: &Watch,
) -> Vec<(u32, After)> {
    let mut out = Vec::new();
    for n in report.done.iter().copied() {
        let Some(item) = preview.items().get(n as usize - 1) else {
            continue;
        };
        let now = watch(&item.change);
        let after = if !as_agreed(agreed, n, &now) {
            let back = report.batch.ok_or(UndoError::NoSuchChange);
            match back.and_then(|b| engine.undo_change(b, n, UndoOptions::default())) {
                Ok(()) => After::TakenBack,
                Err(e) => After::Left(e),
            }
        } else if now.on() == wants(&item.change) {
            After::AsAsked
        } else {
            After::NotShown
        };
        out.push((n, after));
    }
    out
}

/// Undoes the agreed changes of `batch`, last first, each looked at right before and right after.
fn undo<S: System>(
    engine: &mut Engine<S>,
    batch: u64,
    agreed: &Agreed,
    watch: &Watch,
) -> Vec<(u32, Undid)> {
    let mut out = Vec::new();
    for (n, was) in agreed.iter().rev() {
        let step = engine.batch(batch).and_then(|b| b.steps.get(n));
        let Some(change) = step.map(|s| s.step.change.clone()) else {
            out.push((*n, Undid::Failed(UndoError::NoSuchChange)));
            continue;
        };
        if !was.same(&watch(&change)) {
            out.push((*n, Undid::Stale));
            continue;
        }
        let undid = match engine.undo_change(batch, *n, UndoOptions::default()) {
            Err(e) => Undid::Failed(e),
            Ok(()) => {
                let now = watch(&change);
                // Only a switch the other way was ever made.
                let back = wants(&change).map(|on| !on);
                match &now {
                    now if !was.same(now) => Undid::Replaced(now.clone()),
                    Now::Gone => Undid::Gone,
                    Now::There(_) if now.on() != back => Undid::NotShown,
                    _ => Undid::Done,
                }
            }
        };
        out.push((*n, undid));
    }
    out
}

/// The changes of `batch` that stand, with their numbers.
pub fn standing(batch: &BatchView) -> Vec<(u32, Change)> {
    let steps = batch.steps.values().filter(|s| s.status == Status::Done);
    steps.map(|s| (s.seq, s.step.change.clone())).collect()
}

fn batches<S: System>(engine: &Engine<S>) -> Vec<BatchView> {
    engine.batches().cloned().collect()
}

#[cfg(test)]
mod tests;
