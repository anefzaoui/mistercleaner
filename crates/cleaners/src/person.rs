//! What the person wants left alone (Options > Exclude and Options > Cookies), whichever item covers
//! it. As with Mister Cleaner's own folders ([`crate::own`]) it is Analyze's to keep, not each
//! definition's: it is asked for every file, folder and registry entry, and asked again when a clean
//! starts ([`crate::Analysis::plan`]).

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use crate::model::Exclude;

/// Says whether a file has to stay for what is in it: a browser's cookies, while one of them is of
/// a site the person keeps.
pub trait KeepsFile: Send + Sync {
    /// Whether it has anything to say about a file of this name. Nothing is read.
    fn asks_about(&self, path: &Path) -> bool;

    /// Whether the file stays. One that can't be read or understood stays.
    fn keeps(&self, path: &Path) -> bool;
}

/// What the person wants left alone.
#[derive(Clone, Default)]
pub struct Person {
    /// Files, folders, kinds of files and registry entries.
    pub excludes: Vec<Exclude>,
    /// Files that stay for what is in them.
    pub files: Option<Arc<dyn KeepsFile>>,
}

impl Person {
    pub(crate) fn asks_about(&self, path: &Path) -> bool {
        self.files.as_ref().is_some_and(|f| f.asks_about(path))
    }

    /// Whether the file at `path` stays for what is in it now.
    pub(crate) fn keeps(&self, path: &Path) -> bool {
        self.files
            .as_ref()
            .is_some_and(|f| f.asks_about(path) && f.keeps(path))
    }
}

impl fmt::Debug for Person {
    /// Their number only: a log names no folder of the person's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Person")
            .field("excludes", &self.excludes.len())
            .field("files", &self.files.is_some())
            .finish()
    }
}
