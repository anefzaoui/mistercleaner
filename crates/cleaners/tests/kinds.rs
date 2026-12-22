//! Every option of every vendored definition is sorted (safe, loses something, not offered), and
//! what isn't offered can't be reached.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mcl_cleaners::page::{self, PAGE_ITEMS};
use mcl_cleaners::sources::{FILES, Source};
use mcl_cleaners::{
    Env, Item, ItemKind, NoRegistry, Options, Rule, Target, analyze, cleanerml, definitions, kinds,
    winapp2,
};

/// Every option of the vendored files as the files give them, before any sorting.
fn vendored() -> Vec<Item> {
    FILES
        .iter()
        .flat_map(|f| match f.source {
            Source::Winapp2 => winapp2::parse(f.path, f.text).items,
            s => cleanerml::parse(s, f.path, f.text).unwrap().items,
        })
        .collect()
}

/// The Winapp2 entries nobody has read, as `winapp2-unread.txt` lists them.
fn unread() -> BTreeSet<String> {
    include_str!("winapp2-unread.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| format!("winapp2/{l}"))
        .collect()
}

#[test]
fn every_vendored_option_is_sorted() {
    assert!(kinds::problems().is_empty(), "{:#?}", kinds::problems());
    let options: BTreeSet<String> = vendored().into_iter().map(|i| i.id).collect();
    let sorted: BTreeSet<String> = kinds::ids()
        .filter(|id| !id.starts_with("page/"))
        .map(String::from)
        .collect();
    let unread = unread();
    let new: Vec<&String> = options
        .iter()
        .filter(|id| !sorted.contains(*id) && !unread.contains(*id))
        .collect();
    assert!(
        new.is_empty(),
        "{} options nobody has sorted; read what each deletes, then sort it in kinds/ (a Winapp2 \
         entry nobody will read goes in tests/winapp2-unread.txt):\n{new:#?}",
        new.len()
    );
    let gone: Vec<&String> = sorted
        .union(&unread)
        .filter(|id| !options.contains(*id))
        .collect();
    assert!(gone.is_empty(), "sorted, but no longer there: {gone:#?}");
    let both: Vec<&String> = sorted.intersection(&unread).collect();
    assert!(both.is_empty(), "sorted, so no longer unread: {both:#?}");
}

#[test]
fn counts_per_kind() {
    let defs = definitions();
    for s in Source::ALL {
        let n = |k| {
            defs.items
                .iter()
                .chain(&defs.not_offered)
                .filter(|i| i.source == s && i.kind == k)
                .count()
        };
        println!(
            "{}: {} safe, {} lose something, {} not offered",
            s.id(),
            n(ItemKind::Safe),
            n(ItemKind::Loses),
            n(ItemKind::NotOffered)
        );
    }
    println!("Winapp2 entries nobody has read: {}", unread().len());
    assert_eq!(defs.items.len() + defs.not_offered.len(), vendored().len());
}

/// One plain sentence that fits on a line of the window.
fn is_a_sentence(s: &str) -> bool {
    s.len() <= 110
        && s.ends_with('.')
        && !s.trim_end_matches('.').contains(". ")
        // aMule writes its name with a small letter.
        && (s.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) || s.starts_with("aMule"))
}

#[test]
fn what_loses_something_says_what_and_never_starts_ticked() {
    let mut bad = Vec::new();
    for i in &definitions().items {
        match i.kind {
            ItemKind::Safe => assert_eq!(i.loses(), None, "{}", i.id),
            ItemKind::Loses => {
                if i.starts_ticked() || !i.loses().is_some_and(is_a_sentence) {
                    bad.push(format!("{}: {:?}", i.id, i.loses()));
                }
            }
            ItemKind::NotOffered => bad.push(format!("{} is offered", i.id)),
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn an_items_own_default_never_ticks_a_loss() {
    let mut item = winapp2::parse("x.ini", "[A *]\nDefault=True\nFileKey1=%Temp%|*.log\n")
        .items
        .remove(0);
    assert!(item.starts_ticked());
    for kind in [ItemKind::Loses, ItemKind::NotOffered] {
        item.kind = kind;
        assert!(!item.starts_ticked(), "{kind:?}");
    }
}

#[test]
fn the_pages_own_items_are_sorted_and_tick_only_what_is_safe() {
    let mut bad = Vec::new();
    for p in PAGE_ITEMS {
        let name = format!("{} - {}", p.group, p.label);
        // Without a definition the item is sorted by its own name.
        let ids = if p.definitions.is_empty() {
            vec![page::own_id(p)]
        } else {
            p.definitions.iter().map(|d| d.to_string()).collect()
        };
        if ids.iter().any(|id| kinds::lookup(id).is_none()) {
            bad.push(format!("{name}: nobody has sorted it"));
        }
        // One tip says it all: definitions that lose different things would hide one.
        let said: BTreeSet<&str> = ids
            .iter()
            .filter_map(|id| kinds::lookup(id))
            .map(|s| s.why)
            .filter(|w| !w.is_empty())
            .collect();
        if said.len() > 1 {
            bad.push(format!("{name}: loses several things: {said:?}"));
        }
        let sorted = page::sorted(p);
        match sorted.kind {
            ItemKind::Safe => {}
            ItemKind::Loses if !p.default_on && is_a_sentence(sorted.why) => {}
            ItemKind::Loses => bad.push(format!("{name}: {:?}, {sorted:?}", p.default_on)),
            ItemKind::NotOffered => bad.push(format!("{name}: on the page, not offered")),
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    let own: BTreeSet<String> = PAGE_ITEMS
        .iter()
        .filter(|p| p.definitions.is_empty())
        .map(page::own_id)
        .collect();
    let sorted: BTreeSet<String> = kinds::ids()
        .filter(|id| id.starts_with("page/"))
        .map(String::from)
        .collect();
    assert_eq!(own, sorted);
}

/// The ones the issue names, by what they delete.
#[test]
fn ways_back_are_not_offered() {
    let defs = definitions();
    for id in [
        "bleachbit/firefox/backup",
        "bleachbit/librewolf/backup",
        "bleachbit/palemoon/backup",
        "bleachbit/waterfox/backup",
        "bleachbit/zen/backup",
        "bleachbit/vscode/backup",
        "bleachbit/claude/file_history",
        "bleachbit/windows_defender/backup",
        "bleachbit/windows_defender/quarantine",
        "winapp2/Google Chrome Bookmark Backups",
        "winapp2/Microsoft Office Unsaved Files",
        "winapp2/Notepad++ - Backups & Unsaved Files",
        "winapp2/iMobie Backups",
        "winapp2/Samsung Kies",
        "winapp2/ESET",
        "winapp2/Jetbrains IntelliJ IDEA",
    ] {
        assert!(defs.get(id).is_none(), "{id} can be asked for by its id");
        assert!(defs.not_offered.iter().any(|i| i.id == id), "{id}");
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    env: Env,
}

/// A made-up account: every variable a folder of its own under a temporary one.
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = mcl_cleaners::real_path(tmp.path()).unwrap();
    let mut env = Env::new();
    for (name, _) in mcl_cleaners::env::VARIABLES {
        env.set(
            name,
            [root.join("v").join(name).to_string_lossy().into_owned()],
        );
    }
    env.set("UserName", ["user".to_string()]);
    Fixture {
        _tmp: tmp,
        root,
        env,
    }
}

fn listed(item: &Item, env: &Env) -> Vec<PathBuf> {
    analyze(&[item], env, &NoRegistry, &Options::default()).items[0]
        .targets
        .iter()
        .filter_map(|t| match t {
            Target::File { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect()
}

fn write(folder: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let p = folder.join(name);
    std::fs::write(&p, b"x").unwrap();
    p
}

/// Handed to Analyze directly, an item that isn't offered still lists nothing.
#[test]
fn analyze_lists_nothing_of_what_is_not_offered() {
    let f = fixture();
    let item = definitions()
        .not_offered
        .iter()
        .find(|i| i.id == "bleachbit/windows_defender/quarantine")
        .unwrap();
    let Rule::Files(r) = &item.rules[0] else {
        panic!("a file rule")
    };
    let folder = folder_of(&f, &r.folder);
    let file = write(&folder, "caught.bin");
    assert_eq!(listed(item, &f.env), Vec::<PathBuf>::new());
    // The same item, were it offered, finds the file: the fixture is right.
    let offered = Item {
        kind: ItemKind::Loses,
        ..item.clone()
    };
    assert_eq!(listed(&offered, &f.env), [file]);
}

/// A rule's folder in the fixture: variables expanded, each `*` a folder named `any`.
fn folder_of(f: &Fixture, folder: &str) -> PathBuf {
    let mut path = folder.replace('/', "\\");
    let names: Vec<&str> = mcl_cleaners::env::VARIABLES
        .iter()
        .map(|(n, _)| *n)
        .collect();
    for n in names {
        let at = f.root.join("v").join(n).to_string_lossy().into_owned();
        for form in [format!("%{n}%"), format!("${n}")] {
            while let Some(i) = path.to_lowercase().find(&form.to_lowercase()) {
                path.replace_range(i..i + form.len(), &at);
            }
        }
    }
    let path = path.trim_end_matches('\\').replace('*', "any");
    assert!(!path.contains(['%', '$']), "{path}");
    PathBuf::from(path)
}

/// The vendored deletions limited to certain file names by a filter: option, folder, a name the
/// limit lets through, one it doesn't.
const LIMITED: &[(&str, &str, &str, &str)] = &[
    (
        "bleachbit/claude/memory",
        r"%UserProfile%\.claude\projects",
        r"p\memory\a.md",
        r"p\talk.jsonl",
    ),
    (
        "bleachbit/claude/session",
        r"%UserProfile%\.claude\projects",
        r"p\talk.jsonl",
        r"p\memory\a.md",
    ),
    (
        "bleachbit/claude/tmp",
        r"%UserProfile%\.claude",
        "a.tmp",
        "settings.json",
    ),
    (
        "bleachbit/claude/tmp",
        r"%UserProfile%\.claude",
        "a.temp",
        "a.template",
    ),
    (
        "bleachbit/thunderbird/index",
        r"%AppData%\Thunderbird\Profiles\any",
        "Inbox.msf",
        "Inbox",
    ),
    (
        "bleachbit/vuze/backup",
        r"%AppData%\Azureus",
        "downloads.config.bak",
        "downloads.config",
    ),
    (
        "bleachbit/winrar/temp",
        r"%LocalAppData%\VirtualStore\Program Files\WinRAR",
        "a.tmp",
        "rar.log",
    ),
    (
        "bleachbit/winrar/temp",
        r"%ProgramFiles%\WinRAR",
        "a.TMP",
        "WinRAR.exe",
    ),
    (
        "bleachbit/zoom/recordings",
        r"%Documents%\Zoom",
        "zoom_0.mp4",
        "notes.txt",
    ),
];

/// Whether a file rule is limited by a filter.
fn limited(rule: &Rule) -> bool {
    matches!(rule, Rule::Files(r) if !r.filter.is_empty())
}

/// Each limited deletion of the real definitions lists the file its limit lets through and
/// leaves the one beside it.
#[test]
fn limited_deletions_list_only_the_names_they_are_limited_to() {
    for (id, folder, takes, leaves) in LIMITED {
        let f = fixture();
        let folder = folder_of(&f, folder);
        let put = |rel: &str| {
            let p = folder.join(rel);
            write(
                p.parent().unwrap(),
                p.file_name().unwrap().to_str().unwrap(),
            )
        };
        let (takes, leaves) = (put(takes), put(leaves));
        let item = definitions().get(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(listed(item, &f.env), std::slice::from_ref(&takes), "{id}");
        // Without its limit it would take both: the limit is what the test sees.
        let mut dropped = item.clone();
        for r in &mut dropped.rules {
            if let Rule::Files(r) = r {
                r.filter = Default::default();
            }
        }
        let both = listed(&dropped, &f.env);
        assert!(both.contains(&takes) && both.contains(&leaves), "{id}");
    }
}

/// The list above is all of them: a new limited deletion, or one whose limit was lost, fails here.
#[test]
fn every_limited_deletion_is_tested() {
    let mut found: Vec<String> = Vec::new();
    for i in vendored() {
        for _ in i.rules.iter().filter(|r| limited(r)) {
            found.push(i.id.clone());
        }
    }
    let tested: Vec<&str> = LIMITED.iter().map(|l| l.0).collect();
    assert_eq!(found, tested);
}
