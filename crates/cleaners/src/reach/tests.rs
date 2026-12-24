//! The page's own items and every Winapp2 entry, from the vendored definitions.

use super::*;
use crate::page::{PAGE_ITEMS, PageItem, sorted};
use crate::{ItemKind, Source, definitions};

fn behind(page: &PageItem) -> Vec<&'static Item> {
    let items = &definitions().items;
    let named = page.definitions.iter();
    named
        .map(|id| items.iter().find(|d| d.id == *id).unwrap())
        .collect()
}

/// The page's items that are shown and have a definition.
fn shown() -> impl Iterator<Item = &'static PageItem> {
    PAGE_ITEMS
        .iter()
        .filter(|p| sorted(p).kind != ItemKind::NotOffered && !p.definitions.is_empty())
}

/// An entry of Winapp2 with these lines.
fn entry(name: &str, lines: &str) -> Item {
    let text = format!("[{name} *]\nLangSecRef=3021\n{lines}\n");
    crate::winapp2::parse("test", &text).items.remove(0)
}

/// What the page's items can do while databases stay. All others do their whole job.
#[test]
fn the_pages_items_while_databases_stay() {
    let mut found: Vec<(&str, Reach)> = shown()
        .map(|p| (p.id, of(&behind(p), false)))
        .filter(|(_, reach)| *reach != Reach::Whole)
        .collect();
    found.sort_by_key(|(id, _)| *id);
    use Reach::{DatabasesStay as Few, MainJobStays as Side, NothingLeft as Zero};
    let want = [
        ("mcl/chrome/compact-databases", Zero),
        ("mcl/chrome/cookies", Side),
        ("mcl/chrome/internet-cache", Few),
        ("mcl/chrome/internet-history", Side),
        ("mcl/chrome/saved-form-information", Zero),
        ("mcl/chrome/saved-passwords", Zero),
        ("mcl/edge/compact-databases", Zero),
        ("mcl/edge/cookies", Side),
        ("mcl/edge/internet-history", Side),
        ("mcl/edge/saved-form-information", Zero),
        ("mcl/edge/saved-passwords", Zero),
        ("mcl/firefox/compact-databases", Zero),
        ("mcl/firefox/cookies", Side),
        ("mcl/firefox/internet-cache", Few),
        ("mcl/firefox/internet-history", Side),
        ("mcl/firefox/saved-form-information", Side),
        ("mcl/firefox/saved-passwords", Few),
        ("mcl/ie/temporary-internet-files", Few),
        ("mcl/system/windows-log-files", Few),
    ];
    assert_eq!(found, want);
}

/// Proven sets bring back what only waited for them, not what is an edit inside a file.
#[test]
fn proven_sets_bring_back_the_items_that_waited_for_them() {
    let reach = |id: &str| {
        let item = shown().find(|p| p.id == id).unwrap();
        of(&behind(item), true)
    };
    assert_eq!(reach("mcl/chrome/saved-passwords"), Reach::Whole);
    assert_eq!(reach("mcl/firefox/saved-form-information"), Reach::Whole);
    assert_eq!(reach("mcl/chrome/cookies"), Reach::MainJobStays);
    assert_eq!(reach("mcl/chrome/compact-databases"), Reach::NothingLeft);
}

/// The definitions that name a database, of which something is left, and nobody said what their main
/// job is.
fn unmarked<'a>(items: impl Iterator<Item = &'a Item>) -> Vec<&'a str> {
    let asks = |item: &&Item| {
        let named = Named::by(&item.rules);
        (named.sets || named.maybe || named.edits)
            && (named.files || named.maybe)
            && main_job(&item.id).is_none()
    };
    items.filter(asks).map(|item| item.id.as_str()).collect()
}

/// **When this fails:** read what the definition deletes, and add it to `MAIN_JOBS` with its main job.
#[test]
fn every_item_of_the_page_that_takes_a_set_says_its_main_job() {
    assert_eq!(unmarked(shown().flat_map(behind)), [""; 0]);
    // A new one with a database is noticed.
    let history = shown().find(|p| p.id == "mcl/chrome/internet-history");
    let mut new = behind(history.unwrap())[0].clone();
    new.id = "bleachbit/new/history".into();
    assert_eq!(unmarked([&new].into_iter()), ["bleachbit/new/history"]);
    // And no mark is left behind by a definition the page has no more.
    for (marked, _) in MAIN_JOBS {
        assert!(shown().any(|p| p.definitions.contains(marked)), "{marked}");
    }
}

/// An item with several definitions can be ticked as long as one of them does something.
#[test]
fn several_definitions_are_one_item() {
    let log = entry("Log", r"FileKey1=%AppData%\X|*.log");
    let db = entry("Db", r"FileKey1=%AppData%\X|a.sqlite");
    let mut json = log.clone();
    json.rules = vec![Rule::InFile {
        command: "json".into(),
        path: r"%AppData%\X\a.json".into(),
        details: String::new(),
    }];
    for (items, want) in [
        (vec![], Reach::NotBuilt),
        (vec![&json], Reach::NotBuilt),
        (vec![&log, &log], Reach::Whole),
        (vec![&log, &db], Reach::DatabasesStay),
        (vec![&db, &log], Reach::DatabasesStay),
        (vec![&db, &db], Reach::NothingLeft),
        (vec![&json, &db], Reach::NothingLeft),
    ] {
        assert_eq!(of(&items, false), want);
    }
}

#[test]
fn the_reach_of_an_entry_is_told_from_its_names() {
    let of = |name: &str, lines: &str| {
        let item = entry(name, lines);
        (of(&[&item], false), of(&[&item], true))
    };
    let nothing = (Reach::NothingLeft, Reach::Whole);
    let some = (Reach::DatabasesStay, Reach::Whole);
    let whole = (Reach::Whole, Reach::Whole);
    for (lines, want) in [
        (
            r"FileKey1=%AppData%\X\User Data\*\Network|Cookies*;Device Bound Sessions*",
            nothing,
        ),
        (
            r"FileKey1=%AppData%\X\User Data\*|LOGIN DATA;login data-journal",
            nothing,
        ),
        (
            r"FileKey1=%AppData%\X\User Data\*\IndexedDB\http*|*|REMOVESELF",
            nothing,
        ),
        (
            r"FileKey1=%AppData%\X\User Data\*\Service Worker|*|RECURSE",
            nothing,
        ),
        (r"FileKey1=%AppData%\X|a.sqlite*;*-wal;*.ldb", nothing),
        (r"FileKey1=%AppData%\X|a.sqlite;*.log", some),
        (
            "FileKey1=%AppData%\\X|a.sqlite\nRegKey1=HKCU\\Software\\X",
            some,
        ),
        // Another program's file of that name, and an ending that proves nothing.
        (r"FileKey1=%AppData%\X|Cookies;URLs", whole),
        (r"FileKey1=%AppData%\X|*.db", some),
        (r"FileKey1=%LocalAppData%\X|thumbs.db;IconCache.db", whole),
        (r"FileKey1=%AppData%\X|*.log;*.tmp", whole),
        // Three letters aren't enough to be known by.
        (r"FileKey1=%AppData%\X\User Data\Default|His*;Co*", whole),
    ] {
        assert_eq!(of("Demo", lines), want, "{lines}");
    }
    let lines = r"FileKey1=%AppData%\X\User Data\*\shared_proto_db|*|REMOVESELF
FileKey2=%AppData%\X\User Data\*|DownloadMetadata";
    assert_eq!(of("Demo", lines), some);
    let stays = (Reach::MainJobStays, Reach::Whole);
    assert_eq!(of("X Download History", lines), stays);
}

/// All entries that are read and offered: the numbers show at a glance when an update of the
/// definitions, or a change here, takes the ticks of many away.
#[test]
fn the_listed_entries_by_what_is_left_of_them() {
    let entries = definitions().items.iter().filter(|item| {
        item.source == Source::Winapp2 && item.kind != ItemKind::NotOffered && !item.unread
    });
    let mut counts = [0usize; 5];
    for item in entries {
        let reach = of(&[item], false);
        counts[reach as usize] += 1;
    }
    let [whole, some, side, nothing, not_built] = counts;
    println!("whole {whole}, databases stay {some}, main job stays {side}, nothing {nothing}");
    // Most entries name no database; the browsers' cookies, passwords and web storage are nothing else.
    assert!(whole > 1000 && nothing > 200 && nothing < 400, "{counts:?}");
    assert_eq!(not_built, 0, "an entry has no edits inside files");
    assert!(some > 100 && side > 20 && side < 60, "{counts:?}");
}

#[test]
fn what_cant_be_ticked_says_why() {
    for reach in [
        Reach::Whole,
        Reach::DatabasesStay,
        Reach::MainJobStays,
        Reach::NothingLeft,
        Reach::NotBuilt,
    ] {
        let tick = matches!(reach, Reach::Whole | Reach::DatabasesStay);
        assert_eq!(reach.can_be_ticked(), tick);
        assert_eq!(reach.sentence().is_none(), reach == Reach::Whole);
    }
}
