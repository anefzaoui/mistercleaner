//! Edits inside a browser's own files (#19): the download list, what was typed in web forms, the
//! folder last saved in, and compacting databases.
//!
//! These rows of Custom Clean can't delete a file: what goes is a few rows of a database, or one
//! line of the settings, and the rest of the file has to stay as it is. So nothing is ever edited
//! in the browser's folder:
//!
//! 1. [`rows`] says which files a row of the page is about, in each browser's profiles.
//! 2. `mcl_cleaners::sets::group` says which files are one database and whether the browser is
//!    closed. Only a set it lets go is taken any further.
//! 3. [`prepare`] copies the set to a folder of ours, edits the copy with SQLite itself (or, for
//!    the settings, cuts the one line out of the text) and checks it: everything the edit doesn't
//!    name must read exactly as before, or the file stays. What it returns also says how many
//!    entries would go and how much smaller the file gets: that is what Analyze counts.
//! 4. [`swap`] puts the checked copy in the file's place, the old files held for the undo.
//!
//! **Step 4 is switched off** ([`SWITCHED_ON`]) and nothing in the app calls it: the change engine
//! can't take a set of files away and put another in its place as one change yet.
//!
//! What the edits delete, and where that is written, is in [`edits`]; what they never touch is
//! checked and not only promised: no edit names passwords, bookmarks or cookies, and a copy in which
//! any of them reads differently is thrown away. [`rows::NEVER`] are files that aren't opened at all.

pub mod edits;
pub mod prepare;
pub mod rows;
mod settings;
mod sqlite;
pub mod swap;

use std::fmt;

pub use edits::Job;
pub use prepare::{Prepared, Stamp, prepare};
pub use swap::SWITCHED_ON;

/// Why a file stays as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stays {
    /// There is nothing in it to clean.
    Nothing,
    /// It changed while it was copied.
    Changed,
    /// It is larger than [`prepare::MOST`].
    TooBig,
    /// A crash interrupted the browser, which has to repair the file first.
    Unfinished,
    /// It isn't what its name says, or is damaged.
    Damaged,
    /// This version of the browser keeps things another way; what was met.
    Unknown(String),
    /// The browser keeps these entries in the person's account too.
    Synced,
    /// After the edit something else in it read differently; what.
    Differs(String),
    /// Reading or writing failed; how.
    Failed(String),
}

impl fmt::Display for Stays {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stays::Nothing => f.write_str("there is nothing to clean in it"),
            Stays::Changed => {
                f.write_str("it changed while it was read, so its browser may be open")
            }
            Stays::TooBig => f.write_str("it is too large to edit safely"),
            Stays::Unfinished => f.write_str(
                "a crash interrupted its browser, which has to be opened and closed once",
            ),
            Stays::Damaged => f.write_str("it is damaged, or not what its name says"),
            Stays::Unknown(what) => write!(
                f,
                "this version of the browser keeps it in a way Mister Cleaner doesn't know ({what})"
            ),
            Stays::Synced => f.write_str(
                "the browser also keeps these entries in your account: delete them in the browser",
            ),
            Stays::Differs(what) => {
                write!(
                    f,
                    "the edited copy didn't pass its check ({what}), so nothing was changed"
                )
            }
            Stays::Failed(how) => write!(f, "it couldn't be read or copied ({how})"),
        }
    }
}

impl std::error::Error for Stays {}

impl From<std::io::Error> for Stays {
    fn from(e: std::io::Error) -> Stays {
        // Never the path: this text can reach the log, which names nothing that is cleaned.
        Stays::Failed(e.kind().to_string())
    }
}
