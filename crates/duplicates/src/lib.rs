//! Tools > Duplicate Finder (#27): files that are there more than once.
//!
//! - [`rules`]: what counts as the same, what is left out, and the folders that are never searched;
//! - [`search`]: the search itself, on a thread of the caller's, with progress and a way to stop;
//! - [`choice`]: what the person ticked, and the plan made of it: one file of each group stays;
//! - [`remove`]: the plan carried out by the change engine, each file compared again right before;
//! - [`list`]: the groups as text;
//! - [`disk`]: what is asked of Windows, answered by the app (`win32/duplicates.rs`) or by a
//!   made-up disk in tests.
//!
//! Two files are called equal only after their bytes were compared one by one. A hash only spares
//! the comparing of files that differ. No outside library: the hash is the standard library's.
//!
//! This crate changes nothing by itself: reading goes through [`disk::Disk`], and the one way to a
//! file that goes is [`mcl_changes::Engine`].

pub mod choice;
pub mod disk;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod list;
pub mod remove;
pub mod rules;
pub mod search;

pub use choice::{Choice, Plan, Refused, Ticked};
pub use rules::{Match, Settings};
pub use search::{Found, Group, Progress, Step, Stop, Twin, search};

#[cfg(test)]
mod tests;
