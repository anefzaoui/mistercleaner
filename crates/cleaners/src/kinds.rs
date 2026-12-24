//! What each item is to the person whose files it deletes: safe, a loss, or nothing to offer
//! ([`ItemKind`]). A person sorted them by reading what each definition deletes, not its name;
//! the sorting is in `kinds/`, beside the vendored files (`data/`, never edited), in our own
//! words. Custom Clean ticks, shows and analyzes by it.
//!
//! A sorting file is a list of sections and lines:
//!
//! ```text
//! [bleachbit/amule]
//! logs = safe
//! temp = loses: Downloads that aren't finished go.
//! [bleachbit/vscode]
//! backup = not offered: the way back to earlier versions of a file.
//! ```
//!
//! - `safe`: a cache, a log or a temporary file, which comes back by itself. `safe: <sentence>`
//!   adds what is good to know, and `safe after a day: <sentence>` keeps Analyze to the files
//!   nobody made or changed in the last day ([`SETTLED`]).
//! - `loses: <sentence>`: the person loses something. Offered, never ticked by default; the
//!   sentence says what goes, and Run Cleaner asks first.
//! - `not offered: <reason>`: something the person made (saved games, recordings, replays,
//!   exports, projects, notes, playlists, bookmarks), a way back to it, or a security program's.
//!   A sentence saying it goes doesn't make it cleaning. Never shown, never analyzed; the reason
//!   is for whoever reads the file.
//!
//! A program's backup copies ([`BACKUP`], [`backup_copies`]) are never `safe` by accident: an
//! item that takes any is a loss whose sentence says that the copies go, or the rule that takes
//! them is left out, or the item isn't offered. The rule is left out, or the item isn't offered,
//! where the copies are of something the person made (contacts, filters, saved sessions) or are
//! Windows' own way back. `tests/backups.rs` fails otherwise, and lists by name the few files that
//! are only called a backup (a cache, a log), each with its reason.
//!
//! Two kinds of file look like leftovers and are never `safe`: a game's own backup copy, which can
//! be the way back to the player's progress, and a temporary file where a program puts what the
//! person records, scans, draws or edits, which can be something not saved yet.
//!
//! One rule of a Winapp2 entry can be left out, so that its ordinary cleaning stays when only that
//! rule reaches something the person made:
//!
//! ```text
//! [winapp2]
//! Fortnite = safe: Replays you haven't saved stay.
//!   without FileKey2=%LocalAppData%\FortniteGame*\Saved\Demos|UnsavedReplay*.replay|REMOVESELF
//! ```
//!
//! - `without <line>`: the entry's own line, word for word, below the entry; one for each rule.
//!   Its sentence ends with what stays. [`sort`] alone acts on it, before anything else sees the
//!   item: the rule is taken out and becomes something the item excludes, so that none of its
//!   other rules can take the same files, folders or registry values either.
//! - When that line isn't in the entry any more (its number or its text changed), the entry counts
//!   as unread and isn't offered: never with another rule left out in its place.
//!
//! No line is needed for the logs of a registry hive ([`HIVE_LOGS`]): no rule that would take
//! them without their hive gets them.
//!
//! What nobody has sorted is never taken for safe: an option of a CleanerML file isn't offered
//! (a test fails until it is sorted), and one of Winapp2's thousands of entries is a loss with a
//! general sentence ([`Item::unread`]), or isn't offered when it may delete a way back
//! ([`WAY_BACK`]) or a person's own files: it deletes in their Documents, Pictures and the like,
//! or everything a Store app keeps, or its files are conversations, mail, unfinished downloads or
//! work not saved yet ([`OWN`]), or the logs of a program for conversations or mail.
//!
//! An item is sorted for what it deletes today: a test keeps a fingerprint of each sorted item's
//! rules and names the ones an update changed (`tests/kinds-read.txt`).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use crate::model::{Exclude, FileRule, Item, Rule};
use crate::pattern::Glob;
use crate::sources::Source;

/// What cleaning an item means for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemKind {
    /// It comes back by itself.
    Safe,
    /// Something is lost: never ticked by default, said in a sentence, asked about first.
    Loses,
    /// Never shown and never analyzed.
    NotOffered,
}

impl ItemKind {
    /// An item's kind by its own file alone: a loss when the file warns.
    pub(crate) fn from_warning(warning: &Option<String>) -> ItemKind {
        match warning {
            Some(_) => ItemKind::Loses,
            None => ItemKind::Safe,
        }
    }
}

/// One sorted item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sorted {
    pub kind: ItemKind,
    /// What is lost, or why it isn't offered; for a safe one, what is good to know, if anything.
    pub why: &'static str,
    /// Only files nobody made or changed for this long.
    pub min_age: Option<Duration>,
}

impl Sorted {
    const fn new(kind: ItemKind, why: &'static str) -> Sorted {
        Sorted {
            kind,
            why,
            min_age: None,
        }
    }
}

/// How long a temporary file must have been left alone to be safe to delete. An attachment opened
/// from a mail, or a file opened from an archive, is a temporary file, and the only copy of what
/// was typed in it since; a running program or installer still needs the ones it just made. A day
/// covers the work of one.
pub const SETTLED: Duration = Duration::from_secs(24 * 60 * 60);

/// The sorting files: name and text.
const FILES: &[(&str, &str)] = &[
    ("bleachbit.txt", include_str!("../kinds/bleachbit.txt")),
    ("cleanerml.txt", include_str!("../kinds/cleanerml.txt")),
    ("winapp2.txt", include_str!("../kinds/winapp2.txt")),
    ("page.txt", include_str!("../kinds/page.txt")),
];

/// Why an option nobody has sorted isn't offered.
pub(crate) const UNSORTED: &str = "nobody has sorted it";

/// The sentence of a Winapp2 entry nobody has read.
pub const UNREAD: &str =
    "Nobody has checked this entry yet: it may delete lists, sign-ins, settings or saved files.";

/// Where Firefox, Thunderbird and the programs made from them keep saved passwords, and the keys
/// and certificates that open those and encrypted mail. An unread Winapp2 entry that names one
/// isn't offered.
pub const KEYS: &[&str] = &[
    "key3.db",
    "key4.db",
    "logins.json",
    "signons.sqlite",
    "cert8.db",
    "cert9.db",
];

/// Why an unread entry that names a file of [`KEYS`] isn't offered.
const KEYS_UNREAD: &str = "it may delete saved passwords or keys, and nobody has read it";

/// Words that stand for a way back, in lower case. An unread Winapp2 entry with one in its name,
/// in a path or in a file name it deletes isn't offered: it may delete a backup of what the
/// person made, a quarantine or an unsaved document.
pub const WAY_BACK: &[&str] = &[
    "backup",
    "bkp",
    ".bak",
    "quarantin",
    "vault",
    "autosave",
    "auto save",
    "autorec",
    "recover",
    "restor",
    "undo",
    "unsaved",
    "rollback",
    "snapshot",
    "revision",
    "localhistory",
    "local history",
    r"user\history",
    // An editor on the IntelliJ platform drops its local history when these are gone.
    r"\system\caches",
    "deleted items",
    "debug saves",
    r"\auto\prev",
    "$recycle.bin",
    "trash",
    "original",
    "preserve",
];

/// What marks a program's backup copy in a folder or file name, in lower case. A `~` at the end of
/// a file name marks one too. `.old` isn't here: nearly every program made with Chromium calls its
/// last log that.
pub const BACKUP: &[&str] = &["backup", "bkp", ".bak", "_bak"];

/// The backup copies `item` deletes, by name: `folder|name` for each name with a mark of
/// [`BACKUP`], and for every name in a folder with one (`folder|*` when the rule names none). Only names are looked at: a rule that empties
/// a folder without a mark, or chooses by a regular expression, can take copies too, which only
/// reading it shows. Registry values
/// aren't files, and a rule left out isn't the item's any more.
pub fn backup_copies(item: &Item) -> Vec<String> {
    let marked = |text: &str| {
        let text = text.to_lowercase();
        BACKUP.iter().any(|m| text.contains(m))
    };
    let mut copies = Vec::new();
    for rule in &item.rules {
        match rule {
            Rule::Files(f) => {
                let all = marked(&f.folder);
                if all && f.names.is_empty() {
                    copies.push(format!("{}|*", f.folder));
                }
                copies.extend(
                    f.names
                        .iter()
                        .filter(|n| all || marked(n) || n.ends_with('~'))
                        .map(|n| format!("{}|{n}", f.folder)),
                );
            }
            Rule::InFile { path, .. } if marked(path) => copies.push(path.clone()),
            Rule::InFile { .. } | Rule::Registry { .. } => {}
        }
    }
    copies
}

/// Words that stand for conversations, mail, unfinished downloads and work not saved yet, in lower
/// case. An unread Winapp2 entry with one in its name, or in a folder or file name it deletes,
/// isn't offered.
pub const OWN: &[&str] = &[
    // Conversations.
    "chat log",
    "chatlog",
    "chat history",
    "chat/file history",
    r"\chats",
    r"\logs\chat",
    r"messenger\history",
    r"\messages",
    // Mail.
    r"\mail",
    r"\inbox",
    r"\outbox",
    "unistoredb",
    ".eml",
    ".pst",
    ".ost",
    ".mbox",
    ".dbx",
    // Downloads that aren't finished, and what a torrent program goes on from.
    "incomplete",
    "unfinished",
    "partial downloads",
    "torrents",
    "torrent_files",
    "dwnldata",
    ".crdownload",
    ".part",
    ".!ut",
    ".!qb",
    ".aria2",
    "downloading",
    r"\partial",
    // Work not saved yet, and notes.
    "tabstate",
    r"\drafts\",
    "drafts.",
    "unsaved",
    "autosave",
    "auto save",
    "session",
    "onecache",
    r"\notes",
    "stickynotes",
    "sticky notes",
    // The newest changes of a database, not in its main file yet.
    "-wal",
];

/// Words that name a program for conversations or mail, in lower case. Its logs may be the
/// conversations themselves: an unread entry that deletes them isn't offered.
const TALK: &[&str] = &[
    "chat",
    "messenger",
    "mirc",
    r"\irc",
    "jabber",
    "jajc",
    "gajim",
    "dc++",
    "mail",
    "skype",
    "telegram",
    "whatsapp",
    "signal",
    "slack",
    "discord",
    "teamspeak",
    "mumble",
    r"\gg\",
];

/// The folders of an account that hold what the person made, as they are named on disk.
const OWN_FOLDERS: &[&str] = &[
    "documents",
    "my documents",
    "pictures",
    "my pictures",
    "videos",
    "my videos",
    "music",
    "my music",
    "desktop",
    "downloads",
    "saved games",
];

/// The sorting, read once: each item by id, and the lines that couldn't be read.
struct Sorting {
    by_id: HashMap<String, Sorted>,
    /// The lines of the rules to leave out, for the items that have any.
    without: HashMap<String, Vec<&'static str>>,
    problems: Vec<String>,
}

fn sorting() -> &'static Sorting {
    static SORTING: OnceLock<Sorting> = OnceLock::new();
    SORTING.get_or_init(|| {
        let mut all = Sorting {
            by_id: HashMap::new(),
            without: HashMap::new(),
            problems: Vec::new(),
        };
        for (name, text) in FILES {
            read(name, text, &mut all);
        }
        all
    })
}

fn read(file: &str, text: &'static str, out: &mut Sorting) {
    let mut section = "";
    // The offered item the last line sorted: a `without` line belongs to it.
    let mut last: Option<String> = None;
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
            last = None;
            continue;
        }
        if let Some(rule) = line.strip_prefix("without ") {
            match &last {
                Some(id) => out.without.entry(id.clone()).or_default().push(rule),
                None => out.problems.push(format!("{file}:{}: {line}", n + 1)),
            }
            continue;
        }
        let sorted = line
            .split_once(" = ")
            .and_then(|(name, what)| Some((name, sorted(what)?)));
        match sorted {
            Some((name, sorted)) => {
                let id = format!("{section}/{name}");
                last = (sorted.kind != ItemKind::NotOffered).then(|| id.clone());
                if out.by_id.insert(id, sorted).is_some() {
                    out.problems
                        .push(format!("{file}:{}: sorted twice: {name}", n + 1));
                }
            }
            None => {
                last = None;
                out.problems.push(format!("{file}:{}: {line}", n + 1));
            }
        }
    }
}

fn sorted(what: &'static str) -> Option<Sorted> {
    if what == "safe" {
        return Some(Sorted::new(ItemKind::Safe, ""));
    }
    let (kind, why) = what.split_once(": ")?;
    match kind {
        "safe" => Some(Sorted::new(ItemKind::Safe, why)),
        "safe after a day" => Some(Sorted {
            min_age: Some(SETTLED),
            ..Sorted::new(ItemKind::Safe, why)
        }),
        "loses" => Some(Sorted::new(ItemKind::Loses, why)),
        "not offered" => Some(Sorted::new(ItemKind::NotOffered, why)),
        _ => None,
    }
}

/// How item `id` (a definition's, or `page/<group>/<label>` for one of the
/// page's own items without one) is sorted; none: nobody has.
pub fn lookup(id: &str) -> Option<Sorted> {
    sorting().by_id.get(id).copied()
}

/// The lines of the rules left out of item `id`, as its definition writes them.
pub fn left_out(id: &str) -> &'static [&'static str] {
    sorting().without.get(id).map_or(&[], Vec::as_slice)
}

/// Every sorted id.
pub fn ids() -> impl Iterator<Item = &'static str> {
    sorting().by_id.keys().map(String::as_str)
}

/// The sorting files' lines that couldn't be read, or that sort an item twice.
pub fn problems() -> &'static [String] {
    &sorting().problems
}

/// What `item` is: as it is sorted, else the careful answer for its source.
pub fn of(item: &Item) -> Sorted {
    lookup(&item.id).unwrap_or_else(|| {
        if item.source != Source::Winapp2 {
            Sorted::new(ItemKind::NotOffered, UNSORTED)
        } else if names_keys(item) {
            Sorted::new(ItemKind::NotOffered, KEYS_UNREAD)
        } else if names_a_way_back(item) || !backup_copies(item).is_empty() {
            Sorted::new(
                ItemKind::NotOffered,
                "it may delete a way back, and nobody has read it",
            )
        } else if deletes_own_files(item) {
            Sorted::new(
                ItemKind::NotOffered,
                "it may delete the person's own files, and nobody has read it",
            )
        } else {
            Sorted::new(ItemKind::Loses, UNREAD)
        }
    })
}

/// Whether the item deletes a file of [`KEYS`] by its name, or by a mask that means one (`key*.db`).
/// One that only fits it doesn't count: `*.db` is any database, `log*` is logs.
fn names_keys(item: &Item) -> bool {
    item.rules.iter().any(|r| match r {
        Rule::Files(f) => f.names.iter().any(|n| {
            let name = n.to_lowercase();
            let mask = Glob::parse(n, f.dialect);
            ["key", "login", "signon", "cert"]
                .iter()
                .any(|w| name.contains(w))
                && KEYS.iter().any(|k| mask.matches(k))
        }),
        Rule::InFile { path, .. } => KEYS.iter().any(|k| path.to_lowercase().ends_with(k)),
        Rule::Registry { .. } => false,
    })
}

/// Whether the item's name, or a path or name it deletes, has a word for a way back.
fn names_a_way_back(item: &Item) -> bool {
    let has = |text: &str| {
        let text = text.to_lowercase();
        WAY_BACK.iter().any(|w| text.contains(w))
    };
    has(&item.name)
        || item.rules.iter().any(|r| match r {
            Rule::Files(f) => has(&f.folder) || f.names.iter().any(|n| has(n)),
            Rule::Registry { key, value } => {
                has(&key.to_string()) || value.as_deref().is_some_and(has)
            }
            Rule::InFile { path, .. } => has(path),
        })
}

/// Whether the item may delete what the person made or was sent: it deletes in their own folders or
/// everything a Store app keeps, or a name in it has a word for conversations, mail, unfinished
/// downloads or unsaved work.
fn deletes_own_files(item: &Item) -> bool {
    let has = |text: &str| {
        let text = text.to_lowercase();
        OWN.iter().any(|w| text.contains(w))
    };
    let talks = |text: &str| {
        let text = text.to_lowercase();
        TALK.iter().any(|w| text.contains(w))
    };
    let logs = |text: &str| {
        let text = text.to_lowercase();
        text.contains("log") || text.contains("history")
    };
    has(&item.name)
        || item.rules.iter().any(|r| match r {
            Rule::Files(f) => {
                in_an_own_folder(f)
                    || takes_an_apps_data(f)
                    || has(&format!("{}\\", f.folder))
                    || f.names.iter().any(|n| has(n))
                    || ((talks(&item.name) || talks(&f.folder))
                        && (logs(&f.folder) || f.names.iter().any(|n| logs(n))))
            }
            Rule::InFile { path, .. } => has(path),
            Rule::Registry { .. } => false,
        })
}

/// Whether a rule deletes everything a Store app keeps for itself, whatever the files are called:
/// its whole `LocalState` or `RoamingState` (alarms, notes, drafts, sign-ins), its whole `LocalCache`
/// (where Windows puts the `AppData` of a desktop program from the Store, in `Local` and `Roaming`),
/// or its whole folder in `Packages`. Wildcards count as the names they match.
fn takes_an_apps_data(rule: &FileRule) -> bool {
    let every = |name: &str| name.contains('*') && name.chars().all(|c| "*?".contains(c));
    // No name means every name.
    if !(rule.names.is_empty() || rule.names.iter().any(|n| every(n))) {
        return false;
    }
    let folder = rule.folder.to_lowercase().replace('/', "\\");
    let names: Vec<&str> = folder.split('\\').filter(|n| !n.is_empty()).collect();
    let Some(at) = names.iter().position(|n| *n == "packages") else {
        return false;
    };
    if !matches!(
        names[..at],
        ["%localappdata%"] | [.., "appdata", "local"] | [.., "local settings", "application data"]
    ) {
        return false;
    }
    // What is below the app's own folder.
    let Some((state, below)) = names[at + 1..].get(1..).and_then(|n| n.split_first()) else {
        return rule.recurse;
    };
    let is = |mask: &str, names: &[&str]| {
        let mask = Glob::parse(mask, rule.dialect);
        names.iter().any(|n| mask.matches(n))
    };
    let whole = |names: &[&str]| names.iter().all(|n| every(n));
    (is(state, &["localstate", "roamingstate", "localcache"]) && whole(below))
        || (is(state, &["localcache"])
            && matches!(below, [sub, rest @ ..] if is(sub, &["local", "roaming"]) && whole(rest)))
}

/// Whether a rule's folder is, or can be, in one of the person's own folders. A `Downloads`
/// folder counts wherever it is: some programs download into their own.
fn in_an_own_folder(rule: &FileRule) -> bool {
    let folder = rule.folder.to_lowercase().replace('/', "\\");
    let names: Vec<&str> = folder.split('\\').filter(|n| !n.is_empty()).collect();
    let Some((root, below)) = names.split_first() else {
        return false;
    };
    if below.contains(&"downloads") {
        return true;
    }
    let account = match *root {
        "%documents%" | "%music%" | "%pictures%" | "%video%" => return true,
        "%userprofile%" | "%public%" => below,
        "%systemdrive%" => match below {
            ["users" | "documents and settings", _, below @ ..] => below,
            _ => return false,
        },
        _ => return false,
    };
    match account {
        // The account's folder with everything in it.
        [] => rule.recurse,
        // Any folder of the account.
        ["*", ..] => true,
        _ => account.iter().any(|n| OWN_FOLDERS.contains(n)),
    }
}

/// Where a Store app's `TempState` is left out, leaves out its ordinary temporary folder too:
/// `AC\Temp`, which lies in the `AC` that the entries empty. What an app puts in which of the two
/// isn't documented.
fn leave_ordinary_temp(item: &mut Item) {
    let temps: Vec<Exclude> = item
        .excludes
        .iter()
        .filter_map(|e| match e {
            Exclude::Tree { folder, .. } | Exclude::Files { folder, .. } => {
                folder.strip_suffix(r"\TempState")
            }
            Exclude::Registry { .. } => None,
        })
        .map(|app| Exclude::Tree {
            folder: format!(r"{app}\AC\Temp"),
            names: Vec::new(),
        })
        .collect();
    item.excludes.extend(temps);
}

/// Takes the rules read from `lines` out of `item` and has it exclude what each would delete.
/// `false`, and the item as it was, when a line isn't there, can't be excluded, or was the last.
fn leave_out(item: &mut Item, lines: &[&str]) -> bool {
    let mut left = item.clone();
    for line in lines {
        let Some(at) = left.lines.iter().position(|l| l == line) else {
            return false;
        };
        left.lines.remove(at);
        left.excludes.push(match left.rules.remove(at) {
            Rule::Files(FileRule {
                folder,
                names,
                recurse,
                ..
            }) => {
                if recurse {
                    Exclude::Tree { folder, names }
                } else {
                    Exclude::Files { folder, names }
                }
            }
            Rule::Registry { key, value } => Exclude::Registry { key, value },
            Rule::InFile { .. } => return false,
        });
    }
    if left.rules.is_empty() {
        return false;
    }
    leave_ordinary_temp(&mut left);
    *item = left;
    true
}

/// The files Windows keeps beside a registry hive (`settings.dat`): its newest changes, which aren't
/// in the hive yet. By the names a hive has: `.dat` or `.hve`, one of Windows' own without an
/// ending, or Visual Studio's own hive.
pub const HIVE_LOGS: &[&str] = &[
    "*.dat.LOG*",
    "*.hve.LOG*",
    "SYSTEM.LOG?",
    "SOFTWARE.LOG?",
    "SAM.LOG?",
    "SECURITY.LOG?",
    "DEFAULT.LOG?",
    "COMPONENTS.LOG?",
    "DRIVERS.LOG?",
    "BBI.LOG?",
    "ELAM.LOG?",
    "privateregistry.bin.LOG*",
    "*.TM.blf",
    "*.regtrans-ms",
];

/// Whether `rule`'s names take a hive's logs and not the hive: `*.log*` is meant for logs, and
/// takes `settings.dat.LOG1` too.
fn cuts_a_hive(rule: &FileRule) -> bool {
    let masks: Vec<Glob> = rule
        .names
        .iter()
        .map(|n| Glob::parse(n, rule.dialect))
        .collect();
    let takes = |name: &str| masks.is_empty() || masks.iter().any(|m| m.matches(name));
    [
        "settings.dat.LOG1",
        "settings.dat.LOG2",
        "settings.dat{0a}.TM.blf",
        "settings.dat{0a}.TMContainer1.regtrans-ms",
    ]
    .iter()
    .any(|log| takes(log))
        && !takes("settings.dat")
}

/// Has `item` leave the logs of hives where one of its rules would take them alone: without them
/// the hive is half a database.
fn keep_hives_whole(item: &mut Item) {
    let names: Vec<String> = HIVE_LOGS.iter().map(|n| n.to_string()).collect();
    for rule in &item.rules {
        if let Rule::Files(f) = rule
            && cuts_a_hive(f)
        {
            let (folder, names) = (f.folder.clone(), names.clone());
            item.excludes.push(if f.recurse {
                Exclude::Tree { folder, names }
            } else {
                Exclude::Files { folder, names }
            });
        }
    }
}

/// Sorts `items`: gives each its kind and, where something is lost, our sentence as its warning
/// (in place of the definition's own). Returns the offered ones and the others apart, so that
/// nothing that looks an item up among the offered can reach one that isn't. The rules to leave out
/// of an item go here, once: whoever gets the item gets it without them. So do the logs of
/// registry hives ([`HIVE_LOGS`]), for every item, read or not.
pub(crate) fn sort(items: Vec<Item>) -> (Vec<Item>, Vec<Item>) {
    items
        .into_iter()
        .map(|mut item| {
            let sorted = of(&item);
            item.kind = sorted.kind;
            item.min_age = sorted.min_age;
            item.unread = lookup(&item.id).is_none();
            let without = left_out(&item.id);
            if !without.is_empty() && !leave_out(&mut item, without) {
                item.kind = ItemKind::NotOffered;
                item.unread = true;
            }
            keep_hives_whole(&mut item);
            item.warning = match item.kind {
                ItemKind::NotOffered => item.warning,
                _ => (!sorted.why.is_empty()).then(|| sorted.why.to_string()),
            };
            item
        })
        .partition(|item| item.kind != ItemKind::NotOffered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_cannot_be_read_or_sorts_twice_is_a_problem() {
        let mut out = Sorting {
            by_id: HashMap::new(),
            without: HashMap::new(),
            problems: Vec::new(),
        };
        read(
            "x.txt",
            "# a comment\n[a/b]\none = safe\ntwo = loses: It goes.\nthree = loses\nfour\none = safe\n\
             five = safe: It is large.\nsix = safe after a day: Older ones.\n",
            &mut out,
        );
        assert_eq!(out.by_id["a/b/one"].kind, ItemKind::Safe);
        assert_eq!(out.by_id["a/b/two"].why, "It goes.");
        let five = out.by_id["a/b/five"];
        assert_eq!((five.kind, five.min_age), (ItemKind::Safe, None));
        assert_eq!(five.why, "It is large.");
        let six = out.by_id["a/b/six"];
        assert_eq!((six.kind, six.min_age), (ItemKind::Safe, Some(SETTLED)));
        assert_eq!(out.by_id.len(), 4);
        assert_eq!(
            out.problems,
            [
                "x.txt:5: three = loses",
                "x.txt:6: four",
                "x.txt:7: sorted twice: one"
            ]
        );
    }

    #[test]
    fn what_nobody_sorted_is_never_safe() {
        let xml = r#"<cleaner id="x"><label>X</label><option id="cache"><label>Cache</label>
            <action command="delete" search="file" path="%AppData%\X\a"/></option></cleaner>"#;
        let new = crate::cleanerml::parse(Source::BleachBit, "x.xml", xml).unwrap();
        assert_eq!(of(&new.items[0]).kind, ItemKind::NotOffered);
        let ini = "[A *]\nFileKey1=%AppData%\\A|*.log\n\
                   [B *]\nFileKey1=%AppData%\\B\\Quarantine|*\n\
                   [C *]\nFileKey1=%AppData%\\C|*.log;Book.BAK\n\
                   [D Backups *]\nFileKey1=%AppData%\\D|*\n\
                   [E *]\nRegKey1=HKCU\\Software\\E\\Undo\n";
        let kinds: Vec<ItemKind> = crate::winapp2::parse("x.ini", ini)
            .items
            .iter()
            .map(|i| of(i).kind)
            .collect();
        use ItemKind::{Loses, NotOffered};
        assert_eq!(
            kinds,
            [Loses, NotOffered, NotOffered, NotOffered, NotOffered]
        );
    }

    /// The files of a browser or mail program that hold saved passwords, or the keys that open
    /// them and encrypted mail: an unread entry that names one isn't offered.
    #[test]
    fn an_unread_entry_that_names_passwords_or_keys_is_not_offered() {
        let sorted = |names: &str| {
            let ini = format!("[A *]\nFileKey1=%AppData%\\A\\Profiles\\*|{names}\n");
            of(&crate::winapp2::parse("x.ini", &ini).items[0])
        };
        for own in [
            "key3.db",
            "key4.db",
            "logins.json",
            "signons.sqlite",
            "cert8.db",
            "cert9.db",
            "KEY4.DB",
            "cache.txt;cert9.db;x.json",
            "key*.db",
            "cert?.db",
            "logins*",
        ] {
            assert_eq!(sorted(own).kind, ItemKind::NotOffered, "{own}");
            assert_eq!(sorted(own).why, KEYS_UNREAD, "{own}");
        }
        for other in [
            "*.db",
            "*.json",
            "log*",
            "*log*.*",
            "hotkey.db",
            "logins.log",
            "places.sqlite",
        ] {
            assert_eq!(sorted(other).kind, ItemKind::Loses, "{other}");
        }
    }

    /// An unread entry that deletes in the person's own folders, or conversations, mail or
    /// unfinished downloads anywhere, isn't offered; one that only sounds like it is.
    #[test]
    fn an_unread_entry_that_may_delete_the_persons_files_is_not_offered() {
        let kind = |keys: &str| {
            let ini = format!("[A *]\n{keys}\n");
            of(&crate::winapp2::parse("x.ini", &ini).items[0]).kind
        };
        for own in [
            r"FileKey1=%UserProfile%\Documents\A|*.log",
            r"FileKey1=%UserProfile%\Videos\A Movies|*|RECURSE",
            r"FileKey1=%UserProfile%\Desktop|A_log.txt",
            r"FileKey1=%UserProfile%\Saved Games\A|*",
            r"FileKey1=%Public%\Documents\A|*",
            r"FileKey1=%Documents%\A|*",
            r"FileKey1=%SystemDrive%\Users\*\Pictures|*.tmp",
            r"FileKey1=%UserProfile%|*.tmp|RECURSE",
            r"FileKey1=%UserProfile%\*|*.a.log|RECURSE",
            r"FileKey1=%ProgramFiles%\A\downloads|*",
            r"FileKey1=%AppData%\A\Chat Logs|*",
            r"FileKey1=%AppData%\A\chats|*",
            r"FileKey1=%AppData%\A\Inbox|*",
            r"FileKey1=%AppData%\A|*.eml",
            r"FileKey1=%AppData%\A\incomplete|*",
            r"FileKey1=%AppData%\A|*.crdownload",
            r"FileKey1=%LocalAppData%\A\TabState|*.bin",
            r"FileKey1=%AppData%\A\Drafts|*",
            r"FileKey1=%AppData%\A\AutoSave|*",
            r"FileKey1=%AppData%\A|session.xml",
            r"FileKey1=%AppData%\A\Notes|*",
            r"FileKey1=%AppData%\A\Downloading|*",
            r"FileKey1=%AppData%\A\Partial|*",
            r"FileKey1=%AppData%\A|*.db-shm;*.db-wal",
            r"FileKey1=%AppData%\SomeChat\Logs|*",
            r"FileKey1=%AppData%\A Messenger|*.log",
            r"FileKey1=%AppData%\A\autorec|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|*.*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState\*|*",
            r"FileKey1=%LocalAppData%\Packages\A*\RoamingState|*|REMOVESELF",
            r"FileKey1=%LocalAppData%\Packages\A_x|*|RECURSE",
            r"FileKey1=%SystemDrive%\Users\*\AppData\Local\Packages\A_x\LocalState|*",
            r"FileKey1=%UserProfile%\Local Settings\Application Data\Packages\A_x\LocalState|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\*|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\Local*|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\*State|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalSt?te|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState\*\*|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|?*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|**",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|*;*.log",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|*.log;*",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalCache|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalCache\Local|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalCache\Roaming\*|*",
            r"FileKey1=%UserProfile%\.A\system\caches|*",
        ] {
            assert_eq!(kind(own), ItemKind::NotOffered, "{own}");
        }
        for other in [
            r"FileKey1=%UserProfile%\.a\cache|*",
            r"FileKey1=%UserProfile%|.a_history",
            r"FileKey1=%AppData%\A\Documents|recent.xml",
            r"FileKey1=%ProgramData%\A\Logs|*",
            r"FileKey1=%AppData%\SomeChat\Cache|*",
            r"FileKey1=%AppData%\DraftSight|plot.tmp",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState|*.log",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalState\Cache|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\TempState|*|REMOVESELF",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalCache\*Cache|*|RECURSE",
            r"FileKey1=%LocalAppData%\Packages\A_x\LocalCache\Roaming\A\Logs|*",
            r"FileKey1=%LocalAppData%\Packages\A_x\*\Logs|*",
            r"FileKey1=%LocalAppData%\Packages\A_x|*.log|RECURSE",
            r"FileKey1=%LocalAppData%\A\packages\SquirrelTemp|*|REMOVESELF",
            r"FileKey1=%LocalAppData%\A\LocalState|*",
            r"RegKey1=HKCU\Software\A|LastChatRoom",
        ] {
            assert_eq!(kind(other), ItemKind::Loses, "{other}");
        }
    }

    const LINES: [&str; 4] = [
        r"FileKey1=%AppData%\A|*|RECURSE",
        r"FileKey2=%AppData%\A\Shots|*.png",
        r"FileKey3=%AppData%\A\Saves|*|REMOVESELF",
        r"RegKey1=HKCU\Software\A\Lists|Best",
    ];

    fn entry(name: &str, lines: &[&str]) -> Item {
        let ini = format!("[{name} *]\n{}\n", lines.join("\n"));
        crate::winapp2::parse("x.ini", &ini).items.remove(0)
    }

    #[test]
    fn masks_that_take_a_hives_logs_without_the_hive_leave_them() {
        let left = |rule: &str| {
            let mut item = entry("A", &[rule]);
            keep_hives_whole(&mut item);
            item.excludes
        };
        for cut in [
            r"FileKey1=%AppData%\A|*.log*",
            r"FileKey1=%AppData%\A|a.txt;*.LOG?",
            r"FileKey1=%AppData%\A|*.log2",
            r"FileKey1=%AppData%\A|*.TM.blf",
            r"FileKey1=%AppData%\A|*.regtrans-ms",
        ] {
            let left = left(cut);
            let [Exclude::Files { folder, names }] = &left[..] else {
                panic!("{cut}: {left:?}");
            };
            assert_eq!(folder, r"%AppData%\A", "{cut}");
            assert!(names.iter().eq(HIVE_LOGS), "{cut}");
        }
        assert!(matches!(
            left(r"FileKey1=%AppData%\A|*.log*|RECURSE")[..],
            [Exclude::Tree { .. }]
        ));
        for whole in [
            r"FileKey1=%AppData%\A|*",
            r"FileKey1=%AppData%\A|*.log",
            r"FileKey1=%AppData%\A|settings.dat*",
            r"FileKey1=%AppData%\A|*.dat;*.log*",
            r"RegKey1=HKCU\Software\A",
        ] {
            assert_eq!(left(whole).len(), 0, "{whole}");
        }
    }

    #[test]
    fn a_hives_logs_are_told_by_their_names() {
        let is_one = |name: &str| {
            HIVE_LOGS
                .iter()
                .any(|m| Glob::parse(m, crate::pattern::Dialect::Winapp2).matches(name))
        };
        for log in [
            "settings.dat.LOG1",
            "User.dat.LOG2",
            "NTUSER.DAT.LOG",
            "ntuser.dat.log1",
            "Amcache.hve.LOG1",
            "SOFTWARE.LOG2",
            "privateregistry.bin.LOG1",
            "NTUSER.DAT{0a}.TM.blf",
            "NTUSER.DAT{0a}.TMContainer00000000000000000001.regtrans-ms",
        ] {
            assert!(is_one(log), "{log}");
        }
        for other in [
            "settings.dat",
            "app.log",
            "app.log1",
            "data.log",
            "SOFTWARE.log.txt",
        ] {
            assert!(!is_one(other), "{other}");
        }
    }

    #[test]
    fn a_rule_left_out_is_read_below_its_entry_only() {
        let mut out = Sorting {
            by_id: HashMap::new(),
            without: HashMap::new(),
            problems: Vec::new(),
        };
        read(
            "x.txt",
            "[winapp2]\n  without FileKey1=a\nA = safe: B stays.\n  without FileKey2=b|c = d\n  \
             without RegKey1=e\nB = not offered: b.\n  without FileKey3=f\n[c]\n  without FileKey4=g\n",
            &mut out,
        );
        assert_eq!(out.without["winapp2/A"], ["FileKey2=b|c = d", "RegKey1=e"]);
        assert_eq!(out.without.len(), 1);
        assert_eq!(
            out.problems,
            [
                "x.txt:2: without FileKey1=a",
                "x.txt:7: without FileKey3=f",
                "x.txt:9: without FileKey4=g"
            ]
        );
    }

    #[test]
    fn a_rule_left_out_becomes_what_the_item_excludes() {
        let mut item = entry("A", &LINES);
        assert!(leave_out(&mut item, &[LINES[3], LINES[1], LINES[2]]));
        assert_eq!(item.lines, [LINES[0]]);
        assert_eq!(item.rules, entry("A", &LINES[..1]).rules);
        assert_eq!(
            item.excludes,
            [
                Exclude::Registry {
                    key: crate::RegKey::parse(r"HKCU\Software\A\Lists").unwrap(),
                    value: Some("Best".into())
                },
                Exclude::Files {
                    folder: r"%AppData%\A\Shots".into(),
                    names: vec!["*.png".into()]
                },
                Exclude::Tree {
                    folder: r"%AppData%\A\Saves".into(),
                    names: vec![]
                },
            ]
        );
    }

    #[test]
    fn a_rule_that_is_not_there_word_for_word_leaves_the_item_alone() {
        for (lines, without) in [
            // Renumbered: the same rule has another number, and its number another rule.
            (
                vec![LINES[0], r"FileKey2=%AppData%\A\Saves|*|REMOVESELF"],
                vec![LINES[2]],
            ),
            // Its text changed.
            (
                vec![LINES[0], r"FileKey2=%AppData%\A\Shots|*.jpg"],
                vec![LINES[1]],
            ),
            // One of two is there.
            (vec![LINES[0], LINES[1]], vec![LINES[1], LINES[2]]),
            // Nothing would be left.
            (vec![LINES[1]], vec![LINES[1]]),
        ] {
            let mut item = entry("A", &lines);
            let before = item.clone();
            assert!(!leave_out(&mut item, &without), "{without:?}");
            assert_eq!(item.rules, before.rules);
            assert_eq!(item.excludes, before.excludes);
        }
    }

    /// Also in a running app, where no fingerprint is looked at.
    #[test]
    fn an_entry_whose_left_out_rule_moved_is_not_offered() {
        let without = left_out("winapp2/Fortnite");
        assert_eq!(without.len(), 1);
        let other = r"FileKey1=%LocalAppData%\FortniteGame\Saved\Logs|*";
        let (offered, not) = sort(vec![entry("Fortnite", &[other, without[0]])]);
        assert!(not.is_empty());
        assert_eq!(offered[0].lines, [other]);
        assert!(!offered[0].unread);
        let moved = without[0].replace("FileKey2", "FileKey3");
        let (offered, not) = sort(vec![entry("Fortnite", &[other, &moved])]);
        assert!(offered.is_empty());
        assert!(not[0].unread);
        assert_eq!(not[0].kind, ItemKind::NotOffered);
    }
}
