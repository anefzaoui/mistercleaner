//! The one door to the change engine with the person's own rights (#18), for every act that changes
//! something of the account's own. Never in a Mister Cleaner with more rights than the account's
//! other programs: any of them can write this journal, and acting on it would lend them those rights.
//! What is the whole computer's is another process's work.
//!
//! - An [`Act`] has its own constant in `abilities.rs`, asked here each time it runs, and its own
//!   list of changes ([`Act::allows`]). A new act is one variant and its line in each `match`.
//! - [`closed`] says why an act can't start, for its button; [`Place::take`] asks nobody in while it
//!   is closed. Without a [`Place`] there is no engine.
//! - [`Own`] is the engine as one act has it: a change that isn't on the act's list is neither shown,
//!   made nor undone. The journal is in the person's own folder, so what it says isn't trusted either.
//! - One place in this process, for all acts together. [`finish`] stops whoever has it and waits.
//!
//! Beside the constant there is a way for test machines, in debug and `dev` builds only: asked for
//! by a variable of its own ([`asked`]), on a computer that says it is a Hyper-V machine.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, BatchReport, BatchView, Change, Config, Engine, EngineError, ErrorKind, Exclusions,
    JournalError, PackageKind, Preview, Recovery, RegRoot, RunProgress, Step, SysError, System,
    UndoError, UndoOptions,
};

/// What a page changes of the account's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Tools > Startup: an entry on or off.
    SwitchStartup,
    /// Registry: entries that lead nowhere.
    #[cfg_attr(not(test), expect(dead_code, reason = "Registry's fixing (#20)"))]
    FixRegistry,
    /// Debloat > Apps: this account's Store apps.
    RemoveApps,
}

/// Where a startup entry's switch is kept, in the account's own registry.
pub(super) const STARTUP_RECORDS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

impl Act {
    /// Whether Mister Cleaner does it for people: the act's constant.
    fn for_people(self) -> bool {
        match self {
            Act::SwitchStartup => crate::abilities::SWITCH_STARTUP,
            Act::FixRegistry => crate::abilities::FIX_REGISTRY,
            Act::RemoveApps => crate::abilities::REMOVE_APPS,
        }
    }

    /// What a test machine sets to `1` to try it. Not in a release, not even the name.
    #[cfg(any(debug_assertions, feature = "dev"))]
    fn variable(self) -> &'static str {
        match self {
            Act::SwitchStartup => "MCL_STARTUP_SWITCH",
            Act::FixRegistry => "MCL_REGISTRY_FIX",
            Act::RemoveApps => "MCL_APP_REMOVAL",
        }
    }

    /// Whether `change` is one of those this act makes.
    pub fn allows(self, change: &Change) -> bool {
        match self {
            Act::SwitchStartup => is_startup_record(change),
            Act::RemoveApps => is_store_app(change),
            // It brings its list with the page that needs it.
            Act::FixRegistry => false,
        }
    }
}

fn is_startup_record(change: &Change) -> bool {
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

fn is_store_app(change: &Change) -> bool {
    matches!(change, Change::RemovePackage { package } if package.kind == PackageKind::Store)
}

/// Why an act can't start here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// Its constant is off: it comes in a later version.
    NotYet,
    /// The same, in a build for trying it, and this is no test machine or nobody asked.
    NotHere,
    /// Mister Cleaner has more rights than the account's other programs, or that can't be told.
    Raised,
}

/// Why `act` can't start in this Mister Cleaner; none when it can.
pub fn closed(act: Act) -> Option<Closed> {
    #[cfg(windows)]
    let (machine, raised) = (crate::win32::in_a_virtual_machine, || {
        let raised = crate::win32::changes::Win32System::new().raised();
        raised.unwrap_or(true)
    });
    #[cfg(not(windows))]
    let (machine, raised) = (|| false, || true);
    let built = cfg!(all(windows, any(debug_assertions, feature = "dev")));
    let people = cfg!(windows) && act.for_people();
    closed_for(people, built, || asked(act), machine, raised)
}

/// `people`: the act's constant. Else only in a build for trying it (`built`), once `asked`, on a
/// test `machine`.
fn closed_for(
    people: bool,
    built: bool,
    asked: impl FnOnce() -> bool,
    machine: impl FnOnce() -> bool,
    raised: impl FnOnce() -> bool,
) -> Option<Closed> {
    if !people {
        if !built {
            return Some(Closed::NotYet);
        }
        if !asked() || !machine() {
            return Some(Closed::NotHere);
        }
    }
    raised().then_some(Closed::Raised)
}

#[cfg(any(debug_assertions, feature = "dev"))]
fn asked(act: Act) -> bool {
    std::env::var_os(act.variable()).is_some_and(|v| v == "1")
}

#[cfg(not(any(debug_assertions, feature = "dev")))]
fn asked(_: Act) -> bool {
    false
}

/// Why something wasn't started. Nothing was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another page is at work in this Mister Cleaner.
    Busy,
    /// The act can't start here.
    Closed(Closed),
    /// A change that isn't on the act's list.
    NotAllowed,
    /// There is no thread for it, or the session has ended.
    NoThread,
}

/// Why the engine didn't open, or an order wasn't carried out: each needs something else of the
/// person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Refused(Refused),
    /// Another Mister Cleaner has the journal open, or another program (a virus scanner, a backup) has
    /// its folder in use: try again later.
    InUse,
    /// The folder can be written by other accounts: not used.
    Insecure(String),
    /// Lines of the journal are damaged: the person decides what to do with it.
    Damaged(String),
    /// Started as administrator: a normal start can do this.
    Raised,
    Other(String),
}

impl From<Refused> for Failure {
    fn from(r: Refused) -> Failure {
        Failure::Refused(r)
    }
}

impl From<EngineError> for Failure {
    fn from(e: EngineError) -> Failure {
        let words = e.to_string();
        match e {
            EngineError::Raised => Failure::Raised,
            EngineError::Insecure(_) => Failure::Insecure(words),
            EngineError::InUse(_) | EngineError::Journal(JournalError::Busy) => Failure::InUse,
            EngineError::Journal(JournalError::Corrupt { .. }) => Failure::Damaged(words),
            _ => Failure::Other(words),
        }
    }
}

/// Whoever has the place: how to stop its run, and how to end it.
pub(super) struct Open {
    progress: Option<Arc<RunProgress>>,
    end: Box<dyn Fn() + Send>,
}

/// The place there is in this process.
pub(super) struct One {
    open: Mutex<Option<Open>>,
    ended: Condvar,
}

impl One {
    pub(super) const fn new() -> One {
        One {
            open: Mutex::new(None),
            ended: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(super) static ONE: One = One::new();

/// An act's leave to open the engine. Given back when it is dropped, by a panic too.
pub struct Place {
    act: Act,
    one: &'static One,
}

impl Place {
    /// `why`: what [`closed`] says of `act`. `end` is called as Mister Cleaner ends, perhaps more
    /// than once: it ends one that has nothing to do.
    pub(super) fn take(
        act: Act,
        why: Option<Closed>,
        one: &'static One,
        end: impl Fn() + Send + 'static,
    ) -> Result<Place, Refused> {
        if let Some(why) = why {
            return Err(Refused::Closed(why));
        }
        let mut open = one.lock();
        if open.is_some() {
            return Err(Refused::Busy);
        }
        *open = Some(Open {
            progress: None,
            end: Box::new(end),
        });
        Ok(Place { act, one })
    }

    /// Itself, which was taken for `act`.
    fn of(self, act: Act) -> Place {
        debug_assert_eq!(self.act, act, "the place of another act");
        self
    }

    /// The run that is to be stopped as Mister Cleaner ends.
    fn at_work(&self, progress: &Arc<RunProgress>) {
        if let Some(open) = &mut *self.one.lock() {
            open.progress = Some(progress.clone());
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *self.one.lock() = None;
        self.one.ended.notify_all();
    }
}

/// Whether nobody has the place now: for a page that waits for it. Taking it still asks.
pub fn free() -> bool {
    free_one(&ONE)
}

fn free_one(one: &One) -> bool {
    one.lock().is_none()
}

/// As Mister Cleaner ends: asks a run to stop after the change it is at, and waits for the end of
/// whoever has the place, at most `limit`. What is cut anyway is settled when the engine opens next.
/// True when nothing is left running.
pub fn finish(limit: Duration) -> bool {
    finish_one(&ONE, limit)
}

pub(super) fn finish_one(one: &One, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let mut open = one.lock();
    loop {
        let Some(at) = &*open else {
            return true;
        };
        // An undo can't be stopped: it is waited for. One that has no order ends at once.
        if let Some(progress) = &at.progress {
            progress.stop();
        }
        (at.end)();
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

/// The engine as one act has it.
pub struct Own<S: System> {
    // Closed, its journal with it, before the place is free.
    engine: Engine<S>,
    place: Place,
}

impl<S: System> Own<S> {
    pub(super) fn open(
        place: Place,
        system: S,
        config: Config,
    ) -> Result<(Own<S>, Recovery), EngineError> {
        let (engine, recovery) = Engine::open(system, config)?;
        Ok((Own { engine, place }, recovery))
    }

    /// Closes the engine and keeps the place: whoever opens it again with it finds what this one left,
    /// and nobody comes in between.
    pub fn close(self) -> Place {
        self.place
    }

    /// Whether every change of `batch` is one of this act's.
    fn ours(&self, batch: &BatchView) -> bool {
        let all = batch.steps.values();
        all.into_iter()
            .all(|s| self.place.act.allows(&s.step.change))
    }

    /// This act's batches: another's, or one that holds another's change, isn't among them.
    pub fn batches(&self) -> impl Iterator<Item = &BatchView> {
        self.engine.batches().filter(|b| self.ours(b))
    }

    pub fn batch(&self, id: u64) -> Option<&BatchView> {
        self.engine.batch(id).filter(|b| self.ours(b))
    }

    /// What `changes` would do. Nothing is changed.
    pub fn preview(
        &self,
        title: &str,
        changes: Vec<Change>,
        exclusions: Exclusions,
    ) -> Result<Preview, Refused> {
        if !changes.iter().all(|c| self.place.act.allows(c)) {
            return Err(Refused::NotAllowed);
        }
        Ok(self.engine.preview_excluding(title, changes, exclusions))
    }

    /// Whether what `step` is about is, to the byte, as the step makes it or as it was before, by
    /// the engine's own reading. Else why not: something else changed it, or it can't be read.
    pub(super) fn untouched(&self, step: &Step) -> Result<(), UndoError> {
        let now = self.engine.preview("", vec![step.change.clone()]);
        match now.items().first() {
            Some(i) if i.action == Action::AlreadyDone => Ok(()),
            Some(i) if i.action == Action::Apply && i.old == step.old => Ok(()),
            Some(i) if i.action == Action::Apply => Err(UndoError::Drifted(
                "it isn't as Mister Cleaner wrote it".into(),
            )),
            _ => Err(UndoError::System(SysError::new(
                ErrorKind::Other,
                "what is there now can't be read",
            ))),
        }
    }

    /// Makes exactly what `preview` says. [`RunProgress::stop`] ends it after the change it is at.
    pub fn run(
        &mut self,
        preview: &Preview,
        progress: &Arc<RunProgress>,
    ) -> Result<BatchReport, Failure> {
        let mut items = preview.items().iter();
        if !items.all(|i| self.place.act.allows(&i.change)) {
            return Err(Refused::NotAllowed.into());
        }
        self.place.at_work(progress);
        // The person's side makes no restore point, so this is never asked.
        let mut ask = |_: &SysError| false;
        Ok(self.engine.run_with_progress(preview, &mut ask, progress)?)
    }

    pub fn undo_change(
        &mut self,
        batch: u64,
        seq: u32,
        options: UndoOptions,
    ) -> Result<(), UndoError> {
        if self.batch(batch).is_none() {
            tracing::warn!(batch, "own changes: not undone: not one of this act's");
            return Err(UndoError::NoSuchChange);
        }
        self.engine.undo_change(batch, seq, options)
    }
}

/// What Registry's fixing needs besides.
#[cfg_attr(not(test), expect(dead_code, reason = "its page (#20)"))]
impl<S: System> Own<S> {
    /// All of `batch`, the last first; nothing when it isn't one of this act's.
    pub fn undo_batch(&mut self, batch: u64, options: UndoOptions) -> mcl_changes::UndoReport {
        if self.batch(batch).is_none() {
            tracing::warn!(batch, "own changes: not undone: not one of this act's");
            return mcl_changes::UndoReport::default();
        }
        self.engine.undo_batch(batch, options)
    }

    /// Where the copies are that an undo needs, to compare with.
    #[expect(dead_code, reason = "its page (#20)")]
    pub fn holding_dir(&self) -> &std::path::Path {
        self.engine.holding_dir()
    }
}

/// This account's own journal, and the Windows it is about.
#[cfg(all(windows, not(test)))]
pub(super) fn this_accounts() -> Result<(crate::win32::changes::Win32System, Config), Failure> {
    let told = |e: mcl_cleaners::NotProtected| {
        tracing::warn!("own changes: no place for the journal: {e:?}");
        Failure::Other("Windows didn't say where this account's folders are".into())
    };
    let config = Config {
        side: mcl_changes::Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: crate::own_places::person_changes_dir().map_err(told)?,
        protected_paths: crate::own_places::own_places()
            .map_err(told)?
            .paths()
            .to_vec(),
        protected_keys: Vec::new(),
    };
    Ok((crate::win32::changes::Win32System::new(), config))
}

/// For an act with a thread of its own: the engine, open until it is dropped, and what a crash had
/// cut. Refused while the act is closed or another page is at work. `kept`: the place of the engine
/// that was open before ([`Own::close`]); it is that act's own, so its act counts, and `act` has to be
/// the same. Never on the window's thread.
#[cfg(all(windows, not(test)))]
pub fn here(
    act: Act,
    kept: Option<Place>,
) -> Result<(Own<crate::win32::changes::Win32System>, Recovery), Failure> {
    let place = match kept {
        Some(place) => place.of(act),
        None => Place::take(act, closed(act), &ONE, || {})?,
    };
    let (system, config) = this_accounts()?;
    Ok(Own::open(place, system, config)?)
}

/// For tests: [`here`] over a made-up Windows, its journal in `dir`.
#[cfg(test)]
pub fn tried(
    act: Act,
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
) -> (Own<mcl_changes::fake::FakeSystem>, Recovery) {
    try_there(act, dir, system).expect("the engine opens")
}

/// For tests: [`tried`], and why the engine didn't open.
#[cfg(test)]
pub fn try_there(
    act: Act,
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
) -> Result<(Own<mcl_changes::fake::FakeSystem>, Recovery), Failure> {
    opened(act, dir, system, Box::leak(Box::new(One::new())), None)
}

#[cfg(test)]
fn opened(
    act: Act,
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
    one: &'static One,
    kept: Option<Place>,
) -> Result<(Own<mcl_changes::fake::FakeSystem>, Recovery), Failure> {
    let place = match kept {
        Some(place) => place.of(act),
        None => Place::take(act, None, one, || {})?,
    };
    Ok(Own::open(place, system, made_up_config(dir))?)
}

/// For tests: [`here`] over a made-up Windows, its journal in `dir`. All of a `dir` share one place,
/// the sessions of [`super::made_up`] too, as the app's pages do.
#[cfg(test)]
pub fn try_here(
    act: Act,
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
    kept: Option<Place>,
) -> Result<Own<mcl_changes::fake::FakeSystem>, Failure> {
    Ok(opened(act, dir, system, super::place_of(dir), kept)?.0)
}

/// For tests: [`free`], of the place all over `dir` share.
#[cfg(test)]
pub fn free_there(dir: &std::path::Path) -> bool {
    free_one(super::place_of(dir))
}

#[cfg(test)]
pub(super) fn made_up_config(dir: &std::path::Path) -> Config {
    Config {
        side: mcl_changes::Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: dir.join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
