//! What Debloat > Apps asks of the change engine (#30): what is known of earlier removals, what
//! would happen to the apps the person ticked, their removal, and putting one back.
//!
//! - Every order runs on a thread of its own ([`Worker`]), one at a time; the window never waits.
//! - The engine is open only while an order runs, so other pages can use the same journal. It is
//!   opened by the one door ([`crate::own_changes::door`]), which lets through store apps only.
//! - An app is removed only as the question showed it: each is read again, and one that is another
//!   version by now, gone, or comes back in another way than was said is left alone.
//! - **Not in a release yet**: while [`crate::abilities::REMOVE_APPS`] is `false`, the door opens
//!   this only in a debug or `dev` build that was asked for it in a test machine. It is asked for the
//!   page's button and again by the door itself.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use mcl_changes::{
    Action, Back, BatchKind, Change, End, ErrorKind, Exclusions, Left, PackageId, PackageInfo,
    PackageKind, Refusal, RunProgress, State, Status, System, UndoError, UndoOptions,
};
use mcl_debloat::apps::{App, left_store};

pub use crate::own_changes::Closed;
use crate::own_changes::door::{self, Act, Own, Place, Refused};

/// Why the page removes nothing here; none when it can.
pub fn closed() -> Option<Closed> {
    door::closed(Act::RemoveApps)
}

/// Why an order wasn't carried out. Nothing was changed by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Closed(Closed),
    /// Another page of this Mister Cleaner is at work, or its question is open: it is free after it.
    Busy,
    /// Another Mister Cleaner has the journal open, or another program has its folder in use.
    InUse,
    /// Lines of the journal are damaged.
    Damaged,
    /// Its folder can be written by other accounts.
    Insecure,
    /// The order broke inside Mister Cleaner: how far it came isn't known.
    Broke,
    Other(String),
}

impl From<door::Failure> for Failure {
    fn from(why: door::Failure) -> Failure {
        match why {
            door::Failure::Refused(Refused::Closed(why)) => Failure::Closed(why),
            door::Failure::Refused(Refused::Busy) => Failure::Busy,
            door::Failure::InUse => Failure::InUse,
            door::Failure::Refused(why) => {
                Failure::Other(format!("Mister Cleaner refused it ({why:?})"))
            }
            door::Failure::Raised => Failure::Closed(Closed::Raised),
            door::Failure::Damaged(_) => Failure::Damaged,
            door::Failure::Insecure(_) => Failure::Insecure,
            door::Failure::Other(why) => Failure::Other(why),
        }
    }
}

/// Why an app stays, or stayed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stay {
    /// Another version is there than the one the person was asked about.
    Updated,
    /// It was gone already.
    Gone,
    /// Windows or other apps need it, or that couldn't be ruled out.
    Needed,
    /// What is known of it isn't what the question said any more.
    Changed,
    /// It couldn't be read.
    Unread,
    /// It is open.
    InUse,
    /// Windows, or a rule of the PC's owner, doesn't allow it.
    Denied,
    /// Its turn never came: something went wrong before.
    NotTried,
    /// Windows' answer.
    Other(String),
}

/// One app, as it would go: what is there now, and how it comes back.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub back: Back,
    old: State,
}

/// One app the person ticked, read again for the question.
#[derive(Clone, Debug)]
pub struct Asked {
    pub app: App,
    pub goes: Result<Shown, Stay>,
}

impl Asked {
    /// Made up, for the pictures and the page's tests: no engine has read it.
    pub fn made_up(app: &App, goes: Result<Back, Stay>) -> Asked {
        Asked {
            app: app.clone(),
            goes: goes.map(|back| Shown {
                back,
                old: State::Package(None),
            }),
        }
    }
}

/// What became of one app the person said yes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fate {
    /// It is gone, and it was Mister Cleaner that removed it: this change of the journal.
    Removed(At),
    /// It is gone, but that couldn't be written down: it can't be put back here.
    Unwritten,
    /// Windows hadn't said yet whether it removed it.
    NotKnown(At),
    Stays(Stay),
}

/// A change's place in the journal: its batch, and its number in it.
pub type At = (u64, u32);

/// A removal in the journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past {
    pub at: At,
    /// When, in milliseconds since 1970.
    pub time: u64,
    pub full_name: String,
    pub info: PackageInfo,
    pub state: PastState,
    /// What Windows says of it now: the journal keeps what was, whatever became of the app since.
    pub today: Today,
    /// Mister Cleaner ended in the middle of that removal of apps.
    pub cut: bool,
    /// Putting it back was tried since, and the last try failed.
    pub refused: bool,
}

/// Whether this account has an app of the journal now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Today {
    There,
    /// It isn't there, with the way back there is now; none when it was in the files Windows kept, and
    /// Windows doesn't say that it still has them.
    Gone(Option<Back>),
    /// Windows couldn't be asked: nothing is said of it.
    Unread,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastState {
    /// Mister Cleaner removed it.
    Removed,
    /// It was found gone later: whoever removed it.
    Gone,
    /// Whether Windows removed it isn't known yet.
    NotKnown,
    /// Windows never said, and it was still there well after: it wasn't removed.
    Stayed,
    /// It was put back.
    Returned,
    /// Putting it back was cut, and whether it is back isn't known yet.
    MaybeBack,
}

/// Why an app wasn't put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotBack {
    /// Whether it was removed at all isn't known yet.
    NotKnownYet,
    /// Windows hadn't answered in time: it may still come.
    NoAnswer,
    /// It is there again already.
    There,
    /// Windows no longer has its files, or couldn't use them.
    Failed,
    /// It belongs to another account.
    OtherAccount,
    Order(Failure),
    Other(String),
}

impl From<UndoError> for NotBack {
    fn from(e: UndoError) -> NotBack {
        match e {
            UndoError::NotKnownYet | UndoError::Pending => NotBack::NotKnownYet,
            UndoError::NotBack(e) if e.kind == ErrorKind::NoAnswer => NotBack::NoAnswer,
            UndoError::NotBack(_) | UndoError::NotUndoable(_) => NotBack::Failed,
            UndoError::AlreadyUndone | UndoError::Drifted(_) => NotBack::There,
            UndoError::OtherAccount => NotBack::OtherAccount,
            e => NotBack::Other(e.to_string()),
        }
    }
}

/// Who carries out the page's orders: the change engine, or a made-up one.
pub trait Remover {
    /// The removals in the journal, the newest first. Makes no journal where there is none.
    fn look(&mut self) -> Result<Vec<Past>, Failure>;
    /// What would happen to each of `apps`. Removes nothing.
    fn ask(&mut self, apps: &[App]) -> Result<Vec<Asked>, Failure>;
    /// Removes the apps the person said yes to, one by one, and says what became of each, in the
    /// same order. An error means that nothing was removed.
    fn remove(&mut self, agreed: &[Asked]) -> Result<Vec<Fate>, Failure>;
    fn put_back(&mut self, at: At) -> Result<(), NotBack>;
}

/// The change engine as a [`Remover`]. `system` gives the Windows it works on, new for each look.
pub struct ByEngine<F, O> {
    pub system: F,
    /// Opens the engine, for one order; with the place of the one before, when that was kept.
    pub engine: O,
    /// The folder of the person's own journal.
    pub dir: PathBuf,
}

impl<S: System, F: Fn() -> S, O: Fn(Option<Place>) -> Result<Own<S>, door::Failure>>
    ByEngine<F, O>
{
    fn open(&self) -> Result<Own<S>, Failure> {
        Ok((self.engine)(None)?)
    }

    /// Why an app isn't as the engine or the question had it: "updated" only when this very version is
    /// known to be gone, and another there.
    fn missing(&self, app: &App) -> Stay {
        let sys = (self.system)();
        match sys.package(&package(app)) {
            // Something else about it changed.
            Ok(Some(_)) => return Stay::Changed,
            Ok(None) => {}
            Err(_) => return Stay::Unread,
        }
        match sys.has_app(&family(app)) {
            Ok(true) => Stay::Updated,
            Ok(false) => Stay::Gone,
            Err(_) => Stay::Unread,
        }
    }

    /// Why an app of a preview stays that doesn't go as it was shown.
    fn stays(&self, app: &App, action: &Action) -> Stay {
        match action {
            Action::Refused(Refusal::Needed) => Stay::Needed,
            Action::Refused(Refusal::Unchecked(_)) | Action::Unreadable(_) => Stay::Unread,
            Action::Refused(why) => Stay::Other(why.to_string()),
            _ => self.missing(app),
        }
    }

    /// What became of `agreed`'s apps `going` when the run ended with an error: what the journal has
    /// of it, after batch `before`, then what Windows says. The engine is closed, and its place `kept`:
    /// another page that came in between would keep the journal from being read here.
    fn after_error(
        &self,
        agreed: &[Asked],
        going: &[usize],
        before: u64,
        kept: Place,
    ) -> Vec<Fate> {
        let again = (self.engine)(Some(kept)).map_err(Failure::from);
        let past = again.map(|engine| self.read(&engine)).unwrap_or_else(|e| {
            tracing::warn!("Debloat: the journal can't be read after the error: {e:?}");
            Vec::new()
        });
        let written = |app: &App| {
            let mut new = past.iter().filter(|p| p.at.0 > before);
            let found = new.find(|p| p.full_name == app.package.full_name)?;
            Some(match found.state {
                PastState::NotKnown | PastState::MaybeBack => Fate::NotKnown(found.at),
                PastState::Stayed => Fate::Stays(Stay::NotTried),
                _ => Fate::Removed(found.at),
            })
        };
        let apps = going.iter().map(|n| &agreed[*n].app);
        apps.map(|app| written(app).unwrap_or_else(|| self.after_all(app)))
            .collect()
    }

    /// Whether it is still there when the engine can say nothing more.
    fn after_all(&self, app: &App) -> Fate {
        let sys = (self.system)();
        let there = match sys.package(&package(app)) {
            Ok(None) => sys.has_app(&family(app)),
            Ok(Some(_)) => Ok(true),
            Err(e) => Err(e),
        };
        match there {
            Ok(false) => Fate::Unwritten,
            Ok(true) => Fate::Stays(Stay::NotTried),
            Err(e) => Fate::Stays(Stay::Other(e.to_string())),
        }
    }
}

/// The way back an app has now that isn't there: judged as before its removal, from what is known today.
fn way_back(sys: &impl System, info: &PackageInfo) -> Option<Back> {
    let family = info.family.as_deref().unwrap_or_default();
    let (name, by) = family.rsplit_once('_').unwrap_or_default();
    match info.back {
        _ if left_store(name, by).is_some() => Some(Back::Nowhere),
        Back::Here => matches!(sys.app_kept(family), Ok(true)).then_some(Back::Here),
        back => Some(back),
    }
}

/// What Windows says now of an app of the journal.
fn today(sys: &impl System, info: &PackageInfo) -> Today {
    match info.family.as_deref().map(|f| sys.has_app(f)) {
        Some(Ok(true)) => Today::There,
        Some(Ok(false)) => Today::Gone(way_back(sys, info)),
        Some(Err(_)) | None => Today::Unread,
    }
}

fn package(app: &App) -> PackageId {
    PackageId {
        kind: PackageKind::Store,
        id: app.package.full_name.clone(),
    }
}

/// An app's family name: the same in every version.
pub fn family(app: &App) -> String {
    format!("{}_{}", app.package.name, app.package.publisher_id)
}

/// The batch's title, for the list of changes.
const TITLE: &str = "Apps removed";

impl<S: System, F: Fn() -> S, O: Fn(Option<Place>) -> Result<Own<S>, door::Failure>>
    ByEngine<F, O>
{
    /// The removals in the open journal, the newest first.
    fn read(&self, engine: &Own<S>) -> Vec<Past> {
        let sys = (self.system)();
        let mut all: Vec<Past> = Vec::new();
        for batch in engine.batches() {
            for step in batch.steps.values() {
                let Change::RemovePackage { package } = &step.step.change else {
                    continue;
                };
                let State::Package(Some(info)) = &step.step.old else {
                    continue;
                };
                let state = match step.status {
                    Status::Done if step.looked => PastState::Gone,
                    Status::Done => PastState::Removed,
                    Status::Undone => PastState::Returned,
                    Status::Undoing => PastState::MaybeBack,
                    Status::Unknown(_) if step.undoing => PastState::MaybeBack,
                    Status::Unknown(_) | Status::Pending => PastState::NotKnown,
                    // Only one that wasn't known before: one left as it was has no step.
                    Status::Failed { .. } => PastState::Stayed,
                    // Of files only.
                    Status::Purging | Status::Purged => continue,
                };
                if package.kind == PackageKind::Store {
                    all.push(Past {
                        at: (batch.id, step.seq),
                        time: step.time,
                        full_name: package.id.clone(),
                        info: info.clone(),
                        state,
                        today: today(&sys, info),
                        cut: batch.end == Some(End::Interrupted),
                        refused: step.undo_failed,
                    });
                }
            }
        }
        all.sort_by_key(|p| std::cmp::Reverse(p.at));
        all
    }
}

impl<S: System, F: Fn() -> S, O: Fn(Option<Place>) -> Result<Own<S>, door::Failure>> Remover
    for ByEngine<F, O>
{
    fn look(&mut self) -> Result<Vec<Past>, Failure> {
        // Opening makes the journal's folder: a look alone doesn't.
        match self.dir.try_exists() {
            Ok(false) => return Ok(Vec::new()),
            Ok(true) => {}
            Err(e) => return Err(Failure::Other(e.to_string())),
        }
        Ok(self.read(&self.open()?))
    }

    fn ask(&mut self, apps: &[App]) -> Result<Vec<Asked>, Failure> {
        let engine = self.open()?;
        let changes = apps.iter().map(|a| Change::RemovePackage {
            package: package(a),
        });
        let preview = engine
            .preview(TITLE, changes.collect(), Exclusions::default())
            .map_err(door::Failure::from)?;
        let asked = apps.iter().zip(preview.items()).map(|(app, item)| {
            let goes = match (&item.action, &item.old) {
                _ if app.removable().is_err() => Err(Stay::Needed),
                (Action::Apply, State::Package(Some(info))) => Ok(Shown {
                    back: info.back,
                    old: item.old.clone(),
                }),
                (action, _) => Err(self.stays(app, action)),
            };
            Asked {
                app: app.clone(),
                goes,
            }
        });
        Ok(asked.collect())
    }

    fn remove(&mut self, agreed: &[Asked]) -> Result<Vec<Fate>, Failure> {
        let mut fates: Vec<Fate> = vec![Fate::Stays(Stay::NotTried); agreed.len()];
        let mut going: Vec<usize> = Vec::new();
        for (n, a) in agreed.iter().enumerate() {
            match &a.goes {
                Ok(_) => going.push(n),
                Err(why) => fates[n] = Fate::Stays(why.clone()),
            }
        }
        let mut engine = self.open()?;
        // The preview that runs has only apps that are still as they were shown: one that isn't is
        // left out, and the rest previewed anew.
        let preview = loop {
            let changes = going.iter().map(|n| Change::RemovePackage {
                package: package(&agreed[*n].app),
            });
            let preview = engine
                .preview(TITLE, changes.collect(), Exclusions::default())
                .map_err(door::Failure::from)?
                .made_by(BatchKind::Uninstall);
            let before = going.len();
            let mut items = preview.items().iter();
            going.retain(|n| {
                let shown = agreed[*n].goes.as_ref().ok();
                let item = items.next();
                let same = item.is_some_and(|i| {
                    i.action == Action::Apply && shown.is_some_and(|s| s.old == i.old)
                });
                if let Some(i) = item.filter(|_| !same) {
                    fates[*n] = Fate::Stays(self.stays(&agreed[*n].app, &i.action));
                }
                same
            });
            if going.len() == before {
                break preview;
            }
        };
        if going.is_empty() {
            return Ok(fates);
        }
        let before = engine.batches().map(|b| b.id).max().unwrap_or(0);
        let report = match engine.run(&preview, &RunProgress::new()) {
            Ok(report) => report,
            Err(e) => {
                tracing::warn!("Debloat: the removal of apps ended early: {e:?}");
                // Something may have gone before the journal failed.
                let kept = engine.close();
                let found = self.after_error(agreed, &going, before, kept);
                for (n, fate) in going.into_iter().zip(found) {
                    fates[n] = fate;
                }
                return Ok(fates);
            }
        };
        let batch = report.batch.unwrap_or_default();
        for (n, seq) in going.into_iter().zip(1u32..) {
            fates[n] = if report.done.contains(&seq) {
                Fate::Removed((batch, seq))
            } else if report.unknown.iter().any(|(s, _)| *s == seq) {
                Fate::NotKnown((batch, seq))
            } else {
                let left = report.left.iter().find(|(s, _)| *s == seq).map(|l| l.1);
                let why = report.skipped.iter().find(|(s, _)| *s == seq);
                Fate::Stays(match left {
                    Some(Left::Changed) => self.missing(&agreed[n].app),
                    Some(Left::Gone) => Stay::Gone,
                    Some(Left::InUse) => Stay::InUse,
                    Some(Left::Denied) => Stay::Denied,
                    Some(Left::Needed) => Stay::Needed,
                    _ => match why {
                        Some((_, why)) => Stay::Other(why.clone()),
                        None => Stay::NotTried,
                    },
                })
            };
        }
        Ok(fates)
    }

    fn put_back(&mut self, (batch, seq): At) -> Result<(), NotBack> {
        let mut engine = self.open().map_err(NotBack::Order)?;
        let step = engine.batches().find(|b| b.id == batch);
        let step = step.and_then(|b| b.steps.get(&seq));
        // What the journal has as put back, or as never removed, may be gone all the same.
        let there_once = |s: &Status| matches!(s, Status::Undone | Status::Failed { .. });
        let step = step.filter(|s| s.status == Status::Done || there_once(&s.status));
        if let Some(step) = step
            && let State::Package(Some(info)) = &step.step.old
        {
            match today(&(self.system)(), info) {
                // Installed by the person meanwhile: nothing to do, and nothing done here.
                Today::There => return Err(NotBack::There),
                // No way back is left: nothing is tried, nor written down.
                Today::Gone(None | Some(Back::Nowhere)) if there_once(&step.status) => {
                    return Err(NotBack::Failed);
                }
                // The engine says why it can't be looked at.
                Today::Gone(_) | Today::Unread => {}
            }
        }
        // Never by force: what is there by now stays.
        Ok(engine.undo_change(batch, seq, UndoOptions { force: false })?)
    }
}

/// Makes the one who carries out an order, on the order's own thread.
pub type Make = Arc<dyn Fn() -> Result<Box<dyn Remover>, Failure> + Send + Sync>;

/// The change engine on this account's own journal, by the one door: closed there as on the page.
#[cfg(all(windows, not(test)))]
pub fn this_pc() -> Make {
    Arc::new(|| {
        let told = |e: mcl_cleaners::NotProtected| Failure::Other(e.to_string());
        Ok(Box::new(ByEngine {
            system: crate::win32::changes::Win32System::new,
            engine: |kept| Ok(door::here(Act::RemoveApps, kept)?.0),
            dir: crate::own_places::person_changes_dir().map_err(told)?,
        }))
    })
}

/// Only Windows has these apps, and no test works on the real ones.
#[cfg(not(all(windows, not(test))))]
pub fn this_pc() -> Make {
    Arc::new(|| Err(Failure::Closed(closed().unwrap_or(Closed::NotYet))))
}

#[derive(Clone)]
pub enum Order {
    Look,
    Ask(Vec<App>),
    Remove(Vec<Asked>),
    PutBack(At),
}

/// What came of an order. After a change the journal is read again.
pub enum News {
    Looked(Result<Vec<Past>, Failure>),
    Asked(Result<Vec<Asked>, Failure>),
    Removed(
        Vec<Asked>,
        Result<Vec<Fate>, Failure>,
        Result<Vec<Past>, Failure>,
    ),
    PutBack(Result<(), NotBack>, Result<Vec<Past>, Failure>),
}

/// The page's orders, one at a time.
pub struct Worker {
    make: Make,
    /// What is under way, for the order that breaks.
    now: Option<(Broken, Receiver<News>)>,
}

/// What to say of an order whose thread broke.
type Broken = fn() -> News;

impl Worker {
    pub fn new(make: Make) -> Worker {
        Worker { make, now: None }
    }

    pub fn busy(&self) -> bool {
        self.now.is_some()
    }

    /// Starts `order`; false while another one is under way.
    pub fn start(&mut self, ctx: &egui::Context, order: Order) -> bool {
        if self.busy() {
            return false;
        }
        let broken: Broken = match &order {
            Order::Look => || News::Looked(Err(Failure::Broke)),
            Order::Ask(_) => || News::Asked(Err(Failure::Broke)),
            Order::Remove(_) => {
                || News::Removed(Vec::new(), Err(Failure::Broke), Err(Failure::Broke))
            }
            Order::PutBack(_) => || {
                let why = NotBack::Order(Failure::Broke);
                News::PutBack(Err(why), Err(Failure::Broke))
            },
        };
        let (tell, told) = channel();
        let (make, ctx) = (self.make.clone(), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("debloat-remove".into())
            .spawn(move || {
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                // One that breaks says nothing: its sender is dropped, and the window reads that.
                match crate::caught::catch(move || carry_out(&make, order)) {
                    Ok(news) => drop(tell.send(news)),
                    Err(_) => drop(tell),
                }
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("Debloat has no thread to work on: {e}");
        }
        self.now = Some((broken, told));
        true
    }

    /// What came of the order, once it is known. Never waits.
    pub fn news(&mut self) -> Option<News> {
        let (broken, told) = self.now.as_ref()?;
        let news = match told.try_recv() {
            Ok(news) => news,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => broken(),
        };
        self.now = None;
        Some(news)
    }
}

fn carry_out(make: &Make, order: Order) -> News {
    let mut by = match make() {
        Ok(by) => by,
        Err(e) => {
            return match order {
                Order::Look => News::Looked(Err(e)),
                Order::Ask(_) => News::Asked(Err(e)),
                Order::Remove(asked) => News::Removed(asked, Err(e.clone()), Err(e)),
                Order::PutBack(_) => News::PutBack(Err(NotBack::Order(e.clone())), Err(e)),
            };
        }
    };
    match order {
        Order::Look => News::Looked(by.look()),
        Order::Ask(apps) => News::Asked(by.ask(&apps)),
        Order::Remove(asked) => {
            let fates = by.remove(&asked);
            News::Removed(asked, fates, by.look())
        }
        Order::PutBack(at) => {
            let done = by.put_back(at);
            News::PutBack(done, by.look())
        }
    }
}

#[cfg(test)]
mod tests;
