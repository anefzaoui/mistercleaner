//! Which listed files are one database (docs/ARCHITECTURE.md). Every file is made up in a
//! temporary folder; no browser and no real profile is looked at.
#![cfg(windows)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use mcl_cleaners::sets::{
    Contents, Group, HEAD, Head, Kind, Lock, Set, Why, group, starts_like_a_database,
};
use mcl_cleaners::{Definitions, Env, MemoryRegistry, Options, OwnFolders, Target};

const SQLITE: &[u8] = b"SQLite format 3\0";
const REGF: &[u8] = b"regf\0\0\0\0";
const ESE: &[u8] = &[1, 2, 3, 4, 0xef, 0xcd, 0xab, 0x89, 0, 0, 0, 0];

struct Place {
    dir: tempfile::TempDir,
    denied: BTreeSet<PathBuf>,
    cloud: BTreeSet<PathBuf>,
    held: BTreeSet<PathBuf>,
    unknown: BTreeSet<PathBuf>,
    keep: BTreeSet<PathBuf>,
    asked: Mutex<Vec<PathBuf>>,
}

impl Contents for Place {
    fn head(&self, path: &Path, len: usize) -> Head {
        self.asked.lock().unwrap().push(path.to_path_buf());
        if self.denied.contains(path) {
            return Head::Unreadable;
        }
        if self.cloud.contains(path) {
            return Head::CloudOnly;
        }
        match fs::read(path) {
            Ok(b) => Head::Bytes(b[..b.len().min(len)].to_vec()),
            Err(_) => Head::NotThere,
        }
    }
    fn lock(&self, path: &Path) -> Lock {
        if self.unknown.contains(path) {
            Lock::Unknown
        } else if self.held.contains(path) {
            Lock::Held
        } else if path.exists() {
            Lock::Free
        } else {
            Lock::NotThere
        }
    }
}

impl Place {
    /// Makes files: `name`, or `name=sqlite|regf|ese|empty`. Any other holds the text "data".
    fn new(files: &[&str]) -> Place {
        let place = Place {
            dir: tempfile::tempdir().unwrap(),
            denied: BTreeSet::new(),
            cloud: BTreeSet::new(),
            held: BTreeSet::new(),
            unknown: BTreeSet::new(),
            keep: BTreeSet::new(),
            asked: Mutex::new(Vec::new()),
        };
        for f in files {
            let (name, what) = f.split_once('=').unwrap_or((f, ""));
            let path = place.at(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let start: &[u8] = match what {
                "sqlite" => SQLITE,
                "regf" => REGF,
                "ese" => ESE,
                "empty" => b"",
                _ => b"data",
            };
            let mut bytes = start.to_vec();
            if matches!(what, "sqlite" | "ese") {
                bytes.resize(4096, 0);
            }
            fs::write(path, bytes).unwrap();
        }
        place
    }
    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn name(&self, path: &Path) -> String {
        let rest = path.strip_prefix(self.dir.path()).unwrap();
        rest.to_string_lossy().into_owned()
    }
    fn groups(&self, listed: &[&str]) -> Vec<Group> {
        let listed: Vec<PathBuf> = listed.iter().map(|n| self.at(n)).collect();
        let groups = group(&listed, &|p| self.keep.contains(p), self);
        // Whatever comes out, each listed file is there exactly once.
        let mut out: Vec<&PathBuf> = groups
            .iter()
            .flat_map(|g| match g {
                Group::Set(s) => s.files.iter().filter(|f| !s.added.contains(f)).collect(),
                Group::Single(p) => vec![p],
                Group::Stays { files, .. } => files.iter().collect::<Vec<_>>(),
            })
            .collect();
        out.sort();
        let mut want: Vec<&PathBuf> = listed.iter().collect();
        want.sort();
        assert_eq!(out, want, "each listed file once");
        // What was there at this look didn't come later: a set knows only its own files.
        for group in &groups {
            if let Group::Set(set) = group {
                for path in claimed(set) {
                    assert!(
                        set.files.contains(&path),
                        "{path:?} came later than {set:?}"
                    );
                }
            }
        }
        groups
    }
    /// The groups as text, sorted: `set a b`, `one a`, `stay a: Why`.
    fn told(&self, listed: &[&str]) -> Vec<String> {
        let names = |f: &[PathBuf]| f.iter().map(|p| self.name(p)).collect::<Vec<_>>().join(" ");
        let mut out: Vec<String> = self
            .groups(listed)
            .iter()
            .map(|g| match g {
                Group::Set(s) => format!("set {}", names(&s.files)),
                Group::Single(p) => format!("one {}", self.name(p)),
                Group::Stays { files, why, .. } => format!("stay {}: {why:?}", names(files)),
            })
            .collect();
        out.sort();
        out
    }
    fn only_set(&self, listed: &[&str]) -> Set {
        match self.groups(listed).as_slice() {
            [Group::Set(s)] => s.clone(),
            other => panic!("not one set: {other:?}"),
        }
    }
}

/// What is in the set's folders now that it knows, looked for as the move does.
fn claimed(set: &Set) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut todo = set.folders();
    while let Some((dir, below)) = todo.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            if below && path.is_dir() {
                todo.push((path, true));
            } else if set.claims(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// Files, what is listed, what comes out.
type Row = (
    &'static [&'static str],
    &'static [&'static str],
    &'static [&'static str],
);

fn check(rows: &[Row]) {
    let mut wrong = Vec::new();
    for (files, listed, want) in rows {
        let got = Place::new(files).told(listed);
        if got != *want {
            wrong.push(format!(
                "{files:?}, listed {listed:?}\n  want {want:?}\n  got  {got:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_sqlite_database_goes_with_its_side_files_or_stays() {
    check(&[
        (&["a.db=sqlite"], &["a.db"], &["set a.db"]),
        (
            &["a.db=sqlite", "a.db-wal"],
            &["a.db"],
            &["set a.db a.db-wal"],
        ),
        (
            &[
                "a.db=sqlite",
                "a.db-shm",
                "a.db-wal",
                "a.db-journal",
                "a.db-mj5C2E1A90F=empty",
            ],
            &["a.db-wal", "a.db"],
            &["set a.db a.db-journal a.db-wal a.db-shm a.db-mj5C2E1A90F"],
        ),
        (
            &["A.db=sqlite", "a.DB-WAL"],
            &["A.db"],
            &["set A.db a.DB-WAL"],
        ),
        // Side files alone never go while the database is there, empty or not.
        (
            &["a.db=sqlite", "a.db-journal"],
            &["a.db-journal"],
            &["stay a.db-journal: Part"],
        ),
        (
            &["a.db=sqlite", "a.db-journal=empty"],
            &["a.db-journal"],
            &["stay a.db-journal: Part"],
        ),
        (
            &["a.db=sqlite", "a.db-wal", "a.db-shm"],
            &["a.db-shm"],
            &["stay a.db-shm: Part"],
        ),
        (
            &["a.db=sqlite", "a.db-shm"],
            &["a.db-shm"],
            &["stay a.db-shm: Part"],
        ),
        // A crash left it, and other databases may need it.
        (
            &["a.db=sqlite", "a.db-mj5C2E1A90F"],
            &["a.db"],
            &["stay a.db: Unfinished"],
        ),
        // The database is gone: what is listed goes, except what others may need.
        (&["a.db-journal"], &["a.db-journal"], &["one a.db-journal"]),
        (
            &["a.db-mj5C2E1A90F"],
            &["a.db-mj5C2E1A90F"],
            &["stay a.db-mj5C2E1A90F: Unfinished"],
        ),
        (
            &["a.db-mj5C2E1A90F=empty"],
            &["a.db-mj5C2E1A90F"],
            &["one a.db-mj5C2E1A90F"],
        ),
        // A folder of that name is no database.
        (&[r"a\x", "a-journal"], &["a-journal"], &["one a-journal"]),
        (
            &["b-mjx.txt", "b=sqlite"],
            &["b-mjx.txt"],
            &["one b-mjx.txt"],
        ),
    ]);
}

#[test]
fn files_only_named_like_a_database_go_together_or_stay() {
    check(&[
        (
            &["notes", "notes-journal"],
            &["notes", "notes-journal"],
            &["set notes notes-journal"],
        ),
        (
            &["notes", "notes-journal"],
            &["notes"],
            &["stay notes: Part"],
        ),
        (
            &["notes", "notes-journal"],
            &["notes-journal"],
            &["stay notes-journal: Part"],
        ),
        // Encrypted: it doesn't start like one.
        (&["a.db", "a.db-wal"], &["a.db"], &["stay a.db: Part"]),
        (&["a.db=empty", "a.db-wal"], &["a.db"], &["stay a.db: Part"]),
        (
            &["a.db=empty", "a.db-wal"],
            &["a.db", "a.db-wal"],
            &["set a.db a.db-wal"],
        ),
    ]);
    let p = Place::new(&["notes", "notes-journal"]);
    assert_eq!(p.only_set(&["notes", "notes-journal"]).kind, Kind::Unsure);
}

const LEVEL: &[&str] = &[
    r"l\CURRENT",
    r"l\LOCK",
    r"l\MANIFEST-000001",
    r"l\000003.log",
    r"l\000005.ldb",
    r"l\LOG",
    r"l\LOG.old",
];

#[test]
fn a_leveldb_folder_goes_whole_or_stays() {
    check(&[
        (
            LEVEL,
            LEVEL,
            &[
                r"one l\LOG",
                r"one l\LOG.old",
                r"set l\CURRENT l\000003.log l\MANIFEST-000001 l\000005.ldb l\LOCK",
            ],
        ),
        (
            LEVEL,
            &[
                r"l\CURRENT",
                r"l\LOCK",
                r"l\MANIFEST-000001",
                r"l\000005.ldb",
            ],
            &[r"stay l\000005.ldb l\CURRENT l\LOCK l\MANIFEST-000001: Part"],
        ),
        (LEVEL, &[r"l\000003.log"], &[r"stay l\000003.log: Part"]),
        // Without LOCK nobody can be kept out.
        (
            &[r"l\CURRENT", r"l\MANIFEST-000001"],
            &[r"l\CURRENT", r"l\MANIFEST-000001"],
            &[r"stay l\CURRENT l\MANIFEST-000001: NoLock"],
        ),
        // No database (any more).
        (
            &[r"l\000003.log", r"l\LOCK"],
            &[r"l\000003.log", r"l\LOCK"],
            &[r"one l\000003.log", r"one l\LOCK"],
        ),
        // Another program's log beside it is no part of it.
        (LEVEL, &[r"l\LOG"], &[r"one l\LOG"]),
    ]);
}

#[test]
fn a_leveldb_folder_of_300_files_is_one_set() {
    let mut files: Vec<String> = (0..297).map(|n| format!(r"l\{n:06}.ldb")).collect();
    files.extend([
        r"l\CURRENT".into(),
        r"l\LOCK".into(),
        r"l\MANIFEST-1".into(),
    ]);
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let set = Place::new(&files).only_set(&files);
    assert_eq!((set.kind, set.files.len()), (Kind::LevelDb, 300));
}

#[test]
fn a_hive_goes_with_its_logs_or_stays() {
    const BLF: &str = "settings.dat{016888bd-6c6f-11de-8d1d-001e0bcde3ec}.TM.blf";
    const REG: &str = "settings.dat{016888bd-6c6f-11de-8d1d-001e0bcde3ec}.TMContainer00000000000000000001.regtrans-ms";
    let p = Place::new(&[
        "settings.dat=regf",
        "settings.dat.LOG1",
        "settings.dat.LOG2=empty",
        BLF,
        REG,
    ]);
    let set = p.only_set(&["settings.dat"]);
    assert_eq!(
        (set.kind, set.files.len(), set.added.len()),
        (Kind::Hive, 5, 4)
    );
    assert_eq!(p.name(&set.files[0]), "settings.dat");
    check(&[
        (
            &["settings.dat=regf", "settings.dat.LOG1=empty", "app.log1"],
            &["settings.dat.LOG1", "app.log1"],
            &["one app.log1", "stay settings.dat.LOG1: Part"],
        ),
        (
            &["settings.dat.LOG1"],
            &["settings.dat.LOG1"],
            &["one settings.dat.LOG1"],
        ),
        (&["foo.dat", "foo.dat.log"], &["foo.dat"], &["one foo.dat"]),
        (
            &["foo.dat", "foo.dat.log"],
            &["foo.dat.log"],
            &["one foo.dat.log"],
        ),
        (
            &["foo.dat", "foo.dat.log"],
            &["foo.dat", "foo.dat.log"],
            &["one foo.dat", "one foo.dat.log"],
        ),
        (&[r"app\x", "app.log"], &["app.log"], &["one app.log"]),
    ]);
}

#[test]
fn what_cant_be_read_stays() {
    for (main, side) in [("a.db", "a.db-wal"), ("s.dat", "s.dat.LOG1")] {
        for listed in [vec![main], vec![side], vec![main, side]] {
            let mut p = Place::new(&[main, side]);
            p.denied.insert(p.at(main));
            assert_eq!(
                p.told(&listed),
                [format!("stay {}: Unreadable", listed.join(" "))]
            );
            let mut p = Place::new(&[main, side]);
            p.cloud.insert(p.at(main));
            assert_eq!(
                p.told(&listed),
                [format!("stay {}: CloudOnly", listed.join(" "))]
            );
        }
    }
}

#[test]
fn one_excluded_or_read_only_file_keeps_the_set() {
    let mut p = Place::new(&["a.db=sqlite", "a.db-wal"]);
    p.keep.insert(p.at("a.db-wal"));
    assert_eq!(p.told(&["a.db"]), ["stay a.db: Kept"]);

    let p = Place::new(&["a.db=sqlite", "a.db-wal"]);
    let wal = p.at("a.db-wal");
    let mut rights = fs::metadata(&wal).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(&wal, rights.clone()).unwrap();
    assert_eq!(
        p.told(&["a.db", "a.db-wal"]),
        ["stay a.db a.db-wal: ReadOnly"]
    );
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    fs::set_permissions(&wal, rights).unwrap();
}

#[test]
fn chromiums_indexeddb_is_two_folders_and_one_set() {
    let l = r"User Data\Default\IndexedDB\https_a.example_0.indexeddb.leveldb";
    let b = r"User Data\Default\IndexedDB\https_a.example_0.indexeddb.blob";
    let files = [
        format!(r"{l}\CURRENT"),
        format!(r"{l}\LOCK"),
        format!(r"{l}\MANIFEST-000001"),
        format!(r"{l}\LOG"),
        format!(r"{b}\1\00\2"),
    ];
    let all: Vec<&str> = files.iter().map(String::as_str).collect();
    let p = Place::new(&all);
    let set = p.only_set(&all);
    assert_eq!((set.kind, set.files.len()), (Kind::IndexedDb, 5));
    assert_eq!(p.name(&set.files[0]), files[0]);
    assert_eq!(p.name(&set.files[4]), files[1], "LOCK goes last");
    // Either folder alone stays.
    assert_eq!(p.told(&all[4..]), [format!("stay {}: Part", files[4])]);
    assert!(p.told(&all[..4])[0].ends_with(": Part"));
}

#[test]
fn a_websites_folder_in_firefox_is_one_set() {
    let s = r"p\storage\default\https+++a.example";
    let files = [
        format!(r"{s}\.metadata-v2"),
        format!(r"{s}\idb\1.sqlite=sqlite"),
        format!(r"{s}\idb\1.files\1"),
        format!(r"{s}\ls\data.sqlite=sqlite"),
    ];
    let mut made: Vec<&str> = files.iter().map(String::as_str).collect();
    made.push(r"p\parent.lock");
    let p = Place::new(&made);
    let all: Vec<&str> = files.iter().map(|f| f.split('=').next().unwrap()).collect();
    let set = p.only_set(&all);
    assert_eq!((set.kind, set.files.len()), (Kind::FirefoxSite, 4));
    assert!(p.told(&all[1..2])[0].ends_with(": Part"));
    // The same without the folder's mark: what the .files folder holds isn't known to go along.
    check(&[(
        &[r"idb\1.sqlite=sqlite", r"idb\1.files\1"],
        &[r"idb\1.sqlite"],
        &[r"stay idb\1.sqlite: FilesBeside"],
    )]);
}

#[test]
fn a_chromium_browsers_service_worker_and_file_system_are_one_set_each() {
    for store in ["Service Worker", "File System"] {
        let a = format!(r"User Data\Default\{store}\x\CURRENT");
        let b = format!(r"User Data\Default\{store}\x\LOCK");
        let c = format!(r"User Data\Default\{store}\y\00000001");
        let p = Place::new(&[r"User Data\Local State", &a, &b, &c]);
        assert_eq!(p.only_set(&[&a, &b, &c]).kind, Kind::ChromiumStore);
        assert_eq!(p.told(&[&c]), [format!("stay {c}: Part")]);
        // Elsewhere a folder of that name is any folder.
        let p = Place::new(&[r"x\File System\1", r"x\File System\2"]);
        assert_eq!(p.told(&[r"x\File System\1"]), [r"one x\File System\1"]);
    }
}

#[test]
fn an_ese_database_stays_with_its_logs() {
    let files = [
        "WebCacheV01.dat=ese",
        "WebCacheV01.jfm",
        "V01.log",
        "V010000A.log",
        "V01.chk",
        "V01res00001.jrs",
    ];
    let p = Place::new(&files);
    for f in files {
        let f = f.split('=').next().unwrap();
        assert_eq!(p.told(&[f]), [format!("stay {f}: Ese")]);
    }
    check(&[
        (&["x.edb=ese"], &["x.edb"], &["stay x.edb: Ese"]),
        // Without its checkpoint: the numbered log says whose the other one is.
        (
            &["V01.log", "V0100012.log", "setup.log"],
            &["V01.log", "V0100012.log", "setup.log"],
            &[
                "one setup.log",
                "stay V01.log: Ese",
                "stay V0100012.log: Ese",
            ],
        ),
        // Pieces chkdsk found, and a log beside them.
        (
            &["FILE0000.CHK", "app.log"],
            &["FILE0000.CHK", "app.log"],
            &["one FILE0000.CHK", "one app.log"],
        ),
        (
            &["edb.chk", "edb.log", "install.log"],
            &["edb.log", "install.log"],
            &["one install.log", "stay edb.log: Ese"],
        ),
    ]);
}

#[test]
fn a_set_stays_while_its_browser_is_open() {
    let fx = [r"p\parent.lock", r"p\cookies.sqlite=sqlite"];
    let cr = [
        r"User Data\Local State",
        r"User Data\Default\History=sqlite",
    ];
    for (files, lock, db) in [
        (fx, r"p\parent.lock", r"p\cookies.sqlite"),
        (cr, r"User Data\lockfile", r"User Data\Default\History"),
    ] {
        let mut p = Place::new(&files);
        // Closed: it goes, and names the lock, so that the move can look again.
        assert_eq!(p.only_set(&[db]).locks, [p.at(lock)]);
        p.held.insert(p.at(lock));
        assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserOpen")]);
        p.unknown.insert(p.at(lock));
        assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserUnknown")]);
    }
}

#[test]
fn a_set_stays_where_it_cant_be_told_whether_the_browser_is_open() {
    const UNKNOWN: &str = "BrowserUnknown";
    let told = |files: &[&str], db: &str| Place::new(files).told(&[db])[0].clone();
    // A program built on Chromium may never make a `lockfile`: that there is none proves nothing.
    for dir in ["Slack", r"App\EBWebView", "Opera Stable"] {
        let (state, db) = (format!(r"{dir}\Local State"), format!(r"{dir}\Cookies"));
        let made = format!("{db}=sqlite");
        assert_eq!(told(&[&state, &made], &db), format!("stay {db}: {UNKNOWN}"));
        // One that is there and free shows that it uses them.
        let lock = format!(r"{dir}\lockfile");
        assert_eq!(told(&[&state, &made, &lock], &db), format!("set {db}"));
    }
    // Chrome's own folder is known by its name too.
    let p = Place::new(&[r"User Data\Default\History=sqlite"]);
    let set = p.only_set(&[r"User Data\Default\History"]);
    assert_eq!(set.locks, [p.at(r"User Data\lockfile")]);
    // A Chromium profile whose folder above isn't known.
    let db = r"x\Default\History";
    let files = [r"x\Default\Preferences", r"x\Default\History=sqlite"];
    assert_eq!(told(&files, db), format!("stay {db}: {UNKNOWN}"));
    // Only a browser makes these, and there is no lock file to ask.
    for f in [
        r"a.indexeddb.leveldb\1.ldb",
        r"storage\default\a\.metadata-v2",
    ] {
        assert_eq!(told(&[f], f), format!("stay {f}: {UNKNOWN}"));
    }
}

#[test]
fn firefoxs_folder_under_local_asks_the_lock_file_under_roaming() {
    let db = r"Local\Mozilla\Firefox\Profiles\x\a.sqlite";
    let made = format!("{db}=sqlite");
    let lock = r"Roaming\Mozilla\Firefox\Profiles\x\parent.lock";
    let mut p = Place::new(&[&made, lock]);
    assert_eq!(p.only_set(&[db]).locks, [p.at(lock)]);
    p.held.insert(p.at(lock));
    assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserOpen")]);
    let p = Place::new(&[&made]);
    assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserUnknown")]);
}

#[test]
fn a_local_folder_moved_elsewhere_keeps_firefoxs_protection() {
    // No folder above it is named `Local` or `Roaming`: which lock file counts can't be told.
    let db = r"Moved\Mozilla\Firefox\Profiles\x\a.sqlite";
    let p = Place::new(&[&format!("{db}=sqlite")]);
    assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserUnknown")]);
}

#[test]
fn an_accounts_folder_below_profiles_is_no_firefox_profile() {
    // A PC whose accounts live in `D:\Profiles\<name>` instead of `C:\Users\<name>`.
    let app = r"Profiles\someone\AppData\Local\App\a.db";
    let own = r"Profiles\someone\Program\b.db";
    let firefox = r"Profiles\someone\AppData\Local\Mozilla\Firefox\Profiles\x\c.sqlite";
    let made: Vec<_> = [app, own, firefox].map(|f| format!("{f}=sqlite")).into();
    let p = Place::new(&made.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(p.only_set(&[app]).locks.is_empty());
    assert!(p.only_set(&[own]).locks.is_empty());
    let want = [format!("stay {firefox}: BrowserUnknown")];
    assert_eq!(p.told(&[firefox]), want);
}

/// A cache of a browser: its lock file, and files of which one tells where the others are.
type Cache = (&'static str, &'static str, &'static [&'static str]);

const CACHES: &[Cache] = &[
    // Blocks: `index` and `data_*` find the entries, large ones are files of their own.
    (
        r"Google\Chrome\User Data\lockfile",
        r"Google\Chrome\User Data\Default\Cache\Cache_Data",
        &["index", "data_0", "data_1", "f_000001"],
    ),
    (
        r"Microsoft\Edge\User Data\lockfile",
        r"Microsoft\Edge\User Data\Default\GPUCache",
        &["index", "data_0", "data_1", "f_000001"],
    ),
    (
        r"Microsoft\Edge\User Data\lockfile",
        r"Microsoft\Edge\User Data\Default\DawnGraphiteCache",
        &["index", "data_0", "data_1"],
    ),
    (
        r"Microsoft\Edge\User Data\lockfile",
        r"Microsoft\Edge\User Data\ShaderCache",
        &["index", "data_0", "data_1"],
    ),
    // One file for each entry, and an index of them.
    (
        r"Vivaldi\User Data\lockfile",
        r"Vivaldi\User Data\Default\Code Cache\js",
        &["index", r"index-dir\the-real-index", "a1_0"],
    ),
    (
        r"BraveSoftware\Brave-Browser\User Data\lockfile",
        r"BraveSoftware\Brave-Browser\User Data\Default\Code Cache\wasm",
        &["index", r"index-dir\the-real-index", "a1_0"],
    ),
    (
        r"Roaming\Mozilla\Firefox\Profiles\x\parent.lock",
        r"Local\Mozilla\Firefox\Profiles\x\cache2",
        &["index", r"entries\A1", r"doomed\1"],
    ),
];

#[test]
fn a_browsers_cache_stays_while_the_browser_is_open() {
    for (lock, dir, files) in CACHES {
        let files: Vec<String> = files.iter().map(|f| format!(r"{dir}\{f}")).collect();
        let listed: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut p = Place::new(&[&listed[..], &[lock]].concat());
        // Closed: each file goes by itself, and names the lock to look at again.
        let mut gone = 0;
        for group in p.groups(&listed) {
            let Group::Set(set) = group else {
                panic!("{group:?}")
            };
            assert_eq!((set.kind, set.files.len()), (Kind::BrowserFile, 1));
            assert_eq!(set.locks, [p.at(lock)]);
            gone += 1;
        }
        assert_eq!(gone, files.len());
        // Open: all stay, though nobody holds the files themselves.
        for (held, why) in [(true, "BrowserOpen"), (false, "BrowserUnknown")] {
            p.held.clear();
            p.unknown.clear();
            if held {
                p.held.insert(p.at(lock));
            } else {
                p.unknown.insert(p.at(lock));
            }
            let mut want: Vec<_> = files.iter().map(|f| format!("stay {f}: {why}")).collect();
            want.sort();
            assert_eq!(p.told(&listed), want);
        }
    }
}

#[test]
fn a_cache_with_no_lock_file_asks_its_own_index() {
    // Opera keeps its cache apart from its profile, and an Electron program may have no lock file.
    for (dir, more) in [
        (r"Local\Opera Software\Opera Stable\Cache\Cache_Data", None),
        (
            r"Roaming\app\Cache\Cache_Data",
            Some(r"Roaming\app\Local State"),
        ),
    ] {
        let at = |f: &str| format!(r"{dir}\{f}");
        let (index, data, large) = (at("index"), at("data_0"), at("f_000001"));
        let listed = [index.as_str(), data.as_str(), large.as_str()];
        let mut made = listed.to_vec();
        made.extend(more);
        let mut p = Place::new(&made);
        for file in [&data, &large] {
            assert!(p.only_set(&[file]).locks.contains(&p.at(&index)), "{file}");
        }
        p.held.insert(p.at(&index));
        let told = p.told(&[&data, &large]);
        let want = [&data, &large].map(|f| format!("stay {f}: BrowserOpen"));
        assert_eq!(told, want);
        // The index itself is opened alone like every file: it isn't its own lock file.
        for group in p.groups(&[&index]) {
            if let Group::Set(set) = group {
                assert!(!set.locks.contains(&p.at(&index)));
            }
        }
    }
    // With one file for each entry nothing is held: such a program's cache goes as before.
    let files = [
        r"app\Local State",
        r"app\Code Cache\js\index",
        r"app\Code Cache\js\a1_0",
    ];
    let mut p = Place::new(&files);
    p.held.insert(p.at(files[1]));
    let told = p.told(&files[2..]);
    assert!(!told[0].starts_with("stay"), "{told:?}");
}

#[test]
fn firefoxs_profile_groups_ask_every_profile() {
    let db = r"Mozilla\Firefox\Profile Groups\1.sqlite";
    let made = format!("{db}=sqlite");
    let locks = ["x", "y"].map(|n| format!(r"Mozilla\Firefox\Profiles\{n}\parent.lock"));
    let ini = r"Mozilla\Firefox\profiles.ini";
    let mut p = Place::new(&[&made, &locks[0], &locks[1], ini]);
    assert_eq!(p.only_set(&[db]).locks, [p.at(&locks[0]), p.at(&locks[1])]);
    p.held.insert(p.at(&locks[1]));
    assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserOpen")]);
    // No profile with a lock file: it can't be told.
    let p = Place::new(&[&made, ini]);
    assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserUnknown")]);
    // The same name in another program.
    let p = Place::new(&[r"app\Profile Groups\1.db=sqlite"]);
    assert!(p.only_set(&[r"app\Profile Groups\1.db"]).locks.is_empty());
}

#[test]
fn firefoxs_cache_stays_when_no_lock_file_of_its_profile_is_found() {
    // The folder under `Local`, and one that was moved away from it.
    for root in ["Local", "Moved"] {
        let dir = format!(r"{root}\Mozilla\Firefox\Profiles\x");
        let files = [r"cache2\entries\A1", r"cache2\index", r"thumbnails\1.png"];
        let files = files.map(|f| format!(r"{dir}\{f}"));
        let listed: Vec<&str> = files.iter().map(String::as_str).collect();
        let want = files
            .each_ref()
            .map(|f| format!("stay {f}: BrowserUnknown"));
        assert_eq!(Place::new(&listed).told(&listed), want);
    }
    // An account's own folder is no profile.
    let own = r"Profiles\someone\AppData\Local\App\a.tmp";
    assert_eq!(Place::new(&[own]).told(&[own]), [format!("one {own}")]);
}

#[test]
fn a_lockfile_counts_only_where_a_chromium_browser_keeps_its_profiles() {
    // Another program's file of that name, in a folder above: held or not, it says nothing.
    let (db, file) = (r"Local\X\App\a.db", r"Local\X\App\a.tmp");
    let made = format!("{db}=sqlite");
    for lock in [r"Local\X\lockfile", r"Local\lockfile", "lockfile"] {
        let mut p = Place::new(&[&made, file, lock]);
        for held in [false, true] {
            if held {
                p.held.insert(p.at(lock));
            }
            assert!(p.only_set(&[db]).locks.is_empty(), "{lock}, held: {held}");
            assert_eq!(p.told(&[file]), [format!("one {file}")]);
            assert_eq!(p.told(&[lock]), [format!("one {lock}")]);
        }
    }
    // Above a browser it doesn't count beside the browser's own.
    let history = r"Local\B\User Data\Default\History";
    let mut p = Place::new(&[&format!("{history}=sqlite"), r"Local\lockfile"]);
    p.held.insert(p.at(r"Local\lockfile"));
    let own = p.at(r"Local\B\User Data\lockfile");
    assert_eq!(p.only_set(&[history]).locks, [own]);
    // A profile's `Preferences` shows the browser, wherever the listed file lies.
    for (preferences, file) in [
        (r"B\Default\Preferences", r"B\Default\Cache\a1_0"),
        (r"B\Work\Preferences", r"B\Work\Cache\a1_0"),
        (r"B\Default\Preferences", r"B\ShaderCache\a1_0"),
        (r"B\Preferences", r"B\Cache\a1_0"),
    ] {
        let lock = r"B\lockfile";
        let mut p = Place::new(&[preferences, file, lock]);
        assert_eq!(p.only_set(&[file]).locks, [p.at(lock)], "{file}");
        p.held.insert(p.at(lock));
        assert_eq!(p.told(&[file]), [format!("stay {file}: BrowserOpen")]);
    }
    for preferences in [r"B\Default\Preferences", r"B\Preferences"] {
        let p = Place::new(&[preferences, r"B\lockfile"]);
        assert_eq!(p.told(&[r"B\lockfile"]), [r"stay B\lockfile: LockFile"]);
    }
}

#[test]
fn firefoxs_profile_groups_ask_the_profiles_that_lie_elsewhere() {
    let db = r"Firefox\Profile Groups\1.sqlite";
    let lock = r"Firefox\Profiles\x\parent.lock";
    let inside = "[Profile0]\nName=x\nIsRelative=1\nPath=Profiles/x\n\n";
    let place = |ini: &str, more: &[&str]| {
        let made = format!("{db}=sqlite");
        let p = Place::new(&[&[made.as_str(), lock, r"Firefox\profiles.ini"], more].concat());
        let ini = ini.replace("HERE", &p.dir.path().to_string_lossy());
        fs::write(p.at(r"Firefox\profiles.ini"), ini).unwrap();
        p
    };
    let unknown = [format!("stay {db}: BrowserUnknown")];
    // Only those in `Profiles`, each named once; lines may end as Windows' do.
    for ini in [inside.to_string(), inside.replace('\n', "\r\n")] {
        let p = place(&ini, &[]);
        assert_eq!(p.only_set(&[db]).locks, [p.at(lock)]);
    }
    // Elsewhere, by its whole path or from the folder of `profiles.ini`.
    let far = r"far\parent.lock";
    let near = r"Firefox\far\parent.lock";
    for (path, far) in [
        ("IsRelative=0\nPath=HERE\\far", far),
        ("Path=HERE\\far\nIsRelative=0", far),
        ("IsRelative=1\nPath=./far", near),
    ] {
        let ini = format!("{inside}[Profile1]\nName=y\n{path}\n");
        let mut p = place(&ini, &[far]);
        assert_eq!(p.only_set(&[db]).locks, [p.at(lock), p.at(far)], "{path}");
        p.held.insert(p.at(far));
        assert_eq!(p.told(&[db]), [format!("stay {db}: BrowserOpen")], "{path}");
        // No lock file there, or a drive that isn't connected.
        assert_eq!(place(&ini, &[]).told(&[db]), unknown, "{path}");
    }
    // What can't be understood is a doubt, and a place on another PC isn't asked.
    for more in [
        "[Profile1]\nPath=HERE\\far\n",
        "[Profile1]\nIsRelative=0\nPath=far\n",
        "[Profile1]\nIsRelative=0\nPath=\\\\server\\share\\far\n",
        "[Profile1]\nIsRelative=1\nPath=HERE\\far\n",
        "[Profile1]\nIsRelative=1\n",
        // Firefox writes no `..`, though its lock file would be found here.
        "[Profile1]\nIsRelative=1\nPath=../far\n",
        "[Profile1]\nIsRelative=0\nPath=HERE\\x\\..\\far\n",
        "\0",
    ] {
        let p = place(&format!("{inside}{more}"), &[far]);
        assert_eq!(p.told(&[db]), unknown, "{more:?}");
    }
    let p = place(&format!("{inside};{}", "x".repeat(1 << 20)), &[]);
    assert_eq!(p.told(&[db]), unknown, "a file too long to be one");
    let mut p = place(inside, &[]);
    p.denied.insert(p.at(r"Firefox\profiles.ini"));
    assert_eq!(p.told(&[db]), unknown);
    p.denied.clear();
    fs::write(p.at(r"Firefox\profiles.ini"), b"[Profile0]\nPath=\xff\n").unwrap();
    assert_eq!(p.told(&[db]), unknown);
}

#[test]
fn a_database_of_any_size_is_known_in_a_browsers_profile() {
    let mut p = Place::new(&[r"p\parent.lock", r"p\cut.sqlite", r"p\small"]);
    let db = p.at(r"p\cut.sqlite");
    fs::write(&db, [SQLITE, &[0; 1000]].concat()).unwrap();
    p.held.insert(p.at(r"p\parent.lock"));
    let want = [
        r"stay p\cut.sqlite: BrowserOpen",
        r"stay p\small: BrowserOpen",
    ];
    assert_eq!(p.told(&[r"p\cut.sqlite", r"p\small"]), want);
}

#[test]
fn a_lone_file_that_cant_be_read_stays() {
    // Windows holds its web cache open: what it is can't be read, and its logs are beside it.
    for (files, name) in [
        (vec!["WebCacheV01.dat", "V01.jrs"], "WebCacheV01.dat"),
        (vec!["a=sqlite"], "a"),
        (vec![r"p\parent.lock", r"p\a=sqlite"], r"p\a"),
    ] {
        let mut p = Place::new(&files);
        p.denied.insert(p.at(name));
        assert_eq!(p.told(&[name]), [format!("stay {name}: Unreadable")]);
        let mut p = Place::new(&files);
        p.cloud.insert(p.at(name));
        assert_eq!(p.told(&[name]), [format!("stay {name}: CloudOnly")]);
    }
}

#[test]
fn a_part_known_by_its_name_stays_whatever_its_size() {
    check(&[(
        &["1.sqlite", r"1.files\1"],
        &["1.sqlite"],
        &["stay 1.sqlite: FilesBeside"],
    )]);
    // An ESE database of an odd size, in a folder with its logs.
    let p = Place::new(&["x.dat", "V01.jrs"]);
    fs::write(p.at("x.dat"), [ESE, &[0; 1001]].concat()).unwrap();
    assert_eq!(p.told(&["x.dat"]), ["stay x.dat: Ese"]);
}

#[test]
fn service_worker_is_one_set_in_any_program() {
    // Qt's browser part has no `Local State`.
    let a = r"QtWebEngine\Default\Service Worker\CacheStorage\1";
    let b = r"QtWebEngine\Default\Service Worker\Database\CURRENT";
    let p = Place::new(&[a, b]);
    assert_eq!(p.told(&[a]), [format!("stay {a}: Part")]);
    let p = Place::new(&[a]);
    assert_eq!(p.told(&[a]), [format!("stay {a}: BrowserUnknown")]);
}

#[test]
fn a_websites_folder_in_firefox_is_known_by_its_place_too() {
    for kind in ["default", "permanent", "temporary", "private"] {
        let a = format!(r"p\storage\{kind}\https+++a.example\cache\caches.sqlite");
        let b = format!(r"p\storage\{kind}\https+++a.example\cache\morgue\1\x.final");
        let p = Place::new(&[r"p\parent.lock", &format!("{a}=sqlite"), &b]);
        assert_eq!(p.told(&[&a]), [format!("stay {a}: Part")]);
        assert_eq!(p.told(&[&b]), [format!("stay {b}: Part")]);
        let set = p.only_set(&[&a, &b]);
        assert_eq!((set.kind, set.files.len()), (Kind::FirefoxSite, 2));
        assert_eq!(set.locks, [p.at(r"p\parent.lock")]);
    }
}

#[test]
fn a_browsers_lock_file_stays() {
    check(&[
        (
            &[r"p\parent.lock"],
            &[r"p\parent.lock"],
            &[r"stay p\parent.lock: LockFile"],
        ),
        (
            &["Local State", "lockfile"],
            &["lockfile"],
            &["stay lockfile: LockFile"],
        ),
        (&["lockfile"], &["lockfile"], &["one lockfile"]),
    ]);
}

#[test]
fn a_set_knows_a_file_that_came_later() {
    let p = Place::new(&["a.db=sqlite"]);
    let set = p.only_set(&["a.db"]);
    assert!(set.claims(&p.at("A.DB-wal")) && set.claims(&p.at("a.db")));
    assert!(!set.claims(&p.at("b.db-wal")) && !set.claims(&p.at(r"x\a.db-wal")));
    let p = Place::new(LEVEL);
    let files: Vec<&str> = LEVEL[..5].to_vec();
    let set = p.only_set(&files);
    assert!(set.claims(&p.at(r"l\000009.log")) && !set.claims(&p.at(r"l\LOG")));
    let p = Place::new(&["s.dat=regf", "s.dat.LOG1"]);
    let set = p.only_set(&["s.dat"]);
    assert!(set.claims(&p.at("s.dat.LOG2")) && !set.claims(&p.at("s.dat.txt")));
    let p = Place::new(&["parent.lock", r"o\.metadata-v2"]);
    let set = p.only_set(&[r"o\.metadata-v2"]);
    assert!(set.claims(&p.at(r"o\cache\x")) && !set.claims(&p.at(r"o2\x")));
}

#[test]
fn a_hive_without_logs_is_a_set_of_one() {
    let p = Place::new(&["s.dat"]);
    fs::write(p.at("s.dat"), [REGF, &[0; 4088]].concat()).unwrap();
    let set = p.only_set(&["s.dat"]);
    assert_eq!((set.kind, set.files.len()), (Kind::Hive, 1));
    // A log that comes later belongs to it.
    assert!(set.claims(&p.at("s.dat.LOG1")));
}

#[test]
fn a_set_names_the_folders_where_a_later_file_would_be() {
    // Real paths, not folded: they are opened.
    let p = Place::new(&[r"Dir\A.db=sqlite"]);
    let set = p.only_set(&[r"Dir\A.db"]);
    assert_eq!(set.folders(), [(p.at("Dir"), false)]);
    let p = Place::new(LEVEL);
    assert_eq!(p.only_set(&LEVEL[..5]).folders(), [(p.at("l"), false)]);
    // Both halves of an IndexedDB, also the one that isn't there yet.
    let dir = r"User Data\Default\IndexedDB\A.indexeddb";
    let files = ["CURRENT", "LOCK", "MANIFEST-1"].map(|f| format!(r"{dir}.leveldb\{f}"));
    let files = files.each_ref().map(String::as_str);
    let p = Place::new(&files);
    let set = p.only_set(&files);
    let halves = ["blob", "leveldb"].map(|end| (p.at(&format!("{dir}.{end}")), true));
    assert_eq!(set.folders(), halves);
    assert!(set.claims(&p.at(&format!(r"{dir}.BLOB\1\00\2"))));
    let p = Place::new(&[r"p\parent.lock", r"p\Cache\a1"]);
    let set = p.only_set(&[r"p\Cache\a1"]);
    assert_eq!(set.folders(), [(p.at(r"p\Cache"), false)]);
}

#[test]
fn what_a_file_that_appears_late_does_to_each_set() {
    const TM: &str = "{016888bd-6c6f-11de-8d1d-001e0bcde3ec}.TM";
    let blf = format!("s.dat{TM}.blf");
    let container = format!("s.dat{TM}Container00000000000000000001.regtrans-ms");
    let site = r"p\storage\default\https+++a.example";
    let (meta, late_site) = (
        format!(r"{site}\.metadata-v2"),
        format!(r"{site}\idb\1.files\1"),
    );
    let worker = r"User Data\Default\Service Worker";
    let (cached, late_worker) = (
        format!(r"{worker}\1"),
        format!(r"{worker}\Database\CURRENT"),
    );
    let idb = r"User Data\Default\IndexedDB\a.indexeddb";
    let idb_files = ["CURRENT", "LOCK", "MANIFEST-1"].map(|f| format!(r"{idb}.leveldb\{f}"));
    let (blob, late_log) = (
        format!(r"{idb}.blob\1\00\2"),
        format!(r"{idb}.leveldb\3.log"),
    );
    let idb_files = idb_files.each_ref().map(String::as_str);
    // The files, their kind, what keeps the set when it appears, and what says nothing.
    type Late<'a> = (&'a [&'a str], Kind, &'a [&'a str], &'a [&'a str]);
    let rows: [Late; 8] = [
        // SQLite: its journals, and Firefox's folder of large values. Not a log of the same name.
        (
            &["1.sqlite=sqlite"],
            Kind::Sqlite,
            &[
                "1.sqlite-wal",
                "1.sqlite-shm",
                "1.sqlite-journal",
                "1.sqlite-mj5C2E1A90F",
                r"1.files\1",
            ],
            &[
                "1.sqlite.log",
                "1.sqlite.LOG1",
                "1.sqlite.LOG2",
                r"2.files\1",
                "2.sqlite-wal",
            ],
        ),
        // A hive: its logs, and what `group` counts to it too.
        (
            &["s.dat=regf", "s.dat.LOG1"],
            Kind::Hive,
            &["s.dat.LOG", "s.dat.LOG2", &blf, &container, "s.dat-journal"],
            &["s.dat.txt", "t.dat.LOG1"],
        ),
        (
            &[r"l\CURRENT", r"l\LOCK", r"l\MANIFEST-1"],
            Kind::LevelDb,
            &[r"l\000003.log", r"l\000005.ldb", r"l\MANIFEST-2"],
            &[r"l\LOG", r"l\LOG.old"],
        ),
        (
            &idb_files,
            Kind::IndexedDb,
            &[&blob, &late_log],
            &[r"User Data\Default\x"],
        ),
        (
            &[r"p\parent.lock", &meta],
            Kind::FirefoxSite,
            &[&late_site],
            &[r"p\x"],
        ),
        (
            &[&cached],
            Kind::ChromiumStore,
            &[&late_worker],
            &[r"User Data\Default\x"],
        ),
        (
            &["1.sqlite", "1.sqlite-wal"],
            Kind::Unsure,
            &["1.sqlite-shm", r"1.files\1"],
            &["1.sqlite.log"],
        ),
        // No database when it was looked at; with one of these beside it, it may be one now.
        (
            &[r"p\parent.lock", r"p\1.sqlite"],
            Kind::BrowserFile,
            &[r"p\1.sqlite-wal", r"p\1.sqlite-journal", r"p\1.files\1"],
            &[r"p\1.sqlite.log", r"p\2"],
        ),
    ];
    let mut wrong = Vec::new();
    for (files, kind, keeps, nothing) in rows {
        for (late, want) in keeps
            .iter()
            .map(|l| (l, true))
            .chain(nothing.iter().map(|l| (l, false)))
        {
            let p = Place::new(files);
            let listed = files
                .iter()
                .map(|f| f.split_once('=').map_or(*f, |(n, _)| n));
            let listed: Vec<&str> = listed.filter(|f| !f.ends_with("parent.lock")).collect();
            let set = p.only_set(&listed);
            assert_eq!(set.kind, kind);
            fs::create_dir_all(p.at(late).parent().unwrap()).unwrap();
            fs::write(p.at(late), b"late").unwrap();
            let later = claimed(&set).iter().any(|f| !set.files.contains(f));
            if later != want {
                wrong.push(format!("{kind:?}, {late}: {later}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_encrypted_database_with_its_large_values_beside_it_stays() {
    // It doesn't start like one, and its journal says that it is one.
    check(&[(
        &["1.sqlite", "1.sqlite-wal", r"1.files\1"],
        &["1.sqlite", "1.sqlite-wal"],
        &["stay 1.sqlite 1.sqlite-wal: FilesBeside"],
    )]);
}

#[test]
fn the_first_bytes_tell_a_database() {
    for head in [SQLITE, REGF, ESE] {
        assert!(starts_like_a_database(head), "{head:?}");
        let mut long = head.to_vec();
        long.resize(4096, 7);
        assert!(starts_like_a_database(&long[..HEAD]), "{head:?}");
    }
    for head in [&b""[..], b"reg", b"SQLite format 3", b"data", &[0; HEAD]] {
        assert!(!starts_like_a_database(head), "{head:?}");
    }
}

/// Whatever its size: only a file too short to start like a database isn't opened.
#[test]
fn every_file_that_can_be_a_database_is_opened() {
    let p = Place::new(&["empty=empty", "short", "f_000001", "cut", "ese", "hive"]);
    fs::write(p.at("short"), b"reg").unwrap();
    fs::write(p.at("cut"), [SQLITE, &[0; 7]].concat()).unwrap();
    fs::write(p.at("ese"), &ESE[..9]).unwrap();
    fs::write(p.at("hive"), b"regf").unwrap();
    assert_eq!(
        p.told(&["empty", "short", "f_000001", "cut", "ese", "hive"]),
        [
            "one empty",
            "one f_000001",
            "one short",
            "set cut",
            "set hive",
            "stay ese: Ese",
        ]
    );
    let asked = p.asked.lock().unwrap().clone();
    assert!(!asked.contains(&p.at("empty")) && !asked.contains(&p.at("short")));
    // Named like the log of the file beside it, and a database by itself.
    let p = Place::new(&["app", "app.log=sqlite"]);
    assert_eq!(p.told(&["app", "app.log"]), ["one app", "set app.log"]);
}

/// Whether a file that stays is one of a database is told apart from why it stays.
#[test]
fn what_stays_says_whether_it_is_a_database() {
    let database = |p: &Place, listed: &[&str]| -> Vec<bool> {
        let groups = p.groups(listed);
        let stays = groups.iter().map(|g| match g {
            Group::Stays { database, .. } => *database,
            other => panic!("{other:?}"),
        });
        stays.collect()
    };
    let part = Place::new(&["a.db=sqlite", "a.db-wal"]);
    assert_eq!(database(&part, &["a.db-wal"]), [true]);
    let ese = Place::new(&["x.edb=ese"]);
    assert_eq!(database(&ese, &["x.edb"]), [true]);
    // Of an open browser a database, and a file of its cache.
    let mut open = Place::new(&[r"p\parent.lock", r"p\c.sqlite=sqlite", r"p\cache"]);
    open.held.insert(open.at(r"p\parent.lock"));
    assert_eq!(database(&open, &[r"p\c.sqlite"]), [true]);
    assert_eq!(database(&open, &[r"p\cache"]), [false]);
    // What can't be read is known by the journal beside it, or not at all.
    for (side, known) in [("a-wal", true), ("a.log1", false)] {
        let mut p = Place::new(&["a", side]);
        p.denied.insert(p.at("a"));
        assert_eq!(database(&p, &["a"]), [known], "{side}");
    }
}

/// Two names that differ only in how a letter is written are two files for Windows, and one here:
/// nothing in their folder goes. The Kelvin sign's small letter is `k`.
#[test]
fn two_files_with_one_name_keep_their_folder() {
    let p = Place::new(&["k.txt", "\u{212A}.txt", "other.txt", r"next\1.txt"]);
    assert_eq!(fs::read_dir(p.dir.path()).unwrap().count(), 4, "two files");
    assert_eq!(
        p.told(&["k.txt", "other.txt", r"next\1.txt"]),
        [r"one next\1.txt", "stay k.txt other.txt: Unreadable"]
    );
}

/// All offered items ticked at once on made-up profiles: whatever they list, no database comes out
/// in part, and closed browsers' databases do go.
#[test]
fn no_offered_item_takes_a_part_of_a_browsers_database() {
    let c = |b: &str| {
        let d = format!(r"Local\{b}\User Data\Default");
        let l = format!(r"{d}\IndexedDB\https_a.example_0.indexeddb");
        vec![
            format!(r"Local\{b}\User Data\Local State"),
            format!(r"{d}\History=sqlite"),
            format!(r"{d}\History-journal=empty"),
            format!(r"{d}\Web Data=sqlite"),
            format!(r"{d}\Web Data-journal=empty"),
            format!(r"{d}\Network\Cookies=sqlite"),
            format!(r"{d}\Network\Cookies-journal"),
            format!(r"{d}\Local Storage\leveldb\CURRENT"),
            format!(r"{d}\Local Storage\leveldb\LOCK"),
            format!(r"{d}\Local Storage\leveldb\MANIFEST-000001"),
            format!(r"{d}\Local Storage\leveldb\000003.log"),
            format!(r"{l}.leveldb\CURRENT"),
            format!(r"{l}.leveldb\LOCK"),
            format!(r"{l}.leveldb\MANIFEST-000001"),
            format!(r"{l}.blob\1\00\2"),
        ]
    };
    let f = r"Roaming\Mozilla\Firefox\Profiles\x.default";
    let mut files: Vec<String> = [c(r"Google\Chrome"), c(r"Microsoft\Edge")].concat();
    files.extend([
        format!(r"{f}\parent.lock"),
        format!(r"{f}\cookies.sqlite=sqlite"),
        format!(r"{f}\cookies.sqlite-wal"),
        format!(r"{f}\cookies.sqlite-shm"),
        format!(r"{f}\storage.sqlite=sqlite"),
        format!(r"{f}\storage.sqlite-wal"),
        format!(r"{f}\storage\default\https+++a.example\.metadata-v2"),
        format!(r"{f}\storage\default\https+++a.example\idb\1.sqlite=sqlite"),
        format!(r"{f}\storage\default\https+++a.example\idb\1.files\1"),
    ]);
    let p = Place::new(&files.iter().map(String::as_str).collect::<Vec<_>>());
    let root = fs::canonicalize(p.dir.path()).unwrap();
    let text = |s: &str| {
        root.join(s)
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string()
    };
    let env = Env::new()
        .with("LocalAppData", text("Local"))
        .with("AppData", text("Roaming"))
        .with("UserProfile", text("Home"));
    let own = OwnFolders::new(
        &root.join("own-program"),
        None,
        vec![],
        std::sync::Arc::new(OneName),
    )
    .unwrap();
    let all = Definitions::load();
    let items: Vec<_> = all.items.iter().collect();
    let found = mcl_cleaners::analyze(
        &items,
        &env,
        &MemoryRegistry::default(),
        &own,
        &Options::default(),
    )
    .unwrap();
    let files_of = |i: &mcl_cleaners::ItemReport| -> Vec<PathBuf> {
        i.targets
            .iter()
            .filter_map(|t| match t {
                Target::File { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect()
    };
    let mut listed: Vec<PathBuf> = found.items.iter().flat_map(files_of).collect();
    listed.sort();
    listed.dedup();
    // Each item alone, too: of what belongs together, all goes or nothing.
    let whole = [
        r"Google\Chrome\User Data\Default\History",
        r"Google\Chrome\User Data\Default\Web Data",
        r"Google\Chrome\User Data\Default\Network\Cookies",
        r"Google\Chrome\User Data\Default\Local Storage\leveldb",
        r"Google\Chrome\User Data\Default\IndexedDB",
        r"Profiles\x.default\cookies.sqlite",
        r"Profiles\x.default\storage.sqlite",
        r"Profiles\x.default\storage\default",
    ];
    let mut taken = 0;
    for item in &found.items {
        let goes: Vec<PathBuf> = group(&files_of(item), &|_| false, &p)
            .into_iter()
            .flat_map(|g| match g {
                Group::Set(s) => s.files,
                Group::Single(one) => vec![one],
                Group::Stays { .. } => vec![],
            })
            .collect();
        for w in whole {
            let there = files.iter().filter(|f| f.contains(w)).count();
            let gone = goes.iter().filter(|f| f.to_string_lossy().contains(w));
            let gone = gone.count();
            assert!(
                gone == 0 || gone == there,
                "{}: {gone} of {there} of {w}",
                item.item
            );
            taken += usize::from(gone > 0);
        }
    }
    assert!(taken >= whole.len(), "only {taken} taken");
    let groups = group(&listed, &|_| false, &p);
    let mut sets = 0;
    let mut wrong = Vec::new();
    for g in &groups {
        match g {
            Group::Set(_) => sets += 1,
            Group::Single(one) => {
                let name = one.file_name().unwrap().to_string_lossy().to_string();
                if name != "Local State" {
                    wrong.push(name);
                }
            }
            Group::Stays { files, why, .. } => {
                if !matches!(why, Why::LockFile) {
                    wrong.push(format!("{why:?}: {files:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Two Chromium browsers with five each, Firefox with three.
    assert_eq!(sets, 13);
}

struct OneName;
impl mcl_cleaners::HardLinks for OneName {
    fn of(&self, _: &Path) -> mcl_cleaners::Links {
        mcl_cleaners::Links::One
    }
}

#[test]
fn every_reason_reads_as_a_sentence_part() {
    for why in [
        Why::Kept,
        Why::Part,
        Why::Ese,
        Why::BrowserOpen,
        Why::NoLock,
    ] {
        let s = why.to_string();
        assert!(
            s.len() < 90 && !s.ends_with('.') && s.starts_with(char::is_lowercase),
            "{s}"
        );
    }
}
