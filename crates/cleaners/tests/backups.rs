//! Other programs' backup copies (#149): an offered item takes them only where its sentence says
//! so, and never as something safe.

use mcl_cleaners::sources::Source;
use mcl_cleaners::{Item, ItemKind, definitions, kinds, winapp2};

/// Files that are only called a backup: item, a part of `folder|name` in lower case, and why
/// nobody misses them.
const ONLY_CALLED_SO: &[(&str, &str, &str)] = &[
    ("winapp2/Crysis", r"\logbackups|*", "the game's old logs"),
    // Programs that make backups: only the folder is called so.
    ("winapp2/AOMEI Backupper", r"\log|*", "the program's logs"),
    ("winapp2/AOMEI Backupper", r"\cache|*", "a cache"),
    ("winapp2/Cobian Backup", r"\logs|*", "the program's logs"),
    (
        "winapp2/Cobian Backup",
        "|cobian backup*last updated.ini",
        "a date, by its name",
    ),
    (
        "winapp2/EaseUS ToDo Backup",
        r"\bin|easeus.log",
        "the program's log",
    ),
    (
        "winapp2/EaseUS ToDo Backup",
        r"\bin|tblogsysclient.tblog",
        "the program's log",
    ),
    (
        "winapp2/IObit Advanced SystemCare",
        r"\logbackup*|*",
        "the logs of past cleanings, which its sentence names",
    ),
    ("winapp2/iTop VPN", r"\log|*.bak*", "old logs"),
    ("winapp2/McAfee", r"\mclogs|*.bak", "old logs"),
    (
        "winapp2/Microsoft Teams",
        r"\teams\default|bookmarks.bak",
        "the embedded browser's empty bookmarks",
    ),
    (
        "winapp2/Microsoft Teams",
        r"\media-stack|*.bak",
        "beside the logs of its calls",
    ),
    (
        "winapp2/Microsoft Visual Studio",
        r"\mefcachebackup|*",
        "a cache, made again at the next start",
    ),
    (
        "winapp2/Stellaris",
        r"\_backup_*\shadercache",
        "a cache of the graphics card's programs",
    ),
    (
        "winapp2/Windows Shell",
        "|iconcache.db.backup",
        "the cache of icons, which its sentence names",
    ),
    (
        "winapp2/Windows Subsystems",
        r"\dmrccache.bak|*",
        "a cache of what Windows downloaded about devices",
    ),
    (
        "winapp2/Wondershare UniConverter",
        r"\datatrack|*.bak",
        "its record of how it is used",
    ),
    (
        "bleachbit/brave/sync",
        "sync data backup",
        "the account's data, which its sentence names",
    ),
    (
        "bleachbit/google_chrome/sync",
        "sync data backup",
        "the account's data, which its sentence names",
    ),
    (
        "bleachbit/helium/sync",
        "sync data backup",
        "the account's data, which its sentence names",
    ),
    (
        "bleachbit/internet_explorer/logs",
        "|brndlog.bak",
        "an old log",
    ),
];

/// The bookmarks of the browser inside a program, which shows no way to make one.
fn embedded_browsers(copy: &str) -> bool {
    copy.contains("webview") && copy.ends_with("|bookmarks.bak")
}

/// Whether the sentence says that copies go, or that what they are for can't be brought back. What
/// it says stays doesn't count, nor a log of copies the person made.
fn says_copies_go(sentence: &str) -> bool {
    let goes = match sentence.split_once(". ") {
        Some((goes, _stays)) => goes,
        None => sentence,
    }
    .to_lowercase();
    [
        "spare cop",
        "backup cop",
        "copy of",
        "copies of",
        "backups of",
        "brought back",
    ]
    .iter()
    .any(|w| goes.contains(w))
}

/// The backup copies `item` takes without saying so.
fn unsaid(item: &Item) -> Vec<String> {
    if item.kind == ItemKind::Loses && item.loses().is_some_and(says_copies_go) {
        return Vec::new();
    }
    kinds::backup_copies(item)
        .into_iter()
        .filter(|copy| {
            let copy = copy.to_lowercase();
            !embedded_browsers(&copy)
                && !ONLY_CALLED_SO
                    .iter()
                    .any(|(id, part, _)| *id == item.id && copy.contains(part))
        })
        .collect()
}

#[test]
fn an_offered_item_says_that_backup_copies_go() {
    let bad: Vec<String> = definitions()
        .items
        .iter()
        .filter_map(|i| {
            let unsaid = unsaid(i);
            (!unsaid.is_empty()).then(|| format!("{} ({:?}): {unsaid:?}", i.id, i.loses()))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "these take backup copies and don't say so; say it, leave the rule out (`without`), or \
         don't offer the item (see src/kinds.rs):\n{bad:#?}"
    );
}

/// A reason that no longer belongs to a file would hide the next one.
#[test]
fn every_exception_is_still_needed() {
    let defs = definitions();
    for (id, part, why) in ONLY_CALLED_SO {
        assert_eq!(*part, part.to_lowercase(), "{id}");
        let item = defs
            .get(id)
            .unwrap_or_else(|| panic!("{id} isn't offered ({why})"));
        assert!(
            kinds::backup_copies(item)
                .iter()
                .any(|c| c.to_lowercase().contains(part)),
            "{id} no longer takes {part}"
        );
    }
}

/// An entry nobody has read isn't offered when it takes a backup copy.
#[test]
fn no_unread_entry_takes_a_backup_copy() {
    let bad: Vec<&str> = definitions()
        .items
        .iter()
        .filter(|i| i.unread && !kinds::backup_copies(i).is_empty())
        .map(|i| i.id.as_str())
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The copies of what a person made, and Windows' own way back, are no longer taken; the rest of
/// the entry is still offered.
#[test]
fn copies_of_a_persons_own_things_stay() {
    let defs = definitions();
    for id in [
        "winapp2/Pidgin",
        "winapp2/Scooter Software Beyond Compare",
        "winapp2/Windows Logs",
        // Skill plans, VPN connections, lists of users and servers, the state of downloads.
        "winapp2/EVE Online",
        "winapp2/SoftEther VPN",
        "winapp2/Nicotine+",
        "winapp2/eMule",
        "winapp2/BiglyBT",
    ] {
        let item = defs.get(id).expect(id);
        assert!(!item.rules.is_empty(), "{id}");
        assert_eq!(kinds::backup_copies(item), Vec::<String>::new(), "{id}");
    }
    assert!(defs.get("winapp2/Sylpheed").is_none());
}

/// A made-up entry with these lines, sorted as `kind` with this sentence.
fn made_up(lines: &str, kind: ItemKind, sentence: Option<&str>) -> Item {
    let text = format!("[Made Up *]\nLangSecRef=3021\n{lines}\n");
    let mut item = winapp2::parse("made-up.ini", &text).items.remove(0);
    assert_eq!(item.source, Source::Winapp2);
    item.kind = kind;
    item.warning = sentence.map(String::from);
    item
}

#[test]
fn copies_are_found_by_folder_and_by_name() {
    let copies = |lines| kinds::backup_copies(&made_up(lines, ItemKind::Safe, None));
    let none = Vec::<String>::new();
    assert_eq!(
        copies(r"FileKey1=%AppData%\MadeUp|*.BAK;*.log;*.xml~"),
        [r"%AppData%\MadeUp|*.BAK", r"%AppData%\MadeUp|*.xml~"]
    );
    assert_eq!(
        copies(r"FileKey1=%AppData%\MadeUp\Backups|*.xml|RECURSE"),
        [r"%AppData%\MadeUp\Backups|*.xml"]
    );
    assert_eq!(
        copies(r"FileKey1=%AppData%\MadeUp\lists_bak|*"),
        [r"%AppData%\MadeUp\lists_bak|*"]
    );
    // Its last log, a temporary file, and a setting that is no file.
    assert_eq!(copies(r"FileKey1=%AppData%\MadeUp|LOG.old;~*.tmp"), none);
    assert_eq!(copies(r"RegKey1=HKCU\Software\MadeUp|BackupFolder"), none);
}

#[test]
fn only_a_loss_that_says_so_may_take_copies() {
    let takes = r"FileKey1=%AppData%\MadeUp|*.bak";
    let silent = |kind, sentence| !unsaid(&made_up(takes, kind, sentence)).is_empty();
    assert!(silent(ItemKind::Safe, None));
    // What is good to know about a safe item doesn't make it a loss.
    assert!(silent(ItemKind::Safe, Some("Its spare copies go.")));
    assert!(silent(ItemKind::Loses, Some("The program's logs go.")));
    // Logs of copies and of backups aren't the copies.
    for logs in [
        "The logs of your copies go.",
        "The logs of past backups go.",
    ] {
        assert!(silent(ItemKind::Loses, Some(logs)), "{logs}");
    }
    // The copies that go aren't the ones it says stay.
    assert!(silent(
        ItemKind::Loses,
        Some("The program's logs go. Its backup copies stay.")
    ));
    assert!(!silent(
        ItemKind::Loses,
        Some("The spare copies of its settings go.")
    ));
    // A program's own bookmarks are no embedded browser's.
    let own = made_up(
        r"FileKey1=%AppData%\MadeUp|Bookmarks.bak",
        ItemKind::Safe,
        None,
    );
    assert_eq!(unsaid(&own).len(), 1);
}
