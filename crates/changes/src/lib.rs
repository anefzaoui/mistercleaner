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
//!    changed ([`Outcome::Cancelled`]).
//! 3. **Each change**, in the preview's order, in chunks of up to [`CHUNK`]: each target is read
//!    again (changed since the preview: skipped, never touched) and what its undo needs is saved
//!    (a key's export goes to the holding area); the chunk's intents are journalled and flushed
//!    to the disk; the changes are made; their outcomes are journalled.
//! 4. **Failure halfway:** the first change that fails stops the batch ([`Outcome::Halted`]).
//!    The changes before it stay made and the caller offers [`Engine::undo_batch`]. The engine
//!    doesn't undo on its own: the person sees what was done and decides, and an automatic undo
//!    that failed in turn would leave a state nobody chose.
//!
//! # Undo
//!
//! Every change kind knows its exact undo ([`Change::undo`]): a registry value written back with
//! its type and bytes (and the keys its write created removed again when empty), a key imported
//! from its export, a file or folder moved back from the holding area, a service's start type and
//! a task's state set back. An empty folder's removal ([`Change::RemoveEmptyFolder`]) moves the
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
//! - its holding item was purged.
//!
//! # Journal and holding area
//!
//! `<dir>\journal.jsonl` ([`journal`]) and `<dir>\holding\b<batch>\<n>` (moved files and
//! folders, `<n>.key.json` key exports). The holding area is emptied only by [`Engine::purge`],
//! for batches older than a time whose changes are all settled: an item an undo may still need
//! (a change cut by a crash, a batch that hasn't ended) is kept.
//!
//! After a crash, [`Engine::open`] replays the journal and looks at the system for each change
//! whose intent has no outcome: as after → applied; as before → not applied; a key partly
//! removed → partial (undo puts back what is missing); anything else → unknown (undo needs
//! `force`). What it finds is appended ([`journal::Record::Recovered`]).
//!
//! # Never its own files, never by pattern, never through a link
//!
//! Every change names one exact target: the engine has no wildcard and no "everything
//! matching". A file or folder change is checked in the preview and again right before it is
//! made, and left untouched when a link is on its path ([`System::link_on_path`]), when it is,
//! is in, or holds the engine's folder, a folder in [`Config`] or an excluded one
//! ([`Exclusions`]), compared by file identity ([`System::file_id`]) as well as by spelling,
//! when it isn't inside its declared `root`, or when it would empty a file with other hard
//! links. Registry changes are refused for the program's own and excluded keys, and a key is
//! never removed with an exclusion under it.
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
mod protect;
mod system;

#[cfg(test)]
mod tests;

pub use engine::{
    Action, Ask, BatchReport, CHUNK, Config, Engine, EngineError, HOLDING, Outcome, Preview,
    PreviewItem, PurgeReport, Recovery, Refusal, UndoError, UndoOptions, UndoReport,
};
pub use journal::{
    BatchView, End, Found, JournalError, RestorePointRecord, Status, Step, StepView,
};
pub use model::{
    Change, Exclusions, MenuHide, NamedValue, PackageId, PackageInfo, PackageKind, PathInfo,
    RegKey, RegRoot, RegTree, RegValue, RegView, StartType, State, Undo, size,
};
pub use system::{ErrorKind, FileId, KeyInfo, RestorePoint, SysError, SysResult, System};
