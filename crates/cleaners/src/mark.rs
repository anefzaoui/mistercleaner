//! A mark of what a person agreed to when they ticked an item of Custom Clean: what the page said
//! goes with it, and what it deletes. A saved tick on an item that loses something counts only while
//! the mark is the same (#19), so one that comes to delete more, or to lose something else, starts
//! unticked.
//!
//! **The form is fixed.** It doesn't depend on the order of rules or names, on Mister Cleaner's
//! version, or on how Rust hashes or prints. Changing it unticks everybody's boxes. It is the first
//! 8 bytes of the SHA-256, in lower-case hex, of this text (UTF-8), its parts one after the other
//! with nothing between them. An item that does nothing yet (no definition, no code of ours) has the
//! word [`NOTHING`] for a mark instead.
//!
//! - a *text* is its length in bytes, `:`, then itself (`4:MRUs`); one that isn't there is `-`;
//! - a *set* is how many there are, `(`, each of them sorted by its bytes, `)`;
//! - the whole: `mcl-tick 1`, then the texts for the state (`safe`, `loses` or `unread`), the
//!   sentence the page says, and the word of our own code ([`crate::page::OWN_CODE`]), then the set
//!   of its definitions;
//! - a definition: `D`, the text for its least age in seconds, the set of its rules, the set of
//!   what it leaves alone, and `S` when it takes only shortcuts that lead nowhere; or `?` and its id's text when there is none by that id;
//! - a rule for files: `F`, the texts for the folder and for how its patterns are read
//!   (`cleanerml`, `winapp2`), the set of the names' texts, then texts: `recurse` or none; the
//!   folders that go too (`matching`, `subfolders`, `self`) or none; `file` or `folder` or none;
//!   the filters `regex`, `nregex`, `wholeregex`, `nwholeregex`; `truncate` or none;
//! - a rule for the registry: `R`, the texts for the key (`HKCU\...`) and the value;
//! - a rule for an edit in a file: `I`, the texts for the command, the path and the details;
//! - what is left alone: `f` (files in a folder) or `t` (all below it) with the folder's text and
//!   the set of the names' texts, or `r` with the texts for the key and the value.

use sha2::{Digest, Sha256};

use crate::model::{EntryKind, Exclude, FileRule, FolderPolicy, Item, RegexFilter, Rule};
use crate::pattern::Dialect;
use crate::registry::RegKey;

/// What an item is to the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Safe,
    Loses,
    /// Nobody has read what it deletes.
    Unread,
}

/// What the person sees, and what is behind it.
#[derive(Clone, Debug)]
pub struct Agreed<'a> {
    pub state: State,
    /// What the page says goes with it, or is good to know: as our definitions have it, never a
    /// translation, or a change of the language would untick boxes.
    pub sentence: Option<&'a str>,
    /// What Mister Cleaner's own code does for it ([`crate::page::own_code`]).
    pub own_code: Option<&'a str>,
    /// The definitions that do its job; the id of one that isn't there.
    pub definitions: Vec<Result<&'a Item, &'a str>>,
}

/// The mark of an item that does nothing yet: a tick it gets is for nothing it may do later.
pub const NOTHING: &str = "nothing";

/// The mark: 16 characters, or [`NOTHING`].
pub fn mark(agreed: &Agreed) -> String {
    if agreed.definitions.is_empty() && agreed.own_code.is_none() {
        return NOTHING.to_owned();
    }
    let hash = Sha256::digest(whole(agreed));
    hash.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Whether `text` can be the mark of an item that does something.
pub fn is_mark(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn whole(agreed: &Agreed) -> String {
    let Agreed {
        state,
        sentence,
        own_code,
        definitions,
    } = agreed;
    let state = match state {
        State::Safe => "safe",
        State::Loses => "loses",
        State::Unread => "unread",
    };
    let definitions = definitions.iter().map(|d| match d {
        Ok(item) => definition(item),
        Err(id) => format!("?{}", text(id)),
    });
    [
        "mcl-tick 1".to_owned(),
        text(state),
        maybe(*sentence),
        maybe(*own_code),
        set(definitions),
    ]
    .concat()
}

fn text(s: &str) -> String {
    format!("{}:{s}", s.len())
}

fn maybe(s: Option<&str>) -> String {
    s.map_or_else(|| "-".to_owned(), text)
}

fn set(all: impl Iterator<Item = String>) -> String {
    let mut all: Vec<String> = all.collect();
    all.sort_unstable();
    format!("{}({})", all.len(), all.concat())
}

fn names(names: &[String]) -> String {
    set(names.iter().map(|n| text(n)))
}

fn key(key: &RegKey) -> String {
    text(&format!("{}\\{}", key.hive.short(), key.path))
}

fn definition(item: &Item) -> String {
    let age = item.min_age.map(|age| age.as_secs().to_string());
    [
        "D".to_owned(),
        maybe(age.as_deref()),
        set(item.rules.iter().map(rule)),
        set(item.excludes.iter().map(exclude)),
        // Nothing otherwise: the marks from before it stay the same.
        if item.only_dead_shortcuts { "S" } else { "" }.to_owned(),
    ]
    .concat()
}

// Every field is named, so that a new one can't be left out unseen.
fn rule(rule: &Rule) -> String {
    match rule {
        Rule::Files(files) => file_rule(files),
        Rule::Registry { key: k, value } => format!("R{}{}", key(k), maybe(value.as_deref())),
        Rule::InFile {
            command,
            path,
            details,
        } => format!("I{}{}{}", text(command), text(path), text(details)),
    }
}

fn file_rule(rule: &FileRule) -> String {
    let FileRule {
        folder,
        names: taken,
        recurse,
        folders,
        only,
        filter,
        truncate,
        dialect,
    } = rule;
    let RegexFilter {
        regex,
        nregex,
        wholeregex,
        nwholeregex,
    } = filter;
    let dialect = match dialect {
        Dialect::CleanerMl => "cleanerml",
        Dialect::Winapp2 => "winapp2",
    };
    let folders = match folders {
        FolderPolicy::Keep => None,
        FolderPolicy::Matching => Some("matching"),
        FolderPolicy::Subfolders => Some("subfolders"),
        FolderPolicy::SubfoldersAndSelf => Some("self"),
    };
    let only = only.map(|only| match only {
        EntryKind::File => "file",
        EntryKind::Folder => "folder",
    });
    [
        "F".to_owned(),
        text(folder),
        text(dialect),
        names(taken),
        maybe(recurse.then_some("recurse")),
        maybe(folders),
        maybe(only),
        maybe(regex.as_deref()),
        maybe(nregex.as_deref()),
        maybe(wholeregex.as_deref()),
        maybe(nwholeregex.as_deref()),
        maybe(truncate.then_some("truncate")),
    ]
    .concat()
}

fn exclude(exclude: &Exclude) -> String {
    match exclude {
        Exclude::Files { folder, names: n } => format!("f{}{}", text(folder), names(n)),
        Exclude::Tree { folder, names: n } => format!("t{}{}", text(folder), names(n)),
        Exclude::Registry { key: k, value } => format!("r{}{}", key(k), maybe(value.as_deref())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(lines: &str) -> Item {
        let ini = format!("[A *]\nLangSecRef=3024\nDetectFile=%AppData%\\A\n{lines}");
        crate::winapp2::parse("a.ini", &ini).items.remove(0)
    }

    fn agreed<'a>(items: &'a [Item]) -> Agreed<'a> {
        Agreed {
            state: State::Loses,
            sentence: Some("Its options go."),
            own_code: None,
            definitions: items.iter().map(Ok).collect(),
        }
    }

    const FORM: &str = "mcl-tick 15:loses15:Its options go.-1(D-2(F11:%AppData%\\A7:winapp2\
        2(5:*.ini5:*.log)7:recurse-------R15:HKCU\\Software\\A3:MRU)1(f11:%AppData%\\A1(8:keep.ini)))";
    const MARK: &str = "641e61310d8cf52d";

    const LINES: &str = "FileKey1=%AppData%\\A|*.log;*.ini|RECURSE\n\
                         RegKey1=HKCU\\Software\\A|MRU\n\
                         ExcludeKey1=FILE|%AppData%\\A\\|keep.ini\n";

    /// The form of the module's description, worked out by hand and hashed by another program. If
    /// this fails, everybody's saved ticks would be lost: put the form back.
    #[test]
    fn the_form_never_changes() {
        let items = [item(LINES)];
        let form = whole(&agreed(&items));
        assert_eq!(form, FORM);
        assert_eq!(mark(&agreed(&items)), MARK);
        let nothing = Agreed {
            state: State::Safe,
            sentence: None,
            own_code: None,
            definitions: vec![],
        };
        assert_eq!(whole(&nothing), "mcl-tick 14:safe--0()");
        assert_eq!(mark(&nothing), NOTHING);
    }

    /// Whatever is deleted, or left alone, or said, is in the mark.
    #[test]
    fn each_difference_gives_another_mark() {
        let base = item(LINES);
        let mut all = vec![mark(&agreed(std::slice::from_ref(&base)))];
        let mut add = |change: &dyn Fn(&mut Item)| {
            let mut other = base.clone();
            change(&mut other);
            all.push(mark(&agreed(&[other])));
        };
        fn files(i: &mut Item) -> &mut FileRule {
            match &mut i.rules[0] {
                Rule::Files(f) => f,
                _ => unreachable!(),
            }
        }
        add(&|i| files(i).folder.push('x'));
        add(&|i| files(i).names.push("*.dat".into()));
        add(&|i| files(i).names.clear());
        add(&|i| files(i).names = vec!["*.log*.ini".into()]);
        add(&|i| files(i).recurse = false);
        add(&|i| files(i).folders = FolderPolicy::Matching);
        add(&|i| files(i).folders = FolderPolicy::Subfolders);
        add(&|i| files(i).folders = FolderPolicy::SubfoldersAndSelf);
        add(&|i| files(i).only = Some(EntryKind::File));
        add(&|i| files(i).only = Some(EntryKind::Folder));
        add(&|i| files(i).filter.regex = Some("a".into()));
        add(&|i| files(i).filter.nregex = Some("a".into()));
        add(&|i| files(i).filter.wholeregex = Some("a".into()));
        add(&|i| files(i).filter.nwholeregex = Some("a".into()));
        add(&|i| files(i).truncate = true);
        add(&|i| files(i).dialect = Dialect::CleanerMl);
        add(&|i| i.min_age = Some(std::time::Duration::from_secs(86_400)));
        add(&|i| {
            i.rules.pop();
        });
        add(&|i| i.excludes.clear());
        add(&|i| match &mut i.rules[1] {
            Rule::Registry { value, .. } => *value = None,
            _ => unreachable!(),
        });
        add(&|i| {
            i.excludes = vec![Exclude::Tree {
                folder: "%AppData%\\A".into(),
                names: vec!["keep.ini".into()],
            }];
        });
        let edit = |command: &str, path: &str, details: &str| Rule::InFile {
            command: command.into(),
            path: path.into(),
            details: details.into(),
        };
        add(&|i| i.rules.push(edit("json", "ab", "")));
        add(&|i| i.rules.push(edit("json", "a", "b")));
        let one = std::slice::from_ref(&base);
        let mut say = |change: &dyn Fn(&mut Agreed)| {
            let mut other = agreed(one);
            change(&mut other);
            all.push(mark(&other));
        };
        say(&|a| a.state = State::Safe);
        say(&|a| a.state = State::Unread);
        say(&|a| a.sentence = None);
        say(&|a| a.sentence = Some(""));
        say(&|a| a.own_code = Some("empties the clipboard"));
        say(&|a| a.definitions.clear());
        say(&|a| a.definitions.push(Err("gone")));
        let different: std::collections::HashSet<&String> = all.iter().collect();
        assert_eq!(different.len(), all.len());
        assert!(all.iter().all(|m| is_mark(m) || m == NOTHING), "{all:?}");
        assert_eq!(all.iter().filter(|m| *m == NOTHING).count(), 1);
        assert!(!is_mark(NOTHING) && !is_mark("0123456789ABCDEF") && !is_mark(""));
    }

    /// The order definitions, rules, names and exclusions stand in says nothing.
    #[test]
    fn another_order_is_the_same() {
        let mut a = item(LINES);
        a.excludes.push(Exclude::Files {
            folder: "b".into(),
            names: vec!["2".into(), "1".into()],
        });
        let mut b = a.clone();
        b.rules.reverse();
        b.excludes.reverse();
        for r in &mut b.rules {
            if let Rule::Files(f) = r {
                f.names.reverse();
            }
        }
        for e in &mut b.excludes {
            if let Exclude::Files { names, .. } = e {
                names.reverse();
            }
        }
        // What isn't deleted doesn't count: the name, where it was read, how it is found.
        b.name = "B".into();
        b.file = "b.ini";
        b.detect.clear();
        b.lines.clear();
        let c = item("FileKey1=%AppData%\\C|*.log\n");
        assert_eq!(mark(&agreed(&[a, c.clone()])), mark(&agreed(&[c, b])));
    }
}
