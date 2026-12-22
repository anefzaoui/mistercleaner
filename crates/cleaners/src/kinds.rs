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
//! - `safe`: a cache, a log or a temporary file, which comes back by itself.
//! - `loses: <sentence>`: the person loses something. Offered, never ticked by default; the
//!   sentence says what goes, and Run Cleaner asks first.
//! - `not offered: <reason>`: a way back to something the person made, or a security program's.
//!   Never shown, never analyzed; the reason is for whoever reads the file.
//!
//! What nobody has sorted is never taken for safe: an option of a CleanerML file isn't offered
//! (a test fails until it is sorted), and one of Winapp2's thousands of entries is a loss with a
//! general sentence, or isn't offered when it may delete a way back ([`WAY_BACK`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::model::{Item, Rule};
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
    /// What is lost, or why it isn't offered; empty for a safe one.
    pub why: &'static str,
}

/// The sorting files: name and text.
const FILES: &[(&str, &str)] = &[
    ("bleachbit.txt", include_str!("../kinds/bleachbit.txt")),
    ("cleanerml.txt", include_str!("../kinds/cleanerml.txt")),
    ("winapp2.txt", include_str!("../kinds/winapp2.txt")),
    ("page.txt", include_str!("../kinds/page.txt")),
];

/// The sentence of a Winapp2 entry nobody has read.
pub const UNREAD: &str =
    "Nobody has checked this entry yet: it may delete lists, sign-ins, settings or saved files.";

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
    "deleted items",
    "debug saves",
    r"\auto\prev",
    "$recycle.bin",
    "trash",
];

/// The sorting, read once: each item by id, and the lines that couldn't be read.
struct Sorting {
    by_id: HashMap<String, Sorted>,
    problems: Vec<String>,
}

fn sorting() -> &'static Sorting {
    static SORTING: OnceLock<Sorting> = OnceLock::new();
    SORTING.get_or_init(|| {
        let mut all = Sorting {
            by_id: HashMap::new(),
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
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
            continue;
        }
        let sorted = line
            .split_once(" = ")
            .and_then(|(name, what)| Some((name, sorted(what)?)));
        match sorted {
            Some((name, sorted)) => {
                if out
                    .by_id
                    .insert(format!("{section}/{name}"), sorted)
                    .is_some()
                {
                    out.problems
                        .push(format!("{file}:{}: sorted twice: {name}", n + 1));
                }
            }
            None => out.problems.push(format!("{file}:{}: {line}", n + 1)),
        }
    }
}

fn sorted(what: &'static str) -> Option<Sorted> {
    if what == "safe" {
        return Some(Sorted {
            kind: ItemKind::Safe,
            why: "",
        });
    }
    let (kind, why) = what.split_once(": ")?;
    let kind = match kind {
        "loses" => ItemKind::Loses,
        "not offered" => ItemKind::NotOffered,
        _ => return None,
    };
    Some(Sorted { kind, why })
}

/// How a person sorted item `id` (a definition's, or `page/<group>/<label>` for one of the
/// page's own items without one); none: nobody has.
pub fn lookup(id: &str) -> Option<Sorted> {
    sorting().by_id.get(id).copied()
}

/// Every sorted id.
pub fn ids() -> impl Iterator<Item = &'static str> {
    sorting().by_id.keys().map(String::as_str)
}

/// The sorting files' lines that couldn't be read, or that sort an item twice.
pub fn problems() -> &'static [String] {
    &sorting().problems
}

/// What `item` is: as a person sorted it, else the careful answer for its source.
pub fn of(item: &Item) -> Sorted {
    lookup(&item.id).unwrap_or_else(|| {
        if item.source != Source::Winapp2 {
            Sorted {
                kind: ItemKind::NotOffered,
                why: "nobody has sorted it",
            }
        } else if names_a_way_back(item) {
            Sorted {
                kind: ItemKind::NotOffered,
                why: "it may delete a way back, and nobody has read it",
            }
        } else {
            Sorted {
                kind: ItemKind::Loses,
                why: UNREAD,
            }
        }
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

/// Sorts `items`: gives each its kind and, where something is lost, our sentence as its warning
/// (in place of the definition's own). Returns the offered ones and the others apart, so that
/// nothing that looks an item up among the offered can reach one that isn't.
pub(crate) fn sort(items: Vec<Item>) -> (Vec<Item>, Vec<Item>) {
    items
        .into_iter()
        .map(|mut item| {
            let sorted = of(&item);
            item.kind = sorted.kind;
            if sorted.kind == ItemKind::Loses {
                item.warning = Some(sorted.why.to_string());
            }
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
            problems: Vec::new(),
        };
        read(
            "x.txt",
            "# a comment\n[a/b]\none = safe\ntwo = loses: It goes.\nthree = loses\nfour\none = safe\n",
            &mut out,
        );
        assert_eq!(out.by_id["a/b/one"].kind, ItemKind::Safe);
        assert_eq!(out.by_id["a/b/two"].why, "It goes.");
        assert_eq!(out.by_id.len(), 2);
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
}
