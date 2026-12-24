//! Mister Cleaner's settings on disk: one JSON file in the data folder (`settings.json`), as
//! Mister Download Manager keeps its own (its `store.rs`), and the first [`Settings`].
//!
//! - **Written atomically** (craft-atomic): a new file is written and flushed beside the old one,
//!   then renamed over it, so a crash or a power cut mid-write leaves the last good file.
//! - **Backups:** `settings.json.bak` is the file before the last save; `.1.bak` and `.2.bak` are
//!   older, rotated at most every [`GENERATION_EVERY`] and only when the file changed. Loading
//!   takes the newest that reads.
//! - **A damaged file is set aside**, never overwritten: renamed `settings.json.corrupt-<unix
//!   time>.bak` (a damaged backup `….corrupt-<unix time>.gen<n>.bak`), and the newest good backup,
//!   else the defaults, used. A file that is there but can't be read (no access, a lock) is never
//!   saved over: the store says so and refuses to write.
//! - **Versions:** each file says its format (`version`); an older one is brought up to date by
//!   [`Document::migrate`] as it is read, and a newer one's number is kept.
//! - **A file that isn't damaged but doesn't fit** (a newer version's, or one a migration left in
//!   a wrong shape) stays as it is, with its backups: the keys that fit are used, the store is
//!   read-only for the run, and the report says why ([`Source::Partly`], [`Unfit::notice`]).
//!   Changing a key's type or meaning is what makes such a file: the rule is on [`Settings`].
//! - **Unknown keys are kept** ([`Settings::extra`]): a newer Mister Cleaner's settings survive a
//!   save by an older one.
//! - **Writes happen on a thread of their own**, settled and coalesced: the Options pages apply
//!   every change at once, so a change hands the new content over and returns; the thread writes
//!   the newest once changes have settled ([`Timing`]). The bytes last written are kept in memory,
//!   so the file isn't read again before it is replaced.
//!
//! The store takes the data folder as a parameter (`mcl-ipc` finds it). **One store per file
//! is assumed**, in all of Mister Cleaner's processes together: each store keeps its own last bytes
//! and never looks whether another one wrote the file since, so with two the last save wins and the
//! other's changes are lost. Nothing here checks it. Single instance is what holds it
//! ([#7](https://github.com/anefzaoui/mistercleaner/issues/7)): only the running copy opens the
//! store, never a second launch or a helper process, and a copy that runs without single instance
//! must not save.
//!
//! The staging files a killed write leaves (`.settings.json.<pid>-<n>.craft_tmp`) are swept by the
//! app at start, and its own files kept from every cleaner
//! ([#48](https://github.com/anefzaoui/mistercleaner/issues/48)).

pub mod carry;
mod file;
mod mark;
mod saver;
mod settings;
#[cfg(test)]
mod tests;

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub use file::GENERATION_EVERY;
pub use settings::{MOST_TICKS, NoTicks, Settings};

/// A JSON object, as a file holds it before it is read into its type.
pub type Object = serde_json::Map<String, serde_json::Value>;

/// What a [`Store`] keeps: a type saved as one JSON object, with a `version` key.
pub trait Document:
    Serialize + DeserializeOwned + Default + Clone + PartialEq + Send + 'static
{
    /// The file's name in the data folder (`settings.json`).
    const FILE: &'static str;
    /// The format this version writes. A file that says less is brought up to date by
    /// [`Document::migrate`]; one that says more (a newer Mister Cleaner's) keeps its number.
    const VERSION: u32;
    /// Keys that nobody sets on purpose: when only these are lost, no start says so.
    const UNSAID: &'static [&'static str] = &[];

    /// Bring the object of a file written in format `from` (lower than [`Document::VERSION`]; 0
    /// when the file says none) up to date, before it is read into the type: fill a new key
    /// from an old one, replace an old default nobody chose. Never change a key's type or meaning
    /// in place ([`Settings`] says why): an older version may read the file again. Keys it leaves
    /// alone are read as they are; one the type doesn't know is kept as it came (the type's
    /// `extra`).
    fn migrate(json: &mut Object, from: u32) {
        let _ = (json, from);
    }
}

/// When the writer thread writes: once changes have stopped for `settle`, and at the latest
/// `longest` after the first change not yet written (a slider dragged for a minute is still
/// saved as it goes). [`Store::flush`] writes at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub settle: Duration,
    pub longest: Duration,
}

impl Default for Timing {
    /// Half a second of quiet, two seconds at the most.
    fn default() -> Self {
        Timing {
            settle: Duration::from_millis(500),
            longest: Duration::from_secs(2),
        }
    }
}

/// Where the values a store started with came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Its own file.
    File,
    /// A backup (`.bak`, `.1.bak` or `.2.bak`), because the file was missing, damaged or
    /// couldn't be read.
    Backup(PathBuf),
    /// The keys that could be read of a file (its own, or a backup in its place) that isn't
    /// damaged but doesn't fit this version as a whole; the others have their defaults. The store
    /// is read-only then: the file and its backups stay as they are.
    Partly { path: PathBuf, why: Unfit },
    /// The defaults: no file nor backup that reads.
    Defaults,
}

impl Source {
    /// Whether the values are an earlier copy's, not those of the file at `path` itself: what was
    /// changed since is not in them.
    pub fn is_earlier(&self, path: &Path) -> bool {
        match self {
            Source::File | Source::Defaults => false,
            Source::Backup(_) => true,
            Source::Partly { path: from, .. } => from != path,
        }
    }
}

/// Why a file that isn't damaged doesn't fit ([`Source::Partly`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// A newer Mister Cleaner wrote it.
    Newer,
    /// An older one wrote it, and [`Document::migrate`] left it in a shape that doesn't fit.
    Migration,
    /// It has no version number, which every file Mister Cleaner writes has: it was edited by
    /// hand, or another program wrote it.
    Unversioned,
}

impl Unfit {
    /// What the person is told about the settings at `path`, in plain words: whose they are, that
    /// nothing in them is lost, that changes aren't kept, and what to do. The log says it at
    /// start; the window shows it where it shows the data folder's note.
    pub fn notice(self, path: &Path) -> String {
        let (whose, what_next) = match self {
            Unfit::Newer => (
                "were saved by a newer version of Mister Cleaner, and this version can't read all \
                 of them",
                "To have them all back, and to change them, install the newer version again.",
            ),
            Unfit::Migration => (
                "were saved by an older version of Mister Cleaner, and this version couldn't take \
                 all of them over",
                "To have them all back, and to change them, install the older version again, or a \
                 newer one that corrects this.",
            ),
            Unfit::Unversioned => (
                "have no version number, as if they had been edited by hand, and this version can't \
                 read all of them",
                "To have them all back, and to change them, correct the file.",
            ),
        };
        format!(
            "The settings in {} {whose}. This version uses the ones it can read and leaves the file as it \
             is, so nothing in it is lost, but changes to the settings aren't kept for now. \
             {what_next}",
            path.display()
        )
    }
}

/// How a store's file was found at start, for the app to tell the user what went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadReport {
    pub source: Source,
    /// Copies that didn't read and were set aside (renamed, or copied when held open), the file's
    /// and its backups'. They are never written over.
    pub set_aside: Vec<PathBuf>,
    /// The file is there but couldn't be read, was damaged and couldn't be set aside, or doesn't
    /// fit this version ([`Source::Partly`]); or a backup was needed and one couldn't be read. It
    /// is never saved over, so nothing changed in this run is kept, unless the person starts anew
    /// ([`Store::start_fresh`]).
    pub read_only: bool,
    /// Neither the file nor any backup or damaged copy was there: a first start.
    pub first_start: bool,
    /// The file is this version's and whole, but Windows has it marked read-only (then
    /// [`LoadReport::read_only`] too).
    pub marked_read_only: bool,
    /// The file is missing, and this is what a new start ([`Store::start_fresh`]) renamed it to:
    /// that start was cut short, or couldn't be undone.
    pub renamed: Option<PathBuf>,
    /// The last run ended before its last change was saved, or couldn't save it: said at each start
    /// until it was seen ([`Store::loss_seen`]) or something is saved.
    pub unsaved: bool,
}

impl LoadReport {
    /// What the person is told about the file at `path` as it was found, in plain words: read
    /// only in part, not saved in this run, damaged and set aside, or without the last run's last
    /// change. `None` when all is well.
    pub fn notice(&self, path: &Path) -> Option<String> {
        let used = match self.source {
            Source::Backup(_) => "An earlier copy of them is used",
            _ => "The defaults are used",
        };
        let mut said = Vec::new();
        if let Some(first) = self.set_aside.first() {
            let more = match self.set_aside.len() - 1 {
                0 => String::new(),
                n => format!(" ({n} more beside it)"),
            };
            let used = match self.source {
                Source::Partly { .. } => String::new(),
                _ => format!(" {used}."),
            };
            said.push(format!(
                "Mister Cleaner's settings file, or a copy of it, was damaged and couldn't be \
                 used.{used} The damaged one is kept as {}{more}.",
                first.display()
            ));
        }
        match &self.source {
            Source::Partly { path, why } => said.push(why.notice(path)),
            _ if self.marked_read_only => said.push(format!(
                "The settings file {} is marked read-only in Windows, so changes to the settings \
                 aren't kept for now. To keep them, clear Read-only in the file's properties, then \
                 start Mister Cleaner again.",
                path.display()
            )),
            _ if self.read_only => said.push(format!(
                "The settings in {}, or an earlier copy of them, couldn't be read: another \
                 program may have the file open. {used} and the files stay as they are, but \
                 changes to the settings aren't kept for now. To try again, close Mister Cleaner \
                 and start it again.",
                path.display()
            )),
            _ => {}
        }
        if let Some(old) = &self.renamed {
            let used = match self.source {
                Source::Partly { .. } => String::new(),
                _ => format!(" {used}."),
            };
            said.push(format!(
                "Mister Cleaner's settings file is missing: starting with new settings may have \
                 been cut short.{used} The old settings are kept as {}.",
                old.display()
            ));
        }
        if self.unsaved {
            said.push(
                "Mister Cleaner ended before your last change to the settings was saved, so it may be \
                 missing: please look at your options and at Custom Clean's ticks again."
                    .to_owned(),
            );
        }
        (!said.is_empty()).then(|| said.join(" "))
    }
}

/// A [`Document`] and its file: read once at [`Store::open`], each change handed to a writer
/// thread.
///
/// Bind controls to [`Store::get_mut`] and call [`Store::commit`] once per frame (or use
/// [`Store::edit`]): a commit with nothing changed costs one comparison, a change one encode
/// (microseconds for settings); the file is written off the calling thread.
pub struct Store<T: Document> {
    path: PathBuf,
    value: T,
    /// The value last handed to the writer (or read at start): what a commit compares with.
    handed: T,
    /// The values of the new file being started ([`Store::start_fresh`]).
    fresh: Option<T>,
    report: LoadReport,
    saver: saver::Saver,
    /// [`Store::close`] did what the store's going does.
    closed: bool,
}

impl<T: Document> Store<T> {
    /// Read `T::FILE` in the data folder `dir` (its newest good backup, else the defaults) and
    /// start its writer, with the default [`Timing`].
    pub fn open(dir: &Path) -> Store<T> {
        Store::open_timed(dir, Timing::default())
    }

    /// [`Store::open`] with its own [`Timing`].
    pub fn open_timed(dir: &Path, timing: Timing) -> Store<T> {
        Store::open_on(dir, timing, Box::new(craft_atomic::RealFs))
    }

    /// For the app's tests: [`Store::open_timed`] on a disk that `hold` holds up, called on the
    /// writer thread before each write.
    #[doc(hidden)]
    pub fn open_held(dir: &Path, timing: Timing, hold: impl Fn() + Send + Sync + 'static) -> Self {
        let fs = Box::new(craft_atomic::RealFs);
        Store::start(dir, timing, fs, Some(Box::new(hold)))
    }

    /// [`Store::open_timed`] writing through `fs` (tests inject faults there).
    fn open_on(
        dir: &Path,
        timing: Timing,
        fs: Box<dyn craft_atomic::AtomicFs + Send + Sync>,
    ) -> Store<T> {
        Store::start(dir, timing, fs, None)
    }

    fn start(
        dir: &Path,
        timing: Timing,
        fs: Box<dyn craft_atomic::AtomicFs + Send + Sync>,
        hold: Option<file::Hold>,
    ) -> Store<T> {
        let path = dir.join(T::FILE);
        let (value, loaded) = file::load::<T>(&path);
        let mut disk = file::Disk::new::<T>(loaded.remembered, loaded.report.read_only, fs);
        disk.hold = hold;
        let begin = saver::Begin {
            saved: mark::of(&value),
            mark: loaded.mark,
            lost: loaded.report.unsaved,
        };
        let saver = saver::Saver::start(path.clone(), disk, timing, begin);
        Store {
            path,
            handed: value.clone(),
            fresh: None,
            value,
            report: loaded.report,
            saver,
            closed: false,
        }
    }

    /// The values of the file in `dir`, or of its newest backup that reads, for a copy that may
    /// not change that folder: nothing is written, renamed or set aside. `None` when none reads.
    pub fn look(dir: &Path) -> Option<T> {
        Store::look_where(dir).map(|(value, _)| value)
    }

    /// [`Store::look`], and where the values came from.
    pub fn look_where(dir: &Path) -> Option<(T, Source)> {
        file::look(&dir.join(T::FILE))
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The values as they are now (changed or not yet written included).
    pub fn get(&self) -> &T {
        &self.value
    }

    /// The values, to change; [`Store::commit`] saves them.
    pub fn get_mut(&mut self) -> &mut T {
        &mut self.value
    }

    /// Change the values with `f` and save them ([`Store::commit`]).
    pub fn edit(&mut self, f: impl FnOnce(&mut T)) -> io::Result<()> {
        f(&mut self.value);
        self.commit()
    }

    /// Hand the values to the writer thread if they changed since the last commit; it writes
    /// them once changes settle. Refused when the file couldn't be read at start, or not as a
    /// whole ([`LoadReport::read_only`]), or when the values don't encode.
    pub fn commit(&mut self) -> io::Result<()> {
        if self.value == self.handed {
            return Ok(());
        }
        if self.report.read_only {
            return Err(read_only());
        }
        let bytes = file::encode::<T>(&self.value)?;
        self.saver.queue(bytes, mark::of(&self.value));
        self.handed = self.value.clone();
        Ok(())
    }

    /// Hand the values to the writer thread even when nothing changed since the last commit: to
    /// try again after a save that failed ([`Store::outcome`]).
    pub fn save_again(&mut self) -> io::Result<()> {
        if self.report.read_only {
            return Err(read_only());
        }
        let bytes = file::encode::<T>(&self.value)?;
        self.saver.queue(bytes, mark::of(&self.value));
        self.handed = self.value.clone();
        Ok(())
    }

    /// The way out of a file that is never saved over ([`LoadReport::read_only`]): the writer
    /// thread renames it and its backups (`<name>.old-<unix time>.bak`; nothing is deleted) and
    /// writes a new file, with the values as they are now, but none of the keys this version
    /// doesn't know nor the newer version's number, which belong to the old file. How it went:
    /// [`Store::fresh_outcome`]. Nothing to do for a file that is saved.
    pub fn start_fresh(&mut self) -> io::Result<()> {
        if !self.report.read_only || self.fresh.is_some() {
            return Ok(());
        }
        let fresh = known_only(&self.value);
        self.saver
            .start_fresh(file::encode::<T>(&fresh)?, mark::of(&fresh));
        self.fresh = Some(fresh);
        Ok(())
    }

    /// How [`Store::start_fresh`] went, once: the names the old files have now, and changes are
    /// saved from now on; or why it couldn't be done, and nothing changed.
    pub fn fresh_outcome(&mut self) -> Option<Result<Vec<PathBuf>, String>> {
        let outcome = self.saver.fresh_outcome()?;
        let fresh = self.fresh.take();
        if let (Ok(_), Some(fresh)) = (&outcome, fresh) {
            self.report.read_only = false;
            // What changed meanwhile is the next commit's.
            self.value = known_only(&self.value);
            self.handed = fresh;
        }
        Some(outcome)
    }

    /// Call `wake` after each write and each new start, on the writer thread, for a window to
    /// look at [`Store::outcome`] and [`Store::fresh_outcome`].
    pub fn on_outcome(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.saver.on_outcome(std::sync::Arc::new(wake));
    }

    /// The person has seen that the last run's last change was lost ([`LoadReport::unsaved`]): the
    /// next start doesn't say it again.
    pub fn loss_seen(&mut self) {
        self.report.unsaved = false;
        self.saver.loss_seen();
    }

    /// How the file was found at start (`read_only` is false again after a new start).
    pub fn report(&self) -> &LoadReport {
        &self.report
    }

    /// The last write's outcome, once (an error to show; `None` when nothing was written since
    /// the last call).
    pub fn outcome(&self) -> Option<Result<(), String>> {
        self.saver.outcome()
    }

    /// Write what is waiting now, without waiting for changes to settle, and wait until it is
    /// written or `deadline` passes (Windows ending the session can't wait for a disk that holds
    /// its writes). True when everything handed over is on the disk.
    pub fn flush(&self, deadline: Option<Instant>) -> bool {
        self.saver.flush(deadline)
    }

    /// What can hurry the last changes to the disk from anywhere, for the end of the session.
    pub fn last_call(&self) -> LastCall {
        LastCall(self.saver.shared())
    }

    /// How many times the file was written since start (a change undone before it was written,
    /// or content the file already holds, isn't written).
    pub fn writes(&self) -> u64 {
        self.saver.writes()
    }
}

impl<T: Document> Store<T> {
    /// The program ends: what is waiting is written, what a failed save left tried once more, and
    /// both waited for, for `limit` at most (a dead drive never answers). True when everything
    /// handed over is on the disk; if not, the next start says so ([`LoadReport::unsaved`]).
    pub fn close(mut self, limit: Duration) -> bool {
        self.end(limit)
    }

    fn end(&mut self, limit: Duration) -> bool {
        self.closed = true;
        let deadline = Instant::now() + limit;
        if self.fresh.is_some() && self.saver.flush(Some(deadline)) {
            let _ = self.fresh_outcome();
        }
        let _ = self.commit();
        self.saver.stop(deadline)
    }
}

impl<T: Document> Drop for Store<T> {
    /// What is waiting is written before the store goes (for up to 5 seconds; in this crate's tests
    /// only a hang reaches the limit), unless [`Store::close`] has seen to it.
    fn drop(&mut self) {
        if !self.closed {
            self.end(Duration::from_secs(if cfg!(test) { 600 } else { 5 }));
        }
    }
}

/// The settings' last chance when the program is about to be ended from outside (Windows ends the
/// session): see [`LastCall::save`]. It holds no value, only what was handed over.
#[derive(Clone)]
pub struct LastCall(std::sync::Arc<saver::Shared>);

impl LastCall {
    /// Write now what was handed over and isn't written, what a failed save left included, and
    /// wait for it for `limit` at most. True when nothing is left to write; else it is still
    /// written as soon as the disk lets it.
    pub fn save(&self, limit: Duration) -> bool {
        self.0.last_call(Instant::now() + limit)
    }
}

/// `value` with the keys this version knows only, in this version's format.
fn known_only<T: Document>(value: &T) -> T {
    let known = || {
        let mut json = serde_json::to_value(T::default()).ok()?;
        let now = serde_json::to_value(value).ok()?;
        for (key, v) in json.as_object_mut()? {
            if key != "version"
                && let Some(now) = now.get(key)
            {
                *v = now.clone();
            }
        }
        serde_json::from_value(json).ok()
    };
    known().unwrap_or_default()
}

fn read_only() -> io::Error {
    io::Error::other(
        "the settings file could not be read at start, or not as a whole; not overwriting it",
    )
}
