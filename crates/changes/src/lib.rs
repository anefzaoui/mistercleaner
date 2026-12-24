//! Mister Cleaner's change engine (#18): every change Mister Cleaner makes to the system goes
//! through it, so each one is previewed, journalled with its old value, and can be undone.
//!
//! # How a batch goes
//!
//! 1. **Preview.** [`Engine::preview`] reads the system and lists exactly what each [`Change`]
//!    will do (old state, new state, how it is undone, [`PreviewItem::text`]). Changes that
//!    would touch Mister Cleaner's own files or keys, that aren't full Unicode paths, or that
//!    touch what an earlier change of the batch touches are refused; changes with nothing to do
//!    are listed as such. Nothing is changed.
//! 2. **Restore point.** [`Engine::run`] asks the system for a restore point first. If none can
//!    be made, the caller's [`Ask`] decides whether to go on; "no" ends the batch with nothing
//!    changed ([`Outcome::Cancelled`]). While the point is being made, which takes minutes on a
//!    slow disk, a page shows how far it is and can cancel ([`RunProgress`]): the engine then
//!    changes nothing either, and says what became of the point ([`CancelledPoint`]).
//! 3. **Each change**, in the preview's order, in chunks of up to [`CHUNK`]: each target is read
//!    again (changed since the preview: skipped, never touched) and what its undo needs is saved
//!    (a key's export goes to the holding area); the chunk's intents are journalled and flushed
//!    to the disk; then each change is checked once more right before it is made (see below)
//!    and made through a handle checked against the file id that check read; the outcomes are
//!    journalled.
//! 4. **Failure halfway:** the first change that fails stops the batch ([`Outcome::Halted`]).
//!    The changes before it stay made and the caller offers [`Engine::undo_batch`]. The engine
//!    doesn't undo on its own: the person sees what was done and decides, and an automatic undo
//!    that failed in turn would leave a state nobody chose. A file or an empty folder to clean
//!    ([`Change::Clean`], [`Change::RemoveEmptyFolder`]) that can't go is left instead, with why
//!    ([`BatchReport::left`]), and the batch goes on; only a holding area that takes nothing more
//!    stops it.
//!
//! An engine changes what is the computer's, in a process started as administrator, or what is
//! the person's own, with their own rights ([`Side`]).
//!
//! # Undo
//!
//! Every change kind knows its exact undo ([`Change::undo`]): a registry value written back with
//! its type and bytes (and the keys its write created removed again when empty), a key imported
//! from its export, a file or folder moved back from the holding area, a service's start type and
//! a task's state set back, a service started or stopped again, a deleted task registered again
//! from the journal. An empty folder's removal ([`Change::RemoveEmptyFolder`]) moves the
//! folder only if the batch's earlier changes emptied it. An app removal can't be undone by the
//! engine: a Store app can be
//! installed again from the Store, a provisioned app or a desktop program only comes back with
//! the restore point; the preview says so per kind.
//!
//! Undo works on one change ([`Engine::undo_change`]), one batch, last change first
//! ([`Engine::undo_batch`]), or every batch since a time ([`Engine::undo_since`]), from the
//! journal alone (after a restart too). An undo refuses, and says why, when:
//!
//! - a later change that still stands touches the same target (undo that one first);
//! - the target was changed since by something else (neither its old nor new state): `force`
//!   writes the old state over it;
//! - its holding item was purged;
//! - it was made for another account ([`UndoError::OtherAccount`]);
//! - its target's place fails the checks below, made right before the undo too (a folder on
//!   the way swapped for a junction since, outside its root, own or excluded files).
//!
//! An undo that fails partway (a key half put back) is recorded as such: its holding item is
//! kept and the next undo needs `force`.
//!
//! # Journal and holding area
//!
//! `<dir>\journal.jsonl` ([`journal`]) and `<dir>\holding\b<batch>\<n>` (moved files and
//! folders, `<n>.key.json` key exports). `<dir>` is given ([`Config::dir`]): `changes` in the app's
//! `%ProgramData%\Mister Cleaner-<random>`, where only administrators can write it
//! ([`System::secure_dir`], checked before anything in it is read): that engine runs elevated and
//! acts on what the journal says. A holding item's
//! place is worked out from its batch and number, never taken from the journal's text. Only
//! what is on the holding area's volume is taken (a move there is a rename). The holding area
//! is emptied only by [`Engine::purge`], for batches of one [`BatchKind`] older than a time whose changes are all
//! settled: an item an undo may still need (a change cut by a crash, a batch that hasn't ended,
//! a change partly undone) is kept. [`Engine::compact`] then drops from the journal the batches
//! nothing is left to do for; a damaged journal can be set aside ([`journal::set_aside`]) and
//! batch numbers go on after the items still held.
//!
//! After a crash, [`Engine::open`] replays the journal and looks at the system for each change
//! whose intent has no outcome: its file is in the holding area, by its id → applied; as after → applied; as before → not applied; a key partly
//! removed → partial (undo puts back what is missing); anything else → unknown (undo needs
//! `force`). What it finds is appended ([`journal::Record::Recovered`]).
//!
//! # Never its own files, never by pattern, never through a link
//!
//! Every change names one exact target: the engine has no wildcard and no "everything
//! matching". A file or folder change is checked in the preview and again right before it is
//! made (each one, not once per chunk, with nothing remembered from the changes before it), and
//! left untouched when its path has a `.` or `..` part, when a link is on its path
//! ([`System::link_on_path`]), when it is, is in, or holds the engine's folder, a folder in
//! [`Config`] or an excluded one ([`Exclusions`]), compared by file identity
//! ([`System::file_id`]) as well as by spelling, when it is there without an identity, when it
//! is on another volume than the holding area, when it isn't inside its declared `root`, or
//! when it would empty a file with other hard links. The system then acts on a handle it
//! checks against the identity the engine read ([`ErrorKind::Changed`] when another file is
//! there). Two spellings of one place overlap within a batch, by identity too.
//!
//! Registry keys are compared in one spelling (`HKCU` as `HKU\<SID>`, the 32-bit view as
//! `WOW6432Node` where WOW64 redirects, `CurrentControlSet` as the control set it is). Changes
//! are refused for the program's own and excluded keys, through `HKCR` or `HKCC` (views of
//! other keys), and a hive, a control set or a trunk (`HKLM\SOFTWARE\Microsoft`, …) is never
//! removed whole, nor a key with an exclusion under it. A desktop program whose uninstaller is
//! registered for the account (`HKCU`) isn't removed: Mister Cleaner would run it elevated.
//!
//! # The log
//!
//! The engine logs batch numbers, counts by kind ([`Preview::summary`]), and error kinds and
//! codes ([`SysError::log_form`]). Never a path, a key, a value or an error's text.

mod engine;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod hives;
pub mod journal;
mod model;
mod progress;
mod protect;
mod services;
mod system;

#[cfg(test)]
mod tests;

pub use engine::{
    Action, Ask, BatchReport, CHUNK, Config, Engine, EngineError, HOLDING, Left, MOST_FILES,
    Outcome, Preview, PreviewItem, PurgeReport, Recovery, Refusal, Side, UndoError, UndoOptions,
    UndoReport,
};
pub use journal::{
    BatchView, Damage, End, Found, JournalError, RestorePointRecord, Status, Step, StepView,
};
pub use model::{
    Back, BatchKind, Change, DesktopApp, Exclusions, MenuHide, NamedValue, PackageId, PackageInfo,
    PackageKind, PathInfo, RegKey, RegRoot, RegTree, RegValue, RegView, StartType, State, Undo,
    size,
};
pub use progress::{CancelledPoint, NoRestorePoint, RestorePointResult, RunProgress, RunStage};
pub use services::{ServiceInfo, Stays, TaskCopy, TaskInfo};
pub use system::{
    EntryKind, ErrorKind, FileId, HELD_SECURITY, KeyInfo, OnDisk, RestorePoint, SysError,
    SysResult, System, Taken,
};
