//! Which files belong to a set by their names, also those it never had: a database's log that its
//! program made since. Told by whoever knows the kind of database, kept in the journal, and looked for
//! right before a set goes and right before it comes back.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::protect;
use crate::system::SysResult;

/// Names in one folder that belong to a set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Names {
    pub folder: PathBuf,
    /// In the folders below it too. Then a folder itself is none of them, only what is in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub below: bool,
    /// One of these is enough.
    pub which: Vec<Named>,
}

/// A name, or many. Capital and small letters are the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Named {
    Any,
    /// This very name.
    Is(String),
    Starts(String),
    Ends(String),
    /// Digits, at least one, and then this (`000003.log`).
    Numbered(String),
}

impl Named {
    /// Whether it is the name `name`, given in small letters.
    fn fits(&self, name: &str) -> bool {
        match self {
            Named::Any => true,
            Named::Is(n) => name == n.to_lowercase(),
            Named::Starts(n) => name.starts_with(&n.to_lowercase()),
            Named::Ends(n) => name.ends_with(&n.to_lowercase()),
            Named::Numbered(n) => name
                .strip_suffix(&n.to_lowercase())
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())),
        }
    }
}

/// What is in a folder ([`crate::System::entries`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// A folder, not a link to one.
    pub folder: bool,
}

/// The first thing found that belongs to the set by its name and isn't one of `own`, the set's files.
/// `list` is [`crate::System::entries`].
pub fn in_the_way(
    names: &[Names],
    own: &[&Path],
    list: impl Fn(&Path, bool) -> SysResult<Vec<Entry>>,
) -> SysResult<Option<PathBuf>> {
    let own: HashSet<String> = own.iter().map(|p| protect::normal(p)).collect();
    for n in names {
        for entry in list(&n.folder, n.below)? {
            if n.below && entry.folder {
                continue;
            }
            let name = entry.path.file_name().unwrap_or_default();
            let name = name.to_string_lossy().to_lowercase();
            if n.which.iter().any(|w| w.fits(&name)) && !own.contains(&protect::normal(&entry.path))
            {
                return Ok(Some(entry.path));
            }
        }
    }
    Ok(None)
}
