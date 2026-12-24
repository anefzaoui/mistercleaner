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

use std::collections::HashSet;
use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, Ask, BatchKind, BatchReport, BatchView, Change, Config, Engine, EngineError, ErrorKind,
    Exclusions, JournalError, Preview, PurgeReport, Recovery, RegRoot, RunProgress, Step, SysError,
    System, UndoError, UndoOptions, UndoReport,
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
    #[cfg_attr(not(test), expect(dead_code, reason = "removing apps (#30)"))]
    RemoveApps,
    /// Custom Clean: the person's own files and registry entries, kept so that they can come back.
    Clean,
    /// Deleting for good what cleans keep. It changes nothing else, and undoes nothing.
    DeleteCleans,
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
            Act::Clean => crate::abilities::CLEAN,
            Act::DeleteCleans => {
                crate::abilities::CLEAN && crate::cleaning::clean::DELETING_FOR_GOOD
            }
        }
    }

    /// What a test machine sets to `1` to try it. Not in a release, not even the name.
    #[cfg(any(debug_assertions, feature = "dev"))]
    fn variable(self) -> &'static str {
        match self {
            Act::SwitchStartup => "MCL_STARTUP_SWITCH",
            Act::FixRegistry => "MCL_REGISTRY_FIX",
            Act::RemoveApps => "MCL_APP_REMOVAL",
            Act::Clean => "MCL_RUN_CLEANER",
            Act::DeleteCleans => "MCL_DELETE_CLEANS",
        }
    }

    /// Whether `change` is one of those this act makes.
    pub fn allows(self, change: &Change) -> bool {
        match self {
            Act::SwitchStartup => is_startup_record(change),
            Act::Clean => is_cleaning(change),
            Act::DeleteCleans => false,
            // Each brings its list with the page that needs it.
            Act::FixRegistry | Act::RemoveApps => false,
        }
    }

    /// Whether `batch` is this act's: made as its kind, each change on its list.
    fn owns(self, batch: &BatchView) -> bool {
        // What cleans keep is what they may take.
        let act = match self {
            Act::DeleteCleans => Act::Clean,
            act => act,
        };
        let mut steps = batch.steps.values();
        (batch.kind == BatchKind::Clean) == (act == Act::Clean)
            && steps.all(|s| act.allows(&s.step.change))
    }
}

/// A file or an emptied folder in the folder its item names, or an entry of the person's own registry.
/// Where the person's folders are is the engine's to check ([`mcl_changes::Side::Person`]).
fn is_cleaning(change: &Change) -> bool {
    match change {
        Change::Clean { .. } | Change::RemoveEmptyFolder { root: Some(_), .. } => true,
        Change::DeleteValue { key, .. } | Change::DeleteKey { key } => {
            key.root == RegRoot::CurrentUser
        }
        _ => false,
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
    /// Mister Cleaner is ending: nothing new is begun ([`finish`]).
    Ending,
}

/// Why the engine didn't open, or an order wasn't carried out: each needs something else of the
/// person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Refused(Refused),
    /// Another Mister Cleaner has the journal open: try again later.
    InUse,
    /// The folder can be written by other accounts: not used.
    Insecure(String),
    /// Lines of the journal are damaged: the person decides what to do with it.
    Damaged(String),
    /// Started as administrator: a normal start can do this.
    Raised,
    /// Another program has something in the engine's folder open: try again in a moment.
    FolderInUse(String),
    /// The journal's drive is full.
    Full(String),
    /// Other batches took the places for kept files since the preview.
    NoPlaces(String),
    /// The journal can't be written, on a drive that has room.
    Unwritten(String),
    /// A newer Mister Cleaner wrote the journal.
    Newer(String),
    Other(String),
}

impl From<Refused> for Failure {
    fn from(r: Refused) -> Failure {
        Failure::Refused(r)
    }
}

impl From<EngineError> for Failure {
    fn from(e: EngineError) -> Failure {
        Failure::of(&e)
    }
}

impl Failure {
    fn of(e: &EngineError) -> Failure {
        let words = e.to_string();
        match e {
            EngineError::Raised => Failure::Raised,
            EngineError::Insecure(_) => Failure::Insecure(words),
            EngineError::InUse(_) => Failure::FolderInUse(words),
            EngineError::NoRoom => Failure::NoPlaces(words),
            EngineError::Full
            | EngineError::NotWritten { full: true, .. }
            | EngineError::NotAllDeleted { full: true, .. } => Failure::Full(words),
            EngineError::NotWritten { .. }
            | EngineError::NotAllDeleted { .. }
            // Each order opens the engine anew, so this isn't left from an earlier one.
            | EngineError::Poisoned
            | EngineError::Journal(JournalError::Io(_)) => Failure::Unwritten(words),
            EngineError::Journal(JournalError::Busy) => Failure::InUse,
            EngineError::Journal(JournalError::Corrupt { .. }) => Failure::Damaged(words),
            EngineError::Journal(JournalError::NewerFormat(_)) => Failure::Newer(words),
            EngineError::Journal(JournalError::OldFormat(_)) | EngineError::System(_) => {
                Failure::Other(words)
            }
        }
    }
}

/// A run or a deletion for good that ended with an error.
#[derive(Debug)]
pub struct Cut<R> {
    pub why: Failure,
    /// What it did until then, when it did something.
    pub done: Option<Box<R>>,
}

impl<R> Cut<R> {
    fn before(why: impl Into<Failure>) -> Cut<R> {
        Cut {
            why: why.into(),
            done: None,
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
    /// Nobody gets the place any more. Written and read only while `open` is held.
    ending: AtomicBool,
}

impl One {
    pub(super) const fn new() -> One {
        One {
            open: Mutex::new(None),
            ended: Condvar::new(),
            ending: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Open>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(super) static ONE: One = One::new();

/// An act's leave to open the engine. Given back when it is dropped, by a panic too.
pub(super) struct Place {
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
        // An order that was given before the end, and is only taken up now, would be cut in the middle.
        if one.ending.load(Ordering::Relaxed) {
            return Err(Refused::Ending);
        }
        if open.is_some() {
            return Err(Refused::Busy);
        }
        *open = Some(Open {
            progress: None,
            end: Box::new(end),
        });
        Ok(Place { act, one })
    }

    /// The run that is to be stopped as Mister Cleaner ends; at once, when it is ending already.
    fn at_work(&self, progress: &Arc<RunProgress>) {
        if let Some(open) = &mut *self.one.lock() {
            if self.one.ending.load(Ordering::Relaxed) {
                progress.stop();
            }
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

/// As Mister Cleaner ends: asks a run to stop after the change it is at, and waits for the end of
/// whoever has the place, at most `limit`. What is cut anyway is settled when the engine opens next.
/// Nobody gets the place from then on. True when nothing is left running.
pub fn finish(limit: Duration) -> bool {
    finish_one(&ONE, limit)
}

pub(super) fn finish_one(one: &One, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    let mut open = one.lock();
    one.ending.store(true, Ordering::Relaxed);
    loop {
        let Some(at) = &*open else {
            return true;
        };
        // A clean, its undo and a deletion stop after the change they are at; what has no progress of
        // its own (a startup entry's undo) is waited for. One that has no order ends at once.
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

    /// Whether every change of `batch` is one of this act's.
    fn ours(&self, batch: &BatchView) -> bool {
        self.place.act.owns(batch)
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
        // The person's side makes no restore point, so this is never asked.
        let mut ask = |_: &SysError| false;
        self.run_asking(preview, &mut ask, progress)
            .map_err(|cut| cut.why)
    }

    /// [`Own::run`], with someone to ask right before a set moves ([`Ask::before_set`]).
    pub fn run_asking(
        &mut self,
        preview: &Preview,
        ask: &mut dyn Ask,
        progress: &Arc<RunProgress>,
    ) -> Result<BatchReport, Cut<BatchReport>> {
        let act = self.place.act;
        let mut items = preview.items().iter();
        // Marked as something else, no undo and no list of this act would ever find it again.
        let marked = (preview.kind() == BatchKind::Clean) == (act == Act::Clean);
        if !marked || !items.all(|i| act.allows(&i.change)) {
            return Err(Cut::before(Refused::NotAllowed));
        }
        self.place.at_work(progress);
        let ran = self.engine.run_with_progress(preview, ask, progress);
        ran.map_err(|e| Cut {
            why: Failure::of(&e),
            done: match e {
                EngineError::NotWritten { report, .. } => Some(report),
                _ => None,
            },
        })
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

/// What cleaning needs besides (#19).
impl<S: System> Own<S> {
    /// [`Own::preview`], counted. None when it was stopped.
    pub fn preview_counted(
        &self,
        title: &str,
        changes: Vec<Change>,
        exclusions: Exclusions,
        progress: &Arc<RunProgress>,
    ) -> Result<Option<Preview>, Refused> {
        if !changes.iter().all(|c| self.place.act.allows(c)) {
            return Err(Refused::NotAllowed);
        }
        self.place.at_work(progress);
        Ok(self
            .engine
            .preview_counted(title, changes, exclusions, progress))
    }

    /// All of `batch` that stands, the last first, never over something newer; nothing when it isn't one
    /// of this act's.
    pub fn undo_counted(&mut self, batch: u64, progress: &Arc<RunProgress>) -> UndoReport {
        if self.place.act == Act::DeleteCleans || self.batch(batch).is_none() {
            tracing::warn!(batch, "own changes: not undone: not one of this act's");
            return UndoReport {
                failed: vec![(batch, 0, UndoError::NoSuchChange)],
                ..UndoReport::default()
            };
        }
        self.place.at_work(progress);
        let options = UndoOptions { force: false };
        self.engine.undo_batch_counted(batch, options, progress)
    }

    /// Deletes for good what a clean keeps: for [`Act::DeleteCleans`] alone, and of cleans alone.
    pub fn delete_for_good(
        &mut self,
        batch: u64,
        progress: &Arc<RunProgress>,
    ) -> Result<PurgeReport, Cut<PurgeReport>> {
        if self.place.act != Act::DeleteCleans || self.batch(batch).is_none() {
            tracing::warn!(batch, "own changes: not deleted: not a clean");
            return Err(Cut::before(Refused::NotAllowed));
        }
        self.place.at_work(progress);
        let deleted = self.engine.purge_batch_counted(batch, progress);
        deleted.map_err(|e| Cut {
            why: Failure::of(&e),
            done: match e {
                EngineError::NotAllDeleted { report, .. } => Some(report),
                _ => None,
            },
        })
    }

    /// How many files and folders can still be kept, and how many places are taken.
    pub fn places(&self) -> (usize, usize) {
        (self.engine.room(), self.engine.held_files())
    }

    /// Takes the batches with nothing left to do out of the journal. One that can't be taken out now
    /// is at the next time: whatever was done stands.
    pub fn tidy(&mut self) {
        if let Err(e) = self.engine.compact() {
            let why = Failure::of(&e);
            tracing::warn!("own changes: the journal isn't tidied: {why:?}");
        }
    }

    /// The names of what is really kept for `batch`, as [`mcl_changes::Step::holding`] has them after
    /// the folder's; none when that can't be told.
    pub fn kept_names(&self, batch: u64) -> Option<HashSet<OsString>> {
        let folder = self.engine.holding_dir().join(format!("b{batch}"));
        match std::fs::read_dir(folder) {
            Ok(all) => all.map(|e| e.ok().map(|e| e.file_name())).collect(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(HashSet::new()),
            Err(_) => None,
        }
    }
}

/// What Registry's fixing and removing apps need besides.
#[cfg_attr(not(test), expect(dead_code, reason = "their pages (#20, #30)"))]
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
    #[expect(dead_code, reason = "their pages (#20, #30)")]
    pub fn holding_dir(&self) -> &std::path::Path {
        self.engine.holding_dir()
    }
}

/// This account's own journal, and the Windows it is about.
#[cfg(all(windows, not(test)))]
pub(super) fn this_accounts() -> Result<(crate::win32::changes::Win32System, Config), Failure> {
    this_accounts_in(mcl_changes::Side::Person {
        places: Vec::new(),
        personal: Vec::new(),
    })
}

/// [`this_accounts`], for an act that changes something in folders too.
#[cfg(all(windows, not(test)))]
fn this_accounts_in(
    side: mcl_changes::Side,
) -> Result<(crate::win32::changes::Win32System, Config), Failure> {
    let told = |e: mcl_cleaners::NotProtected| {
        tracing::warn!("own changes: no place for the journal: {e:?}");
        Failure::Other("Windows didn't say where this account's folders are".into())
    };
    let config = Config {
        side,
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
/// cut. Refused while the act is closed or another page is at work. Never on the window's thread.
#[cfg(all(windows, not(test)))]
#[expect(dead_code, reason = "Registry's fixing (#20) and removing apps (#30)")]
pub fn here(act: Act) -> Result<(Own<crate::win32::changes::Win32System>, Recovery), Failure> {
    here_in(act, Vec::new(), Vec::new(), &[])
}

/// [`here`], for an act that takes files from `places`, never from the `personal` folders in them nor
/// from Mister Cleaner's `own` ones, whatever else is known of those.
#[cfg(all(windows, not(test)))]
pub fn here_in(
    act: Act,
    places: Vec<std::path::PathBuf>,
    personal: Vec<std::path::PathBuf>,
    own: &[std::path::PathBuf],
) -> Result<(Own<crate::win32::changes::Win32System>, Recovery), Failure> {
    let place = Place::take(act, closed(act), &ONE, || {})?;
    let (system, mut config) = this_accounts_in(mcl_changes::Side::Person { places, personal })?;
    config.protected_paths.extend_from_slice(own);
    Ok(Own::open(place, system, config)?)
}

/// For tests: [`here`] over a made-up Windows, its journal in `dir`.
#[cfg(test)]
pub fn tried(
    act: Act,
    dir: &std::path::Path,
    system: mcl_changes::fake::FakeSystem,
) -> (Own<mcl_changes::fake::FakeSystem>, Recovery) {
    tried_in(act, system, made_up_config(dir)).expect("the engine opens")
}

/// For tests: [`here_in`] over `system`, with `config`.
#[cfg(test)]
pub fn tried_in<S: System>(
    act: Act,
    system: S,
    config: Config,
) -> Result<(Own<S>, Recovery), Failure> {
    let one = Box::leak(Box::new(One::new()));
    let place = Place::take(act, None, one, || {}).expect("a place of its own");
    Ok(Own::open(place, system, config)?)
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
