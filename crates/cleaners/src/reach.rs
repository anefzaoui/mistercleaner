//! How much of an item's job a clean does today, told from its definitions before anything is looked
//! at: files that belong together stay until that is proven to be safe, and an edit inside a file is
//! never made yet. Someone who ticks Cookies must not see it finish with every cookie still there, so
//! an item whose main job stays can't be ticked, and says why.
//!
//! Which files are a set is known only on the PC, by what is in them ([`crate::sets`]). Here only names
//! are there to go by. So a name that proves nothing (`*.db`) never takes an item's tick away by itself.
//! Nothing is read from the disk.

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::{Definitions, FileRule, Item, Rule};

/// How much of an item's job a clean does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// All of it, as far as its definition tells.
    Whole,
    /// Its main job. Some databases it names stay.
    DatabasesStay,
    /// Only files beside its main job: that is in a database.
    MainJobStays,
    /// Nothing: all it names is in databases.
    NothingLeft,
    /// Nothing: no code does its job yet, database or not.
    NotBuilt,
}

impl Reach {
    /// Whether the page lets a person tick it.
    pub fn can_be_ticked(self) -> bool {
        matches!(self, Reach::Whole | Reach::DatabasesStay)
    }

    /// Why it can't be ticked, or what stays; none when all of it is done.
    pub fn sentence(self) -> Option<&'static str> {
        match self {
            Reach::Whole => None,
            Reach::DatabasesStay => {
                Some("The databases among these files stay for now. The rest is cleaned.")
            }
            Reach::MainJobStays | Reach::NothingLeft => Some(
                "Not in this version: this is kept in a database, and Mister Cleaner leaves databases alone for now.",
            ),
            Reach::NotBuilt => Some("Not built yet."),
        }
    }
}

/// The main job of an item that names a database, or edits a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MainJob {
    /// An edit inside a database, which nothing makes yet, proven sets or not.
    Edit,
    /// Databases that go whole, once sets are proven.
    Set,
    /// Files that need no other.
    Files,
}

/// The main job of the definitions behind the page's own items, by id, read from what each deletes, not
/// from its name. One with a database that isn't here fails a test, unless nothing is left of it anyway.
const MAIN_JOBS: &[(&str, MainJob)] = &[
    ("bleachbit/microsoft_edge/cookies", MainJob::Edit),
    ("bleachbit/microsoft_edge/history", MainJob::Edit),
    ("bleachbit/internet_explorer/cache", MainJob::Files),
    ("winapp2/Windows Logs", MainJob::Files),
    ("bleachbit/firefox/cache", MainJob::Files),
    ("bleachbit/firefox/url_history", MainJob::Edit),
    ("bleachbit/firefox/cookies", MainJob::Edit),
    ("bleachbit/firefox/forms", MainJob::Set),
    // The passwords are in logins.json.
    ("bleachbit/firefox/passwords", MainJob::Files),
    ("bleachbit/google_chrome/cache", MainJob::Files),
    ("bleachbit/google_chrome/history", MainJob::Edit),
    ("bleachbit/google_chrome/cookies", MainJob::Edit),
];

/// Winapp2 entries whose main job is a database though they name other files too, by how their ids end:
/// there is one for each browser.
const ENTRIES_FOR_A_DATABASE: &[&str] = &[
    // Beside it only `DownloadMetadata`, or nothing.
    " Download History",
    // Its database has the ending `.db`, which proves nothing by itself.
    "/Windows Activity History",
];

/// How much of an item's job a clean does, the item being these definitions together. `sets_proven`:
/// whether files that belong together may go. What Mister Cleaner's own code does for an item isn't
/// known here ([`crate::page::own_code`]).
pub fn of(definitions: &[&Item], sets_proven: bool) -> Reach {
    let mut all = definitions.iter().map(|item| of_one(item, sets_proven));
    let Some(first) = all.next() else {
        return Reach::NotBuilt;
    };
    all.fold(first, |a, b| match (a.can_be_ticked(), b.can_be_ticked()) {
        _ if a == b => a,
        // It does something, and something of it stays.
        (true, _) | (_, true) => Reach::DatabasesStay,
        (false, false) => match a {
            Reach::NotBuilt => b,
            _ => a,
        },
    })
}

fn of_one(item: &Item, proven: bool) -> Reach {
    let named = Named::by(&item.rules);
    let main = main_job(&item.id);
    if !(named.files || named.maybe || (proven && named.sets)) {
        match named.sets || named.edits {
            true => Reach::NothingLeft,
            false => Reach::NotBuilt,
        }
    } else if main == Some(MainJob::Edit) || (main == Some(MainJob::Set) && !proven) {
        Reach::MainJobStays
    } else if (named.sets || named.maybe) && !proven {
        Reach::DatabasesStay
    } else {
        Reach::Whole
    }
}

fn main_job(id: &str) -> Option<MainJob> {
    let marked = MAIN_JOBS.iter().find(|(item, _)| *item == id);
    marked.map(|(_, job)| *job).or_else(|| {
        let set = ENTRIES_FOR_A_DATABASE.iter().any(|end| id.ends_with(end));
        set.then_some(MainJob::Set)
    })
}

/// What an item's rules name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Named {
    /// Files that need no other, or something in the registry.
    files: bool,
    /// A database or a part of one.
    sets: bool,
    /// Something that can be one.
    maybe: bool,
    /// Something inside a database.
    edits: bool,
}

impl Named {
    fn by(rules: &[Rule]) -> Named {
        let mut named = Named::default();
        for rule in rules {
            match rule {
                Rule::Registry { .. } => named.files = true,
                Rule::InFile { command, .. } => named.edits |= edits_a_database(command),
                // Emptying a file isn't done yet either.
                Rule::Files(rule) if rule.truncate => {}
                Rule::Files(rule) => {
                    for part in parts(rule) {
                        match part {
                            Part::No => named.files = true,
                            Part::Maybe => named.maybe = true,
                            Part::Yes => named.sets = true,
                        }
                    }
                }
            }
        }
        named
    }
}

/// Whether a name is that of a database, or of a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    No,
    Maybe,
    Yes,
}

/// For each name a rule takes.
fn parts(rule: &FileRule) -> Vec<Part> {
    let folder = rule.folder.to_lowercase();
    let above: Vec<&str> = folder
        .split(['\\', '/'])
        .filter(|s| !s.is_empty())
        .collect();
    if is_a_store(&above) {
        return vec![Part::Yes];
    }
    if rule.names.is_empty() {
        return vec![Part::No];
    }
    let chromium = above.iter().any(|s| {
        ["user data", "ebwebview", "default", "network"].contains(s) || s.starts_with("opera")
    });
    let names = rule.names.iter().map(|name| name.to_lowercase());
    names.map(|name| part(&name, chromium)).collect()
}

/// Whether everything in this folder is one set: LevelDB folders of Chromium, what browsers keep for
/// websites, and Windows' own `WebCache`.
fn is_a_store(above: &[&str]) -> bool {
    const STORES: &[&str] = &[
        "local storage",
        "session storage",
        "service worker",
        "file system",
        "databases",
        "webstorage",
        "shared_proto_db",
        "sync data",
        "extension state",
        "extension rules",
        "extension scripts",
        "local extension settings",
        "sync extension settings",
    ];
    above
        .iter()
        .any(|s| STORES.contains(s) || s.ends_with("indexeddb") || s.ends_with("leveldb"))
        || above.windows(2).any(|two| {
            matches!(
                two,
                ["windows", "webcache"] | ["storage", "default" | "permanent" | "temporary"]
            )
        })
}

fn part(name: &str, chromium: bool) -> Part {
    // Windows' pictures of files: a format of their own.
    if ["thumb", "iconcache"].iter().any(|own| name.contains(own)) {
        return Part::No;
    }
    let plain = name.trim_end_matches('*');
    let side = ["-journal", "-wal", "-shm"]
        .iter()
        .any(|end| plain.ends_with(end));
    let ending = [
        ".sqlite", ".sqlite3", ".sqlite-", ".ldb", ".sst", ".edb", ".jrs",
    ]
    .iter()
    .any(|end| plain.ends_with(end));
    if side || ending || name.starts_with("manifest-") {
        return Part::Yes;
    }
    // `Cookies*`: whatever begins like it too, but not for a few letters.
    let known = || {
        known_names().iter().any(|known| {
            known == plain || (plain != name && plain.len() > 3 && known.starts_with(plain))
        })
    };
    // Without an ending the name says it only where Chromium keeps its files.
    if (chromium || plain.contains('.')) && known() {
        return Part::Yes;
    }
    match plain.ends_with(".db") || plain.ends_with(".db3") || plain.ends_with(".db-") {
        true => Part::Maybe,
        false => Part::No,
    }
}

fn edits_a_database(command: &str) -> bool {
    ["sqlite.", "cookie", "chrome.", "mozilla."]
        .iter()
        .any(|database| command.starts_with(database))
}

/// The names of browsers' databases, in lower case: the files that some definition edits or compacts
/// as a database, and those that none does.
fn known_names() -> &'static HashSet<String> {
    static NAMES: OnceLock<HashSet<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let Definitions {
            items, not_offered, ..
        } = crate::definitions();
        let rules = items.iter().chain(not_offered).flat_map(|item| &item.rules);
        let edited = rules.filter_map(|rule| match rule {
            Rule::InFile { command, path, .. } if edits_a_database(command) => {
                path.rsplit(['\\', '/']).next()
            }
            _ => None,
        });
        let more = [
            "archived history",
            "device bound sessions",
            "synced-tabs.db",
            "trust tokens",
        ];
        edited
            .chain(more)
            .map(str::to_lowercase)
            .filter(|name| !name.contains(['*', '?']))
            .collect()
    })
}

#[cfg(test)]
mod tests;
