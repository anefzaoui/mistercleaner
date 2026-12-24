//! Every option of every vendored definition is sorted (safe, loses something, not offered), and
//! what isn't offered can't be reached.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_cleaners::page::{self, PAGE_ITEMS};
use mcl_cleaners::sources::{FILES, Source};
use mcl_cleaners::{
    Analysis, Env, Exclude, FileRule, HardLinks, Item, ItemKind, Links, MemoryRegistry, NoRegistry,
    Options, OwnFolders, RegKey, RegistryView, Rule, Target, cleanerml, definitions, kinds,
    pattern, winapp2,
};
use sha2::{Digest, Sha256};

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
    let mut why: BTreeMap<&str, usize> = BTreeMap::new();
    for i in defs.not_offered.iter().filter(|i| i.unread) {
        *why.entry(kinds::of(i).why).or_default() += 1;
    }
    println!("of them not offered: {why:#?}");
    assert_eq!(defs.items.len() + defs.not_offered.len(), vendored().len());
}

/// One plain sentence that fits on a line of the window.
fn is_a_sentence(s: &str) -> bool {
    // With a rule left out a short second one says what stays (`says_what_stays`).
    let s = match s.split_once(". ") {
        Some((first, rest)) if s.len() <= 110 && says_what_stays(rest) => &s[..=first.len()],
        _ => s,
    };
    s.len() <= 110
        && s.ends_with('.')
        && !s.trim_end_matches('.').contains(". ")
        // aMule writes its name with a small letter.
        && (s.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()) || s.starts_with("aMule"))
}

/// "Your screenshots stay."
fn says_what_stays(s: &str) -> bool {
    (s.ends_with(" stay.") || s.ends_with(" stays.")) && !s.trim_end_matches('.').contains(". ")
}

/// Entries that leave out only a part of a database, which isn't cleaned until the whole can be:
/// nothing a person would look for in the sentence.
const HALF_A_DATABASE: &[&str] = &[
    "winapp2/Windows Logs",
    "winapp2/Microsoft Edge Caches",
    "winapp2/Microsoft Movies & TV",
];

/// An entry with a rule left out says what stays, and no other entry does.
#[test]
fn what_stays_is_said() {
    let bad: Vec<String> = definitions()
        .items
        .iter()
        .filter_map(|i| {
            let said = i.loses().or(i.note()).unwrap_or_default();
            let last = said.rsplit(". ").next().unwrap();
            let left_out =
                !kinds::left_out(&i.id).is_empty() && !HALF_A_DATABASE.contains(&i.id.as_str());
            let two = said.contains(". ");
            (if left_out {
                !says_what_stays(last)
            } else {
                two
            })
            .then(|| format!("{}: {said}", i.id))
        })
        .collect();
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn what_loses_something_says_what_and_never_starts_ticked() {
    let mut bad = Vec::new();
    for i in &definitions().items {
        match i.kind {
            ItemKind::Safe => {
                assert_eq!(i.loses(), None, "{}", i.id);
                if !i.note().is_none_or(is_a_sentence) {
                    bad.push(format!("{}: {:?}", i.id, i.note()));
                }
            }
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
        // Without its caches the editor drops its local history too, at its next start.
        "winapp2/Jetbrains Pycharm",
        "winapp2/Jetbrains WebStorm",
        "bleachbit/android_studio/ide_cache",
        "winapp2/Corel PaintShop Pro AutoPreserve",
        "winapp2/Zoner Photo Studio",
        "winapp2/WinExt Registry Fixer",
        "winapp2/RegScrubVistaXP",
        "winapp2/Windows Installer",
        "winapp2/PHPStorm",
        "winapp2/mRemoteNG",
        "winapp2/Vivaldi Bookmark Backups",
        "winapp2/Mozilla Firefox Web Browsing Session Backups",
        "winapp2/Fallout Shelter",
        "winapp2/Euro Truck Simulator Profile Backups",
        "winapp2/Aegisub",
        "winapp2/Anki Backups",
        "winapp2/PhraseExpress",
        "winapp2/Ashampoo WinOptimizer",
        "winapp2/HostsMan Backups",
        "winapp2/Total Uninstall Backups",
        "winapp2/Spybot Search and Destroy Backups",
        "winapp2/jv16 PowerTools Backups",
        "winapp2/Trend Micro HijackThis Backups",
        "winapp2/Revo Uninstaller Backups",
        "winapp2/Technic Launcher Backups",
        // Old versions of synced files are kept below the folder its logs are deleted from.
        "winapp2/GoodSync",
        "winapp2/TEdit",
        "winapp2/XWidget",
    ] {
        assert!(defs.get(id).is_none(), "{id} can be asked for by its id");
        assert!(defs.not_offered.iter().any(|i| i.id == id), "{id}");
    }
}

/// Whether a rule searches the drive itself: with every variable given its usual value, the first
/// name below the drive has a wildcard, or there is none and every folder is searched.
fn anywhere_on_the_drive(folder: &str, recurse: bool) -> bool {
    let mut path = folder.replace('/', "\\").to_lowercase();
    // The longest names first: `$ProgramFiles` is also the start of `$ProgramFilesX86`.
    let mut names: Vec<&str> = mcl_cleaners::env::VARIABLES
        .iter()
        .map(|(n, _)| *n)
        .chain(["HomeDrive"])
        .collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for n in names {
        let at = match n.to_lowercase().as_str() {
            "systemdrive" | "homedrive" => "c:".to_string(),
            other => format!("c:\\usual\\{other}"),
        };
        for form in [format!("%{n}%"), format!("${{{n}}}"), format!("${n}")] {
            path = path.replace(&form.to_lowercase(), &at);
        }
    }
    let Some(below) = path.get(1..).and_then(|f| f.strip_prefix(':')) else {
        return false;
    };
    let first = below.trim_start_matches('\\').split('\\').next().unwrap();
    first.contains(['*', '?', '[']) || (first.is_empty() && recurse)
}

/// `C:\Python*` is Python's folder, and also one a person named `Python projects`.
#[test]
fn nothing_offered_searches_the_drive_for_a_folder_by_part_of_its_name() {
    // Ids with the reason why no person's folder can have such a name.
    const ALLOWED: &[(&str, &str)] = &[];
    assert!(anywhere_on_the_drive(r"%SystemDrive%\Python*", true));
    assert!(anywhere_on_the_drive(r"C:\Python?\Lib", false));
    assert!(anywhere_on_the_drive("%SystemDrive%", true));
    assert!(anywhere_on_the_drive(r"${SystemDrive}\Python*", true));
    assert!(anywhere_on_the_drive("$SystemDrive/Python*", true));
    assert!(anywhere_on_the_drive(r"%HomeDrive%\Python*", false));
    assert!(!anywhere_on_the_drive("%SystemDrive%", false));
    assert!(!anywhere_on_the_drive(r"%SystemDrive%\Temp\PDFT*", true));
    assert!(!anywhere_on_the_drive(r"%ProgramFiles%\Python*", true));
    let found: Vec<String> = definitions()
        .items
        .iter()
        .filter(|i| !ALLOWED.iter().any(|(id, _)| *id == i.id))
        .flat_map(|i| {
            i.rules.iter().filter_map(move |r| {
                let (folder, recurse) = match r {
                    Rule::Files(f) => (&f.folder, f.recurse),
                    Rule::InFile { path, .. } => (path, false),
                    _ => return None,
                };
                anywhere_on_the_drive(folder, recurse).then(|| format!("{}: {folder}", i.id))
            })
        })
        .collect();
    assert!(found.is_empty(), "{found:#?}");
}

/// What a person made, was sent or is still downloading, whatever its entry is called.
#[test]
fn a_persons_own_files_are_not_offered() {
    let defs = definitions();
    let mut bad = Vec::new();
    for id in [
        "winapp2/Microsoft OneNote",
        "winapp2/Notepad++ - Session",
        "winapp2/Sublime Text Session",
        "winapp2/iZotope RX 2",
        "winapp2/IceChat",
        "winapp2/JAJC",
        "winapp2/Gajim",
        "winapp2/AirDC++",
        "winapp2/Mumble",
        "winapp2/neXBC",
        "winapp2/SuperMP3Download",
        "winapp2/Zoom",
        "winapp2/Tencent QQ",
        "winapp2/Essential NetTools 3",
        "winapp2/Miranda IM",
        "winapp2/Miranda IM Chat Logs",
        "winapp2/Pidgin Chat Logs",
        "winapp2/Paltalk Messenger",
        "winapp2/Windows Mail and Calendar",
        "winapp2/BitTorrent Incomplete Downloads",
        "winapp2/Tixati Incomplete Pieces",
        "winapp2/Vuze",
        "winapp2/LimeWire",
        "winapp2/Shareaza",
        "winapp2/Internet Download Manager",
        "winapp2/GetRight",
        "winapp2/GnuCash",
        "winapp2/UltraEdit",
        "winapp2/Okular",
        "winapp2/Windows Snipping Tool",
        "winapp2/Windows Photos",
        "winapp2/Dropbox",
        "winapp2/JDownloader",
        "winapp2/PostBox",
        "winapp2/Microsoft Office",
        "winapp2/Autodesk Revit",
        "winapp2/Corel PaintShop Pro AutoPreserve",
        "winapp2/CyberLink PowerDirector",
        "winapp2/Malwarebytes",
        "winapp2/Winamp Playlist Undo Plug-in",
        "winapp2/Thunderbird Saved Usernames & Passwords",
        "winapp2/XnView",
        "winapp2/MonoSnap",
        "cleanerml/heroes_of_the_storm/screenshots",
        "cleanerml/simutrans/screenshot",
        "cleanerml/simutrans/maps",
        "winapp2/Windows Image Acquisition",
        "cleanerml/paintnet/lockdir",
        "bleachbit/zoom/recordings",
        "bleachbit/winamp/mru",
        "bleachbit/flash/cookies",
        "bleachbit/claude/memory",
        "bleachbit/amule/known_clients",
        "cleanerml/heroes_of_the_storm/replays",
        "cleanerml/simutrans/save",
        "cleanerml/kchmviewer/profile",
        "cleanerml/textsrch/lastdir",
        "winapp2/Winamp Current Playlist",
        "winapp2/Microsoft HTML Help",
        "winapp2/Windows CD Burning Queue",
        "winapp2/Windows Power Efficiency Diagnostics",
        "winapp2/iSpy",
        "winapp2/nLite",
        "winapp2/System Explorer",
        "winapp2/JRiver Media Center 18",
        // Folders of a whole drive, found by a name a person may have given their own.
        "winapp2/System Driver Installation Files",
        "winapp2/Microsoft SQL Server",
        // Its backups, and the registry from before it was made smaller (`*_tureg_old`).
        "winapp2/AVG PC TuneUp",
        "winapp2/Baldur's Gate II: Enhanced Edition",
        "winapp2/CamStudio",
        "winapp2/CyberLink PhotoDirector",
        "winapp2/FBReader",
        "winapp2/FrostWire",
        "winapp2/Soulseek Chat History",
        "winapp2/TeamSpeak 3 Chats",
        "winapp2/Ventrilo Chat Logs",
        "winapp2/Windows Mail",
        "winapp2/Microsoft Clipchamp",
        "winapp2/Microsoft Whiteboard",
        "winapp2/Maxthon Autofill Backups",
        "winapp2/Maxthon Bookmark Backups",
        // Its passwords, and the keys of its mail program.
        "winapp2/SeaMonkey Saved Usernames & Passwords",
        "winapp2/SeaMonkey Caches",
        "winapp2/EA Games Battlefield 2042 Screenshots",
        "winapp2/Farming Simulator Old AutoSaves",
        "winapp2/Adobe InCopy",
        "winapp2/Aegisub Backups",
        "winapp2/Ashampoo Snap AutoSaves",
        "winapp2/AIDA64",
        "winapp2/PCMark 10",
        "winapp2/Tencent WeChat Work",
        "winapp2/Bitcoin",
        "winapp2/DC++",
        "winapp2/DVBViewer",
        "winapp2/EaseUS MobiSaver",
        "winapp2/EndNote X6",
        "winapp2/FLEXnet",
        "winapp2/Hulubulu Advanced Renamer",
        "winapp2/Microsoft Edge PDF Restore Data",
        "winapp2/Rage",
        "winapp2/Xara Photo & Graphic Designer",
        "winapp2/CyberLink YouCam",
        "winapp2/Mirrors Edge Catalyst Backup",
    ] {
        if defs.get(id).is_some() || !defs.not_offered.iter().any(|i| i.id == id) {
            bad.push(id);
        }
    }
    assert!(bad.is_empty(), "offered, or not there: {bad:#?}");
}

/// Sorted wrongly once, or worth a sentence: each with a word its sentence has to say.
#[test]
fn what_each_of_these_loses_is_said() {
    let said = |id: &str| {
        let s = kinds::lookup(id).unwrap_or_else(|| panic!("{id}"));
        (s.kind, s.why)
    };
    let mut bad = Vec::new();
    for (id, word) in [
        ("bleachbit/java/cache", "Web Start"),
        ("bleachbit/smartftp/log", "record"),
        ("bleachbit/windows_defender/logs", "record"),
        ("page/System/Memory Dumps", "crash"),
        ("page/Advanced/Old Windows Installation", "own files"),
        ("winapp2/Paint.NET", "Paint.NET"),
        ("winapp2/1Browser Web Storage", "websites"),
        ("winapp2/Brave Web Storage", "websites"),
        ("winapp2/Spotify", "Microsoft Store"),
        ("winapp2/HexChat", "conversations"),
        ("winapp2/Trillian", "conversations"),
        ("winapp2/SecondLife", "conversations"),
        ("winapp2/Google Chrome Web Browsing Session", "tabs"),
        ("winapp2/Google Chrome Sync Data", "tab groups"),
        ("winapp2/Microsoft Edge Caches", "web apps"),
        ("winapp2/Opera Saved Usernames & Passwords", "password"),
        ("winapp2/Mozilla Firefox Caches", "certificates"),
        ("winapp2/Discord", "crashed"),
        ("winapp2/VoipBuster", "calls"),
        ("winapp2/NVIDIA Overlay", "history"),
        ("winapp2/Minecraft", "chat"),
        ("winapp2/Windows Printing", "printed"),
        ("winapp2/Steam", "sign in"),
        // Saved by hand, and in the same files as the last session.
        ("winapp2/Vivaldi Web Browsing Session", "essions you saved"),
        ("bleachbit/vivaldi/session", "essions you saved"),
        ("winapp2/Opera Web Browsing Session", "in every workspace"),
        (
            "winapp2/Opera GX Web Browsing Session",
            "in every workspace",
        ),
        ("winapp2/Opera Telemetry", "extensions"),
        ("winapp2/Plex", "converted"),
        ("bleachbit/windows_media_player/cache", "converted"),
        ("winapp2/GOG Galaxy", "chose yourself"),
        ("winapp2/Mozilla Firefox Web Browsing Session", "tab groups"),
        ("winapp2/Zen Web Browsing Session", "workspaces"),
        ("bleachbit/firefox/session", "tab groups"),
        ("bleachbit/librewolf/session", "tab groups"),
        ("bleachbit/waterfox/session", "tab groups"),
        ("bleachbit/zen/session", "tab groups"),
        // It names a database's files in every folder of the profile, `Extension State` too.
        ("winapp2/Opera Caches", "extensions"),
        ("bleachbit/yahoo_messenger/logs", "conversations"),
        ("winapp2/Thunderbird Caches", "mail"),
        (
            "winapp2/Yandex Autofill Data & Search Engine Preferences",
            "passwords",
        ),
        ("winapp2/Path of Exile", "chat"),
        ("winapp2/Path of Exile", "explored"),
        ("winapp2/EA App", "settings"),
        ("winapp2/Steam Games", "not finished"),
        ("winapp2/Microsoft Teams", "signed out"),
        ("winapp2/Microsoft Teams", "backgrounds you added"),
        ("winapp2/NVIDIA App", "you recorded"),
        ("winapp2/Oracle Java", "Web Start"),
        ("winapp2/Star Citizen", "sign in"),
        ("winapp2/EVE Online", "chat"),
        ("winapp2/FreeFileSync", "syncs"),
        ("winapp2/SyncBackFree", "syncs"),
        ("winapp2/Syncovery", "syncs"),
        ("winapp2/FastCopy", "copies"),
        ("winapp2/Microsoft Robocopy GUI", "copies"),
        ("winapp2/IObit Malware Fighter", "scans"),
        ("winapp2/4K Video Downloader", "downloaded"),
        ("winapp2/Chocolatey", "zip"),
        ("winapp2/Patch My PC", "settings"),
        ("winapp2/SoftEther VPN", "connections"),
        ("winapp2/Native Instruments Software", "Traktor"),
        ("winapp2/CefSharp", "signed out"),
        ("winapp2/QTTabBar", "tabs"),
        ("winapp2/SABnzbd", "history"),
        ("winapp2/Macrium Reflect", "reports"),
        ("winapp2/MetaTrader", "orders"),
        ("winapp2/The Elder Scrolls Online", "chat"),
        ("winapp2/NetSurf Browser", "signed out"),
        ("winapp2/Fre:ac", "corrected"),
        ("winapp2/ClipX", "copied"),
        ("winapp2/FAR Manager", "commands"),
        ("winapp2/CloneSpy", "deleted"),
        ("winapp2/Rayman Legends", "repairing"),
        ("winapp2/AstroGrep", "settings"),
        ("winapp2/World of Warcraft", "fights"),
        ("winapp2/Honeyview", "external program"),
        ("winapp2/Adobe Acrobat", "conversion settings"),
        ("winapp2/DVDFab", "working folders stay"),
        ("winapp2/UserBenchmark", "benchmarks"),
        ("winapp2/Microsoft Xbox", "signed out"),
        ("winapp2/Microsoft Xbox", "searches"),
        ("winapp2/Microsoft OneDrive", "searches"),
        ("winapp2/Microsoft 3D Viewer", "recent files"),
        ("winapp2/Netflix", "searches"),
        ("winapp2/Windows Camera", "searches"),
        ("winapp2/Windows Scan", "forgets the folder"),
        ("winapp2/Windows Clock", "alarms"),
        ("winapp2/Microsoft Store", "signed out"),
        ("winapp2/Samsung Notes", "signed out"),
        ("winapp2/Dell Update", "updates"),
        ("winapp2/Avast", "settings"),
        ("winapp2/Avast", "scans"),
        ("winapp2/AVG AntiVirus", "unwanted programs"),
        ("winapp2/Avira AntiVir Desktop", "scans"),
        ("winapp2/ClamWin", "scans"),
        ("winapp2/Kaspersky", "scans"),
        ("winapp2/McAfee", "scans"),
        ("winapp2/Spybot Search and Destroy", "scans"),
        ("winapp2/SUPERAntiSpyware", "scans"),
        ("winapp2/Trend Micro", "blocked pages"),
        ("winapp2/Webroot SecureAnywhere", "found"),
        ("winapp2/System Mechanic", "repairs"),
        ("winapp2/IObit Advanced SystemCare", "cleanings"),
        ("winapp2/IObit Uninstaller", "uninstalled"),
        ("winapp2/Auslogics BoostSpeed", "cleanings"),
        ("winapp2/Auslogics Disk Defrag", "defragmentations"),
        ("winapp2/Defraggler", "defragmentations"),
        ("winapp2/AOMEI Backupper", "backups"),
        ("winapp2/Cobian Backup", "backups"),
        ("winapp2/EaseUS ToDo Backup", "backups"),
        ("winapp2/Nero", "signed out"),
        ("winapp2/Apple iTunes", "Cookies"),
        ("winapp2/RealPlayer", "Cookies"),
        ("winapp2/Samsung Magician", "signed out"),
        ("winapp2/Winamp", "portable players"),
        ("winapp2/BSPlayer", "stopped"),
        ("winapp2/DVDVideoSoft", "history"),
        ("winapp2/DriverMax", "last scan"),
        ("winapp2/Jagex Launcher", "your own folder stays"),
        ("winapp2/Resource Hacker", "settings"),
        ("winapp2/TortoiseSVN", "messages"),
        ("winapp2/ABBYY FineReader", "options"),
        ("winapp2/CorelDRAW Graphics Suite X7", "export settings"),
        ("winapp2/Corel VideoStudio Pro", "working folder"),
        ("winapp2/Nahimic Companion", "notifications"),
        ("winapp2/Nexus Mod Manager", "mods"),
        ("winapp2/Windows Photo Gallery", "importing"),
        ("winapp2/Windows System Assessment Tool", "measurements"),
        ("winapp2/Maxthon Saved Usernames & Passwords", "password"),
        ("winapp2/Maxthon Web Browsing History", "history"),
        ("winapp2/Maxthon Caches", "web apps"),
        ("winapp2/Apple Music", "iTunes stays"),
        ("winapp2/Apple TV", "iTunes stays"),
        ("winapp2/Cortana", "offline stays"),
        ("winapp2/Twitter", "offline stays"),
        ("winapp2/Samsung Gallery", "of your pictures stays"),
        ("winapp2/Windows Lock Screen", "offline stays"),
        ("winapp2/Windows Widgets", "widgets you chose stay"),
        ("winapp2/Microsoft Power Automate", "saved here"),
        ("winapp2/ABBYY Lingvo", "looked up last"),
        ("winapp2/AMD", "backup copies"),
        ("winapp2/Ares", "last search"),
        ("winapp2/Ashampoo Burning Studio", "Recent projects"),
        ("winapp2/Bulk Image Downloader", "folders you used last"),
        ("winapp2/CCleaner", "updates"),
        ("winapp2/Corel PaintShop Pro", "downloaded to last"),
        ("winapp2/Counter-Strike", "game server"),
        ("winapp2/CyberLink Power2Go", "Recent files"),
        ("winapp2/CyberLink PowerDVD", "looks at your films again"),
        ("winapp2/dBpoweramp", "converted music"),
        ("winapp2/DriverEasy", "Drivers it downloaded"),
        ("winapp2/Duplicate Cleaner", "duplicates it found"),
        ("winapp2/FastStone Image Viewer", "small pictures"),
        ("winapp2/K-Lite Codec Pack", "subtitles"),
        ("winapp2/Kodak", "opened last"),
        ("winapp2/Lenovo System Update", "Downloaded updates"),
        ("winapp2/Qt Framework", "opened last"),
        ("winapp2/The Sims 4", "mods"),
        ("winapp2/UltraISO", "opened last"),
        (
            "winapp2/Wargaming.net World of Tanks",
            "your account's data",
        ),
        ("winapp2/Win Movie Maker", "formats you used"),
        ("winapp2/Winaero Tweaker", "folder you chose"),
        ("winapp2/Wise Care 365", "couldn't remove"),
        ("winapp2/BlackBerry Desktop", "past syncs"),
        (
            "winapp2/Famatech Advanced IP Scanner",
            "addresses you scanned",
        ),
        ("winapp2/HyperSnap", "opened last"),
        ("winapp2/MAGIX Video Pro", "exported with last"),
        ("winapp2/Western Digital SmartWare", "past backups"),
        ("winapp2/Ashampoo PDF", "searched for"),
        ("winapp2/Ashampoo PhotoCommander", "saved pictures in last"),
        ("winapp2/Babylon", "looked up"),
        ("winapp2/CloneDVD", "used last"),
        ("winapp2/DraftSight", "commands"),
        ("winapp2/DVDx", "used last"),
        ("winapp2/InstallShield", "opened last"),
        ("winapp2/McAfee Real Protect", "past scans"),
        ("winapp2/LG PC Suite", "past backups"),
        ("winapp2/UltraDefrag", "past defragmentations"),
        ("winapp2/X-Ways WinHex", "what you did"),
        ("winapp2/ZoneAlarm Internet", "firewall's logs"),
        (
            "winapp2/360 Secure Browser Web Browsing History Backups",
            "browsing history",
        ),
    ] {
        let (kind, why) = said(id);
        if kind != ItemKind::Loses || !why.contains(word) {
            bad.push(format!("{id}: {kind:?}, {why}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    for (id, word) in [
        ("bleachbit/android_studio/gradle_cache", "downloads"),
        ("winapp2/Windows Temporary Files", "mail"),
    ] {
        let (kind, why) = said(id);
        assert_eq!(kind, ItemKind::Safe, "{id}");
        assert!(why.contains(word), "{id}: {why}");
    }
}

/// A browser's entries delete the same kind of thing whatever the browser: none of these comes
/// back by itself, so none that was read is safe.
#[test]
fn what_every_browser_loses_is_never_safe() {
    let mut bad = Vec::new();
    for part in [
        "Autofill Data & Search Engine Preferences",
        "Caches",
        "Default App Handlers",
        "Download History",
        "DRM Data",
        "Extension Cookies",
        "Pinned Tabs",
        "Privacy Sandbox",
        "Progressive Web Apps",
        "Saved Usernames & Passwords",
        "Security & Threat Detection",
        "Shopping Insights",
        "Sync Data",
        "Telemetry",
        "Web Browsing Cookies",
        "Web Browsing History",
        "Web Browsing Session",
        "Web Storage",
    ] {
        let mut read = 0;
        for item in vendored() {
            if item.source != Source::Winapp2 || !item.name.ends_with(&format!(" {part}")) {
                continue;
            }
            if let Some(sorted) = kinds::lookup(&item.id) {
                read += 1;
                if sorted.kind == ItemKind::Safe {
                    bad.push(item.id);
                }
            }
        }
        assert!(read >= 15, "{part}: {read} browsers");
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The copy of a person's bookmarks is a way back to them in every browser, read or not.
#[test]
fn no_browsers_bookmark_backups_are_offered() {
    let defs = definitions();
    let part = " Bookmark Backups";
    let offered: Vec<&str> = defs
        .items
        .iter()
        .filter(|i| i.source == Source::Winapp2 && i.name.ends_with(part))
        .map(|i| i.id.as_str())
        .collect();
    assert!(offered.is_empty(), "{offered:#?}");
    let kept = defs.not_offered.iter().filter(|i| i.name.ends_with(part));
    assert!(kept.count() >= 30);
}

/// A Store app's `AC` folder holds the cookies and the storage of the web pages inside the app:
/// an item that empties it whole can sign the person out, so it is never safe.
#[test]
fn a_store_apps_web_pages_are_never_safe() {
    let mut whole = 0;
    let mut bad = Vec::new();
    for item in &definitions().items {
        let empties = item.rules.iter().any(|r| match r {
            Rule::Files(f) => {
                let folder = f.folder.to_ascii_lowercase();
                let all = f.names.is_empty() || f.names.iter().any(|n| n == "*" || n == "*.*");
                folder.contains(r"\packages\") && folder.ends_with(r"\ac") && f.recurse && all
            }
            _ => false,
        });
        if empties {
            whole += 1;
            if item.kind == ItemKind::Safe {
                bad.push(&item.id);
            }
        }
    }
    assert!(whole > 100, "{whole} items");
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A program that records, scans, draws or edits may keep what isn't saved yet in its temporary
/// folder: no rule for that folder is offered. Windows Shell's two are where Windows keeps snips.
#[test]
fn what_recorders_and_editors_have_not_saved_stays() {
    let defs = definitions();
    let mut bad = Vec::new();
    for id in [
        "winapp2/Adobe Acrobat Reader",
        "winapp2/Adobe Express Photos",
        "winapp2/Adobe Fresco",
        "winapp2/Adobe XD",
        "winapp2/Arduino LLC Arduino IDE",
        "winapp2/Be My Eyes",
        "winapp2/Canon PRINT",
        "winapp2/Canon Print Assistant",
        "winapp2/HP Smart",
        "winapp2/Microsoft Journal",
        "winapp2/Microsoft Paint 3D",
        "winapp2/Microsoft Power Automate",
        "winapp2/Microsoft Print 3D",
        "winapp2/Microsoft Sticky Notes",
        "winapp2/Microsoft Sway",
        "winapp2/Samsung Air Command",
        "winapp2/Samsung Gallery",
        "winapp2/Samsung Notes",
        "winapp2/Samsung PENUP",
        "winapp2/Samsung Screen Recorder",
        "winapp2/Samsung Studio Plus",
        "winapp2/Samsung Studio",
        "winapp2/ShareX",
        "winapp2/Windows Camera",
        "winapp2/Windows Feedback Hub",
        "winapp2/Windows Notepad",
        "winapp2/Windows Scan",
        "winapp2/Windows Shell",
        "winapp2/Windows Voice Recorder",
    ] {
        let item = defs.get(id).unwrap_or_else(|| panic!("{id}"));
        let empties = item.rules.iter().any(|r| match r {
            // `InputApp`, one of Windows Shell's, is the touch keyboard.
            Rule::Files(f) => f.folder.contains("TempState") && !f.folder.contains("InputApp"),
            _ => false,
        });
        // A Store app's ordinary temporary folder is `AC\Temp`: it stays as `TempState` does.
        let ordinary = item.rules.iter().any(|r| match r {
            Rule::Files(f) if f.folder.ends_with(r"\AC") && !f.folder.contains("InputApp") => {
                let temp = Exclude::Tree {
                    folder: format!(r"{}\Temp", f.folder),
                    names: Vec::new(),
                };
                !item.excludes.contains(&temp)
            }
            _ => false,
        });
        let said =
            |s: &str| s.contains("stay") && ["temporary", "saved"].iter().any(|w| s.contains(w));
        if empties || ordinary || !item.loses().is_some_and(said) {
            bad.push(id);
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// What Windows' own apps keep of a person's work that was never saved, and their notes: no offered item
/// lists any of it, whichever app is closed. Where it is: learn.microsoft.com/answers/questions/3873612
/// (Notepad), /answers/a/7607107 (Sticky Notes), and /troubleshoot/microsoft-365-apps/word/
/// recover-lost-unsaved-corrupted-document (Office); the others are what our sorting leaves out.
#[test]
fn unsaved_work_of_windows_apps_is_never_listed() {
    let f = laid_out();
    let local = f.root.join(r"Users\user\AppData\Local");
    let roaming = f.root.join(r"Users\user\AppData\Roaming");
    let app = |name: &str, below: &str| local.join("Packages").join(name).join(below);
    let notepad = "Microsoft.WindowsNotepad_8wekyb3d8bbwe";
    let sticky = "Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe";
    let guid = "0c6f1f3e-5d5c-4a8f-9d5e-2f1b7f0c9a11";
    let mut own = Vec::new();
    for (folder, name) in [
        (app(notepad, r"LocalState\TabState"), format!("{guid}.bin")),
        (
            app(notepad, r"LocalState\TabState"),
            format!("{guid}.0.bin"),
        ),
        (
            app(notepad, r"LocalState\WindowState"),
            format!("{guid}.bin"),
        ),
        (app(notepad, "TempState"), "a.tmp".into()),
        (app(sticky, "LocalState"), "plum.sqlite".into()),
        (app(sticky, "LocalState"), "plum.sqlite-wal".into()),
        (app(sticky, "LocalState"), "plum.sqlite-shm".into()),
        (
            app(sticky, r"LocalState\Legacy"),
            "ThresholdNotes.snt".into(),
        ),
        (app(sticky, "TempState"), "a.png".into()),
        (
            roaming.join(r"Microsoft\Sticky Notes"),
            "StickyNotes.snt".into(),
        ),
        (
            app("Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe", "LocalState"),
            "Recording.m4a".into(),
        ),
        (
            app("Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe", "TempState"),
            "Recording.m4a".into(),
        ),
        (
            app(
                "Microsoft.ScreenSketch_8wekyb3d8bbwe",
                r"TempState\Recordings",
            ),
            "a.mp4".into(),
        ),
        (
            app("Microsoft.ScreenSketch_8wekyb3d8bbwe", r"TempState\Snips"),
            "a.png".into(),
        ),
        (
            app(
                "MicrosoftWindows.Client.CBS_cw5n1h2txyewy",
                r"TempState\ScreenClip",
            ),
            "a.png".into(),
        ),
        (
            app("Microsoft.WindowsAlarms_8wekyb3d8bbwe", "LocalState"),
            "Alarms.json".into(),
        ),
        (
            app(
                "microsoft.windowscommunicationsapps_8wekyb3d8bbwe",
                "LocalState",
            ),
            "HxStore.hxd".into(),
        ),
        (local.join(r"Comms\UnistoreDB"), "store.vol".into()),
        (
            local.join(r"Microsoft\Office\UnsavedFiles"),
            "Letter.asd".into(),
        ),
        (
            roaming.join(r"Microsoft\Word"),
            "AutoRecovery save of Letter.asd".into(),
        ),
        (
            local.join(
                r"Microsoft_Corporation\PowerShell_ISE.exe_StrongName_a\3.0.0.0\AutoSaveFiles",
            ),
            "Untitled1.ps1".into(),
        ),
    ] {
        own.push(write(&folder, &name));
    }
    // It isn't that nothing is found there.
    let web = write(&app(notepad, "AC"), "made");
    let items: Vec<&Item> = definitions().items.iter().collect();
    let options = Options::default();
    let a = analyze(&items, &f.env, &MemoryRegistry::default(), &options);
    assert_eq!(a.stopped, None);
    let mut found = false;
    let mut taken = Vec::new();
    for (item, report) in items.iter().zip(&a.items) {
        for t in &report.targets {
            let path = match t {
                Target::File { path, .. } | Target::Folder { path } => path,
                _ => continue,
            };
            found |= *path == web;
            if own.iter().any(|o| o.starts_with(path)) {
                let path = path.strip_prefix(&f.root).unwrap_or(path);
                taken.push(format!("{} takes {}", item.id, path.display()));
            }
        }
    }
    assert!(found, "nothing was looked at");
    assert!(taken.is_empty(), "{taken:#?}");
}

/// Chromium keeps one set of session files for both. Firefox and those made from it write
/// `sessionstore` in the profile when they close, and keep the copies for a crash in
/// `sessionstore-backups`: an item that leaves those alone takes nothing a crash needs.
#[test]
fn a_crash_is_named_where_the_tabs_it_needs_go_and_only_there() {
    let defs = definitions();
    let mut wrong = Vec::new();
    for item in &defs.items {
        let Some(loses) = item.loses().map(str::to_lowercase) else {
            continue;
        };
        // Tabs the person closed (Midori's list of them) have nothing to do with a crash.
        let tabs = loses.contains("tabs") && !loses.contains("you closed");
        let words = [
            "brought back",
            "closed or crashed",
            "come back",
            "last time",
        ];
        let open = tabs && words.iter().any(|w| loses.contains(w));
        if !open {
            continue;
        }
        let thunderbird = item.id.to_lowercase().contains("thunderbird");
        let goes = item.rules.iter().any(|r| {
            // BleachBit writes its paths with `/`, and the text of a rule doubles every `\`.
            let rule = format!("{r:?}").to_lowercase().replace(r"\\", "/");
            rule.contains("sessionstore-backups")
                || rule.contains("/sessions")
                || rule.contains("last session")
                || (thunderbird && rule.contains("session"))
        });
        if goes != loses.contains("crash") {
            wrong.push((&item.id, loses));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two groups that differ only by a mark or a space would be one program shown twice.
#[test]
fn no_program_is_shown_as_two_groups() {
    let defs = definitions();
    let mut groups: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    for item in &defs.items {
        let plain = item.application.to_lowercase();
        let plain = plain.chars().filter(|c| c.is_alphanumeric()).collect();
        groups.entry(plain).or_default().insert(&item.application);
    }
    groups.retain(|_, names| names.len() > 1);
    assert!(groups.is_empty(), "{groups:#?}");
}

/// Run Cleaner has to refuse what nobody has read: every item says whether it was.
#[test]
fn an_item_nobody_has_read_says_so() {
    let defs = definitions();
    let marked: BTreeSet<String> = defs
        .items
        .iter()
        .chain(&defs.not_offered)
        .filter(|i| i.unread)
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(marked, unread());
    // Before any sorting, nothing passes for read.
    assert!(vendored().iter().all(|i| i.unread));
}

/// What a sorted item deletes, in one line: every part of its rules, so a part added to a rule
/// doesn't compile here until it counts too.
fn deletes(item: &Item) -> String {
    let rule = |r: &Rule| match r {
        Rule::Files(FileRule {
            folder,
            names,
            recurse,
            folders,
            only,
            filter,
            truncate,
            dialect,
        }) => format!(
            "files {folder:?} {names:?} {recurse} {folders:?} {only:?} {:?} {:?} {:?} {:?} {truncate} {dialect:?}",
            filter.regex, filter.nregex, filter.wholeregex, filter.nwholeregex
        ),
        Rule::Registry { key, value } => format!("registry {key:?} {value:?}"),
        Rule::InFile {
            command,
            path,
            details,
        } => format!("in file {command:?} {path:?} {details:?}"),
    };
    let rules: Vec<String> = item.rules.iter().map(rule).collect();
    let excludes: Vec<String> = item
        .excludes
        .iter()
        .map(|e: &Exclude| format!("{e:?}"))
        .collect();
    format!("{}\n-\n{}", rules.join("\n"), excludes.join("\n"))
}

fn fingerprint(item: &Item) -> String {
    fingerprint_without(item, kinds::left_out(&item.id))
}

/// Of an entry with rules left out, also which ones, and the number of every rule it has.
fn fingerprint_without(item: &Item, left_out: &[&str]) -> String {
    let mut read = deletes(item);
    if !left_out.is_empty() {
        read += &format!("\n-\n{}\n-\n{}", item.lines.join("\n"), left_out.join("\n"));
    }
    Sha256::digest(read.as_bytes())[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// An item is sorted for what it deleted when it was read. An update of the vendored files that
/// changes a sorted item's rules fails here, by name, until someone reads it again.
#[test]
fn a_sorted_item_still_deletes_what_was_read() {
    let read: BTreeMap<&str, &str> = include_str!("kinds-read.txt")
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| l.split_once(' ').map(|(print, id)| (id, print)).unwrap())
        .collect();
    let now: BTreeMap<String, String> = vendored()
        .iter()
        .filter(|i| kinds::lookup(&i.id).is_some())
        .map(|i| (i.id.clone(), fingerprint(i)))
        .collect();
    let changed: Vec<String> = now
        .iter()
        .filter(|(id, print)| read.get(id.as_str()) != Some(&print.as_str()))
        .map(|(id, print)| format!("{print} {id}"))
        .collect();
    assert!(
        changed.is_empty(),
        "{} sorted items don't delete what was read any more (or are new). Read what each deletes \
         now, correct its line in kinds/, then put its line here in tests/kinds-read.txt:\n{}",
        changed.len(),
        changed.join("\n")
    );
    let gone: Vec<&&str> = read.keys().filter(|id| !now.contains_key(**id)).collect();
    assert!(gone.is_empty(), "no longer sorted or there: {gone:#?}");
}

/// Any part of a rule changes the fingerprint: the folder, a name, a limit, what is left out.
#[test]
fn a_fingerprint_sees_every_part_of_a_rule() {
    let of =
        |keys: &str| fingerprint(&winapp2::parse("x.ini", &format!("[A *]\n{keys}\n")).items[0]);
    let prints: BTreeSet<String> = [
        r"FileKey1=%AppData%\A|*.log",
        r"FileKey1=%AppData%\B|*.log",
        r"FileKey1=%AppData%\A|*.txt",
        r"FileKey1=%AppData%\A|*.log|RECURSE",
        r"FileKey1=%AppData%\A|*.log|REMOVESELF",
        "FileKey1=%AppData%\\A|*.log\nExcludeKey1=FILE|%AppData%\\A\\|b.log",
        "FileKey1=%AppData%\\A|*.log\nRegKey1=HKCU\\Software\\A",
        "FileKey1=%AppData%\\A|*.log\nRegKey1=HKCU\\Software\\A|B",
    ]
    .iter()
    .map(|k| of(k))
    .collect();
    assert_eq!(prints.len(), 8);
    let bb = |action: &str| {
        let xml = format!(
            r#"<cleaner id="a"><label>A</label><option id="b"><label>B</label><description>C</description><action {action}/></option></cleaner>"#
        );
        fingerprint(
            &cleanerml::parse(Source::BleachBit, "a.xml", &xml)
                .unwrap()
                .items[0],
        )
    };
    let prints: BTreeSet<String> = [
        r#"command="delete" search="walk.files" path="%AppData%\A""#,
        r#"command="delete" search="walk.all" path="%AppData%\A""#,
        r#"command="delete" search="walk.files" path="%AppData%\A" regex="a""#,
        r#"command="delete" search="walk.files" path="%AppData%\A" nregex="a""#,
        r#"command="delete" search="walk.files" path="%AppData%\A" type="f""#,
        r#"command="truncate" search="walk.files" path="%AppData%\A""#,
        r#"command="ini" search="file" path="%AppData%\A" section="a""#,
        r#"command="ini" search="file" path="%AppData%\A" section="b""#,
    ]
    .iter()
    .map(|a| bb(a))
    .collect();
    assert_eq!(prints.len(), 8);
}

/// Which rules are left out counts, and so does the number of each rule of such an entry.
#[test]
fn a_fingerprint_sees_what_is_left_out_and_the_numbers() {
    let item = |keys: &str| {
        winapp2::parse("x.ini", &format!("[A *]\n{keys}\n"))
            .items
            .remove(0)
    };
    let (a, b) = (r"FileKey1=%AppData%\A|*.log", r"FileKey2=%AppData%\B|*");
    let read = item(&format!("{a}\n{b}"));
    let renumbered = item(&format!("{a}\n{}", b.replace("Key2", "Key3")));
    let prints = [
        fingerprint_without(&read, &[]),
        fingerprint_without(&read, &[a]),
        fingerprint_without(&read, &[b]),
        fingerprint_without(&read, &[a, b]),
        fingerprint_without(&renumbered, &[a]),
    ];
    assert_eq!(BTreeSet::from(prints).len(), 5);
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

/// No file here has a second name.
struct OneName;

impl HardLinks for OneName {
    fn of(&self, _: &Path) -> Links {
        Links::One
    }
}

/// Analyze with Mister Cleaner's own folder somewhere no item here looks.
fn analyze(items: &[&Item], env: &Env, registry: &dyn RegistryView, options: &Options) -> Analysis {
    let elsewhere = std::env::temp_dir().join("Mister Cleaner tests, not made");
    let own = OwnFolders::new(&elsewhere, None, [], std::sync::Arc::new(OneName)).unwrap();
    mcl_cleaners::analyze(items, env, registry, &own, options).unwrap()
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

/// Temporary Files: a file made or changed in the last day stays, whichever of the two it was, and
/// so does the folder around it. The time is given, not waited for.
#[test]
fn temporary_files_of_the_last_day_stay() {
    let f = fixture();
    let temp = f.root.join("v").join("Temp");
    let item = definitions()
        .get("winapp2/Windows Temporary Files")
        .unwrap();
    assert_eq!(item.min_age, Some(kinds::SETTLED));
    assert_eq!(item.kind, ItemKind::Safe);
    let made = SystemTime::now();
    let hours = |n: u64| Duration::from_secs(n * 60 * 60);
    let changed = |path: &Path, at: SystemTime| {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    };
    let plain = write(&temp, "plain.tmp");
    let unpacked = write(&temp, "unpacked.txt");
    let attachment = write(&temp.join("mail"), "letter.docx");
    // Unpacked today with an old date; and a letter typed in after it was opened.
    changed(&unpacked, made - hours(24 * 300));
    changed(&attachment, made + hours(20));
    let at = |now: SystemTime| {
        let options = Options {
            now: Some(now),
            ..Options::default()
        };
        let mut a = analyze(&[item], &f.env, &NoRegistry, &options);
        let report = a.items.remove(0);
        let mut paths: Vec<PathBuf> = report
            .targets
            .iter()
            .map(|t| match t {
                Target::File { path, .. } | Target::Folder { path } => path.clone(),
                t => panic!("{t:?}"),
            })
            .collect();
        paths.sort();
        (paths, report.skipped.recent)
    };
    // Made an hour ago: all stay, the two files, the letter and its folder.
    assert_eq!(at(made + hours(1)), (vec![], 4));
    // A day and an hour after: the letter was changed five hours ago.
    let (listed, recent) = at(made + hours(25));
    assert_eq!(recent, 1);
    assert_eq!(listed, [temp.join("mail"), plain.clone(), unpacked.clone()]);
    // Two days after, everything goes.
    let (listed, recent) = at(made + hours(48));
    assert_eq!((listed.len(), recent), (4, 0));
    assert!(listed.contains(&attachment));
    // Another item has no such limit.
    let mut other = item.clone();
    other.min_age = None;
    assert_eq!(
        analyze(&[&other], &f.env, &NoRegistry, &Options::default()).items[0].files,
        3
    );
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

/// A file each name of a rule finds, in the rule's folder.
fn made_for(f: &Fixture, rule: &FileRule) -> Vec<PathBuf> {
    let folder = folder_of(f, &rule.folder);
    let names = if rule.names.is_empty() {
        vec!["*".to_string()]
    } else {
        rule.names.clone()
    };
    names
        .iter()
        .map(|n| write(&folder, &n.replace('*', "made").replace('?', "a")))
        .collect()
}

/// Each entry with rules left out, on a made-up account that has a file for every rule: the ones
/// left out find nothing, whichever other rule reaches the same place, and the rest is still
/// listed.
#[test]
fn what_is_left_out_is_never_listed_and_the_rest_is() {
    let vendored = vendored();
    let mut seen = 0;
    for item in definitions()
        .items
        .iter()
        .filter(|i| !kinds::left_out(&i.id).is_empty())
    {
        seen += 1;
        let whole = Item {
            kind: ItemKind::Loses,
            ..vendored.iter().find(|i| i.id == item.id).unwrap().clone()
        };
        let left_out = kinds::left_out(&item.id);
        assert_eq!(item.rules.len(), item.lines.len(), "{}", item.id);
        assert_eq!(item.rules.len() + left_out.len(), whole.rules.len());
        assert!(!item.lines.iter().any(|l| left_out.contains(&l.as_str())));
        let f = fixture();
        let mut stays = BTreeSet::new();
        let mut files = false;
        for (rule, line) in whole.rules.iter().zip(&whole.lines) {
            let Rule::Files(rule) = rule else { continue };
            let made = made_for(&f, rule);
            if left_out.contains(&line.as_str()) {
                stays.extend(made);
            } else {
                files = true;
            }
        }
        let before: BTreeSet<PathBuf> = listed(&whole, &f.env).into_iter().collect();
        assert!(stays.is_subset(&before), "{}: {stays:#?}", item.id);
        let now: BTreeSet<PathBuf> = listed(item, &f.env).into_iter().collect();
        let taken: Vec<_> = now.intersection(&stays).collect();
        assert!(taken.is_empty(), "{}: {taken:#?}", item.id);
        assert_eq!(!now.is_empty(), files, "{}: nothing is left", item.id);
    }
    assert!(seen >= 40, "{seen}");
}

/// A made-up account laid out as on a PC, so that two ways to write one folder meet.
fn laid_out() -> Fixture {
    let mut f = fixture();
    let local = r"Users\user\AppData\Local";
    for (name, at) in [
        ("UserProfile", r"Users\user"),
        ("AppData", r"Users\user\AppData\Roaming"),
        ("LocalAppData", local),
        ("LocalLowAppData", r"Users\user\AppData\LocalLow"),
        ("LocalAppDataLow", r"Users\user\AppData\LocalLow"),
        ("Temp", r"Users\user\AppData\Local\Temp"),
        ("Tmp", r"Users\user\AppData\Local\Temp"),
        ("Documents", r"Users\user\Documents"),
        ("Music", r"Users\user\Music"),
        ("Pictures", r"Users\user\Pictures"),
        ("Video", r"Users\user\Videos"),
        ("ProgramData", "ProgramData"),
        ("CommonAppData", "ProgramData"),
        ("AllUsersProfile", "ProgramData"),
        ("Public", r"Users\Public"),
        ("WinDir", "Windows"),
        ("SystemRoot", "Windows"),
        ("WindowsSystem", r"Windows\System32"),
        ("SystemDrive", ""),
        ("ProgramFiles", "Program Files"),
        ("ProgramFiles(x86)", "Program Files (x86)"),
        ("ProgramW6432", "Program Files"),
        ("CommonProgramFiles", r"Program Files\Common Files"),
    ] {
        let at = f.root.join(at).to_string_lossy().into_owned();
        f.env.set(name, [at.trim_end_matches('\\').to_string()]);
    }
    f
}

/// A rule's folder in an account laid out as on a PC, each `*` a folder named `any`.
fn laid_out_folder(f: &Fixture, folder: &str) -> Option<PathBuf> {
    let found = pattern::expand(folder, &f.env, pattern::Dialect::Winapp2).ok()?;
    let p = found.first()?;
    let mut path = PathBuf::from(format!("{}\\", p.drive));
    for g in &p.names {
        path.push(match g.as_literal() {
            Some(name) => name.to_string(),
            None => written(folder, g)?,
        });
    }
    Some(path)
}

/// A name `glob`, a part of `folder`, matches.
fn written(folder: &str, glob: &pattern::Glob) -> Option<String> {
    folder
        .split(['\\', '/'])
        .map(|part| part.replace('*', "any").replace('?', "a"))
        .find(|name| glob.matches(name))
}

/// What one entry leaves out, no other entry takes, nor a file that a read entry isn't offered for:
/// every offered item at once, on an account that has a file, key or value for each such rule. Where another rule names its files in the same
/// folder, those are there too.
#[test]
fn no_offered_item_lists_what_another_leaves_out() {
    // Item and entry, with the reason why the item may.
    const ALLOWED: &[(&str, &str)] = &[
        // It names one file, SQL Server Compact's; TurboTax takes every `*.bc`.
        ("winapp2/GS RichCopy 360", "winapp2/Intuit TurboTax"),
        // Only the database manager's logs; its rule is left out for the `*.old` files.
        ("winapp2/Intuit TurboTax", "winapp2/Intuit QuickBooks"),
        // The whole session, its copies too: its sentence says that the tabs can't be brought back.
        (
            "bleachbit/firefox/session",
            "winapp2/Mozilla Firefox Web Browsing Session Backups",
        ),
        (
            "bleachbit/librewolf/session",
            "winapp2/LibreWolf Web Browsing Session Backups",
        ),
        (
            "bleachbit/waterfox/session",
            "winapp2/Waterfox Web Browsing Session Backups",
        ),
        (
            "bleachbit/zen/session",
            "winapp2/Zen Web Browsing Session Backups",
        ),
        // The list of files opened last, which its sentence names; Office's own files stay.
        ("bleachbit/microsoft_office/mru", "winapp2/Microsoft Office"),
        ("winapp2/Windows Taskbar", "winapp2/Microsoft Office"),
        // Only logs; the databases with the conversations stay.
        ("bleachbit/zoom/logs", "winapp2/Zoom"),
        // Only the logs both programs write to; UltraEdit's copies of unsaved files stay.
        ("winapp2/UltraCompare", "winapp2/UltraEdit"),
        // The system account's `*.tmp`; what undoes an installation is elsewhere.
        ("winapp2/Windows Subsystems", "winapp2/Windows Installer"),
    ];
    let defs = definitions();
    let f = laid_out();
    // The names other rules look for, by folder.
    let mut named: BTreeMap<PathBuf, BTreeSet<String>> = BTreeMap::new();
    for r in defs.items.iter().flat_map(|i| &i.rules) {
        let Rule::Files(r) = r else { continue };
        if let Some(folder) = laid_out_folder(&f, &r.folder) {
            named.entry(folder).or_default().extend(
                r.names
                    .iter()
                    .map(|n| n.replace('*', "made").replace('?', "a").to_lowercase()),
            );
        }
    }
    let mut reg = MemoryRegistry::default();
    let mut files: BTreeMap<PathBuf, &str> = BTreeMap::new();
    let mut keys: Vec<(RegKey, Option<String>, &str)> = Vec::new();
    for whole in vendored() {
        let left_out = kinds::left_out(&whole.id);
        let withheld = |i: &&Item| i.source == Source::Winapp2 && !i.unread;
        let not_offered = defs.not_offered.iter().filter(withheld);
        let Some(id) = defs
            .items
            .iter()
            .chain(not_offered)
            .find(|i| i.id == whole.id)
        else {
            continue;
        };
        let withheld = id.kind == ItemKind::NotOffered;
        for (rule, line) in whole.rules.iter().zip(&whole.lines) {
            let counts = if withheld {
                matches!(rule, Rule::Files(_))
            } else {
                left_out.contains(&line.as_str())
            };
            if !counts {
                continue;
            }
            match rule {
                Rule::Files(r) => {
                    let folder = laid_out_folder(&f, &r.folder).expect(line);
                    let masks: Vec<pattern::Glob> = r
                        .names
                        .iter()
                        .map(|n| pattern::Glob::parse(n, r.dialect))
                        .collect();
                    let mut names: BTreeSet<String> = r
                        .names
                        .iter()
                        .map(|n| n.replace('*', "made").replace('?', "a").to_lowercase())
                        .collect();
                    if names.is_empty() {
                        names.insert("made".into());
                    }
                    names.extend(
                        named
                            .get(&folder)
                            .into_iter()
                            .flatten()
                            .filter(|n| masks.is_empty() || masks.iter().any(|m| m.matches(n)))
                            .cloned(),
                    );
                    for n in names {
                        files.insert(write(&folder, &n), &id.id);
                    }
                }
                Rule::Registry { key, value } => {
                    match value {
                        Some(v) => reg.add_value(key, v),
                        None => reg.add_key(key),
                    }
                    keys.push((key.clone(), value.clone(), &id.id));
                }
                Rule::InFile { .. } => unreachable!("{line}"),
            }
        }
    }
    assert!(
        files.len() > 60 && keys.len() > 30,
        "{} {}",
        files.len(),
        keys.len()
    );
    let items: Vec<&Item> = defs.items.iter().collect();
    let a = analyze(&items, &f.env, &reg, &Options::default());
    assert_eq!(a.stopped, None);
    let within = |inner: &RegKey, outer: &RegKey| {
        let (i, o) = (
            inner.to_string().to_lowercase(),
            outer.to_string().to_lowercase(),
        );
        i == o || i.starts_with(&format!("{o}\\"))
    };
    let mut taken = BTreeSet::new();
    for (item, report) in items.iter().zip(&a.items) {
        for t in &report.targets {
            let whose: Vec<&str> = match t {
                Target::File { path, .. } => files.get(path).copied().into_iter().collect(),
                Target::Folder { .. } => vec![],
                Target::RegistryKey { key } => keys
                    .iter()
                    .filter(|(k, _, _)| within(k, key))
                    .map(|k| k.2)
                    .collect(),
                Target::RegistryValue { key, name } => keys
                    .iter()
                    .filter(|(k, v, _)| {
                        v.as_ref().map_or(within(key, k), |v| {
                            k.to_string() == key.to_string() && v.eq_ignore_ascii_case(name)
                        })
                    })
                    .map(|k| k.2)
                    .collect(),
            };
            for id in whose {
                if !ALLOWED.contains(&(item.id.as_str(), id)) {
                    let what =
                        format!("{t:?}").replace(&format!("{:?}", f.root).replace('"', ""), "");
                    taken.insert(format!("{} takes from {id}: {what}", item.id));
                }
            }
        }
    }
    assert!(taken.is_empty(), "{} {taken:#?}", taken.len());
}

/// `*.log*` means logs, and takes the newest changes of a registry hive along (`settings.dat.LOG1`):
/// no offered item takes those without the hive.
#[test]
fn a_hive_keeps_its_logs() {
    const LOGS: [&str; 4] = [
        "settings.dat.LOG1",
        "settings.dat.LOG2",
        "settings.dat{53b39e88-18c4-11ea-a811-000d3aa4692b}.TM.blf",
        "settings.dat{53b39e88-18c4-11ea-a811-000d3aa4692b}.TMContainer00000000000000000001.regtrans-ms",
    ];
    let defs = definitions();
    let kept = |i: &&Item| {
        i.excludes.iter().any(|e| match e {
            Exclude::Files { names, .. } | Exclude::Tree { names, .. } => {
                names.iter().eq(kinds::HIVE_LOGS)
            }
            Exclude::Registry { .. } => false,
        })
    };
    let (new, read): (Vec<&Item>, Vec<&Item>) =
        defs.items.iter().filter(kept).partition(|i| i.unread);
    println!(
        "offered entries that leave a hive its logs: {} read, {} unread",
        read.len(),
        new.len()
    );
    // A Store app's settings, its other hives, and an entry nobody has read.
    for (id, at, unread) in [
        ("winapp2/Windows Notepad", r"\Settings", false),
        ("winapp2/Windows Notepad", r"\Helium", false),
        ("winapp2/Kiwix JS", r"\Settings", true),
    ] {
        let item = defs.get(id).expect(id);
        assert_eq!(item.unread, unread, "{id}");
        let folder = item
            .rules
            .iter()
            .find_map(|r| match r {
                Rule::Files(r) if r.folder.ends_with(at) => Some(&r.folder),
                _ => None,
            })
            .expect(id);
        let f = fixture();
        let folder = folder_of(&f, folder);
        write(&folder, "settings.dat");
        for l in LOGS {
            write(&folder, l);
        }
        let log = write(&folder, "app.log");
        assert_eq!(listed(item, &f.env), [log], "{id}");
        // As the definition has it, the logs go and the hive stays.
        let whole = Item {
            kind: ItemKind::Loses,
            ..vendored().into_iter().find(|i| i.id == id).unwrap()
        };
        assert_eq!(listed(&whole, &f.env).len(), 3, "{id}");
    }
    assert!(read.len() > 100 && !new.is_empty());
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
        let defs = definitions();
        // Also of an item that isn't offered: what it would take is why it isn't.
        let item = Item {
            kind: ItemKind::Loses,
            ..defs
                .items
                .iter()
                .chain(&defs.not_offered)
                .find(|i| i.id == *id)
                .unwrap_or_else(|| panic!("{id}"))
                .clone()
        };
        assert_eq!(listed(&item, &f.env), std::slice::from_ref(&takes), "{id}");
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
