//! The person's own changes (#18): the door to the change engine ([`door`]), and a session for a page
//! that has no thread of its own.
//!
//! - [`open`] starts a [`Session`] on a thread, for one [`Act`], one at a time in this process. The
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
//! An act with a thread of its own takes the engine from [`door::here`] instead.

#![cfg_attr(
    not(any(test, windows)),
    allow(dead_code, reason = "only Windows has these records")
)]

pub mod door;

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use mcl_changes::{
    Action, BatchKind, BatchReport, BatchView, Change, Config, Exclusions, Preview, Recovery,
    RunProgress, Status, StepView, System, UndoError, UndoOptions,
};

use crate::tools::startup::switch::{Now, wants};
pub use door::{Act, Closed, Failure, Refused, closed, finish};
use door::{One, Own, Place};

/// What a session tells, in order.
#[derive(Debug)]
pub enum News {
    /// The engine is open: what a crash had cut, and what can be undone.
    Opened(Recovery, Vec<BatchView>),
    /// What each change is about, in the order they were given.
    Looked(Vec<Now>),
    Previewed(Box<Preview>),
    /// Nothing was written: these changes, by their numbers, are about this by now, and not what
    /// was agreed; or it can't be told.
    Stale(Vec<(u32, Now)>),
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
    /// The same entry, and its record, read again as Windows reads it, says what was asked for.
    AsAsked,
    /// The same entry, and its record, read again, says something else.
    NotShown,
    /// Another entry, or none, or it can't be told: this. The change was taken back at once.
    TakenBack(Now),
    /// The same, and it couldn't be taken back.
    Left(Now, UndoError),
    /// The same entry, and Windows couldn't put its record on the disk: the change stays open in the
    /// journal, and nobody can say yet that it was made.
    Unsettled,
}

/// What came of undoing one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undid {
    Done,
    /// It is undone, and there was no such entry any more, before and after.
    Gone,
    /// It is undone, and its record, read again, says something else.
    NotShown,
    /// It is undone, and right after it the entry was another one, or none, or it can't be told:
    /// this.
    Replaced(Now),
    /// The entry isn't the one of the question any more, or that can't be told: not undone.
    Stale(Now),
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

/// The engine, open for one page.
pub struct Session {
    act: Act,
    orders: Sender<Order>,
    news: Receiver<News>,
    progress: Arc<RunProgress>,
    ended: bool,
}

/// Opens the engine for a page that does `act`. `wake` is called after each piece of news. Refused
/// while the act is [`closed`], whoever asks.
#[cfg(all(windows, not(test)))]
pub fn open(act: Act, wake: impl Fn() + Send + 'static) -> Result<Session, Refused> {
    Session::start(act, closed(act), &door::ONE, door::this_accounts, wake)
}

/// Tests of the pages: a session over a made-up Windows, its journal in `dir`. All sessions of a
/// `dir` share one place, as the app's do: the next one waits for the last one's end, and never
/// meets its journal still open.
#[cfg(test)]
pub fn made_up(
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
) -> Result<Session, Refused> {
    made_up_waking(dir, system, || {})
}

/// [`made_up`], with what the session calls after each piece of news: one that waits there keeps the
/// session from ending.
#[cfg(test)]
pub fn made_up_waking(
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
    wake: impl Fn() + Send + 'static,
) -> Result<Session, Refused> {
    let config = door::made_up_config(dir);
    let make = move || Ok((system, config));
    Session::start(Act::SwitchStartup, None, place_of(dir), make, wake)
}

/// Waits until the session that was opened last over `dir` is gone, its journal closed: a page is
/// done with its session before that. For a test that opens the journal itself.
#[cfg(test)]
pub fn let_go(dir: &std::path::Path) {
    let gone = door::finish_one(place_of(dir), std::time::Duration::from_secs(60));
    assert!(gone, "the session doesn't end");
}

/// The one place of all sessions over `dir`.
#[cfg(test)]
fn place_of(dir: &std::path::Path) -> &'static One {
    use std::collections::HashMap;
    use std::path::PathBuf;
    static PLACES: std::sync::Mutex<Option<HashMap<PathBuf, &'static One>>> =
        std::sync::Mutex::new(None);
    let mut places = PLACES.lock().unwrap_or_else(|e| e.into_inner());
    let places = places.get_or_insert_with(HashMap::new);
    places
        .entry(dir.to_path_buf())
        .or_insert_with(|| Box::leak(Box::new(One::new())))
}

/// Whether there is a journal to look into, so that a look alone makes none.
pub fn any() -> bool {
    crate::own_places::person_changes_dir().is_ok_and(|f| f.is_dir())
}

impl Session {
    fn start<S: System>(
        act: Act,
        why: Option<Closed>,
        one: &'static One,
        make: impl FnOnce() -> Result<(S, Config), Failure> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Session, Refused> {
        let progress = RunProgress::new();
        let (orders, ordered) = mpsc::channel();
        let ends = orders.clone();
        let place = Place::take(act, why, one, move || {
            let _ = ends.send(Order::End);
        })?;
        let (tell, news) = mpsc::channel();
        let work = move || {
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            let say = |n: News| {
                // Nobody listens any more once the page is closed.
                let _ = tell.send(n);
                wake();
            };
            // The place is free before the page hears that the session ended.
            let done = crate::caught::catch(|| match make() {
                Ok((system, config)) => serve(place, system, config, &ordered, &say),
                Err(e) => {
                    drop(place);
                    say(News::Failed(e));
                }
            });
            if let Err(panic) = done {
                tracing::error!("own changes: a panic: {}", crate::caught::text(&*panic));
                say(News::Failed(Failure::Other(
                    "Mister Cleaner failed in the middle of this.".into(),
                )));
            }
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
            act,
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
        if !changes.iter().all(|c| self.act.allows(c)) {
            return Err(Refused::NotAllowed);
        }
        self.order(Order::Preview(title.into(), kind, changes, exclusions))
    }

    /// Makes exactly what `preview` says, once the person agreed to it for what `agreed` says each
    /// change is about.
    pub fn run(&mut self, preview: Preview, agreed: Agreed, watch: &Watch) -> Result<(), Refused> {
        // A cancelled one stays cancelled: each run has its own.
        self.progress = RunProgress::new();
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
fn serve<S: System>(
    place: Place,
    system: S,
    config: Config,
    orders: &Receiver<Order>,
    say: &dyn Fn(News),
) {
    let (mut engine, recovery) = match Own::open(place, system, config) {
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
                match engine.preview(&title, changes, exclusions) {
                    Ok(preview) => say(News::Previewed(Box::new(preview.made_by(kind)))),
                    Err(r) => say(News::Failed(r.into())),
                }
            }
            Order::Run(preview, agreed, watch, progress) => {
                let stale: Vec<(u32, Now)> = (1..)
                    .zip(preview.items())
                    .filter(|(_, i)| matches!(i.action, Action::Apply))
                    .map(|(n, i)| (n, watch(&i.change)))
                    .filter(|(n, now)| !as_agreed(&agreed, *n, now))
                    .collect();
                if !stale.is_empty() {
                    say(News::Stale(stale));
                    continue;
                }
                match engine.run(&preview, &progress) {
                    Ok(report) => {
                        let after = looked_after(&mut engine, &preview, &report, &agreed, &watch);
                        say(News::Ran(report, after, batches(&engine)));
                    }
                    // It writes nothing more until it is opened again.
                    Err(e) => return say(News::Failed(e)),
                }
            }
            Order::Undo(batch, agreed, watch) => {
                if engine.batch(batch).is_some() {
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

/// Looks at each change that was made, or that nobody can say was made or not: one that hit another
/// entry than the agreed one is taken back.
fn looked_after<S: System>(
    engine: &mut Own<S>,
    preview: &Preview,
    report: &BatchReport,
    agreed: &Agreed,
    watch: &Watch,
) -> Vec<(u32, After)> {
    let mut out = Vec::new();
    let done = report.done.iter().map(|n| (*n, true));
    let unknown = report.unknown.iter().map(|(n, _)| (*n, false));
    for (n, settled) in done.chain(unknown) {
        let Some(item) = preview.items().get(n as usize - 1) else {
            continue;
        };
        let now = watch(&item.change);
        let after = if !as_agreed(agreed, n, &now) {
            let back = report.batch.ok_or(UndoError::NoSuchChange);
            match back.and_then(|b| engine.undo_change(b, n, UndoOptions::default())) {
                Ok(()) => After::TakenBack(now),
                Err(e) => After::Left(now, e),
            }
        } else if !settled {
            After::Unsettled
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
    engine: &mut Own<S>,
    batch: u64,
    agreed: &Agreed,
    watch: &Watch,
) -> Vec<(u32, Undid)> {
    let mut out = Vec::new();
    for (n, was) in agreed.iter().rev() {
        let step = engine.batch(batch).and_then(|b| b.steps.get(n));
        let of = |s: &StepView| (s.step.clone(), s.status == PARTLY);
        let Some((step, partly)) = step.map(of) else {
            out.push((*n, Undid::Failed(UndoError::NoSuchChange)));
            continue;
        };
        let change = &step.change;
        let now = watch(change);
        if !was.same(&now) {
            out.push((*n, Undid::Stale(now)));
            continue;
        }
        // The engine takes a change that failed halfway back whatever is there now. A record is
        // written whole or not at all: one that isn't, byte for byte, what this change writes or
        // what was there before is someone else's, whether its entry is there or gone.
        if partly && let Err(why) = engine.untouched(&step) {
            out.push((*n, Undid::Failed(why)));
            continue;
        }
        let undid = match engine.undo_change(batch, *n, UndoOptions::default()) {
            // Written in the running Windows all the same: whose record it is now counts more.
            Err(e @ UndoError::NotOnDisk(_)) => match watch(change) {
                now if was.same(&now) => Undid::Failed(e),
                now => Undid::Replaced(now),
            },
            Err(e) => Undid::Failed(e),
            Ok(()) => {
                let now = watch(change);
                // Only a switch the other way was ever made.
                let back = wants(change).map(|on| !on);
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

/// It failed, and what it was to change isn't as it was before.
pub const PARTLY: Status = Status::Failed { partial: true };

/// The changes of `batch` that stand or may, with their numbers: what an undo is offered for. Also
/// one that Windows couldn't put on the disk yet, or its undo: the engine undoes both.
pub fn standing(batch: &BatchView) -> Vec<(u32, Change)> {
    let stands = |s: &&StepView| {
        matches!(s.status, Status::Done | Status::Pending | Status::Undoing) || s.status == PARTLY
    };
    let steps = batch.steps.values().filter(stands);
    steps.map(|s| (s.seq, s.step.change.clone())).collect()
}

fn batches<S: System>(engine: &Own<S>) -> Vec<BatchView> {
    engine.batches().cloned().collect()
}

#[cfg(test)]
mod tests;
