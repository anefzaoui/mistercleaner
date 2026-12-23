//! Plans for made-up accounts in temporary folders, from what Analyze really lists there.

use std::fs;
use std::time::Duration;

use mcl_cleaners::sets::{Head, Lock};
use mcl_cleaners::{Limits, OwnFolders, analyze};

use super::*;
use crate::cleaning::account::{memory_registry, protect, test_env};
use crate::win32::tests::junction;

/// How a SQLite file starts, as long as one can be.
fn database() -> Vec<u8> {
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.resize(512, 0);
    bytes
}

/// Files read as they are; no lock file is held.
struct Plain;

impl Contents for Plain {
    fn head(&self, path: &Path, len: usize) -> Head {
        match fs::read(path) {
            Ok(bytes) => Head::Bytes(bytes[..len.min(bytes.len())].to_vec()),
            Err(_) => Head::Unreadable,
        }
    }
    fn lock(&self, path: &Path) -> Lock {
        match path.exists() {
            true => Lock::Free,
            false => Lock::NotThere,
        }
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    items: Vec<Item>,
    registry: String,
    own: OwnFolders,
    limits: Limits,
    open: HashSet<usize>,
    excluded: Exclusions,
    now: SystemTime,
}

impl World {
    /// Items `A`, `B`, … with these lines each, all of them read by a person.
    fn new(items: &[&str]) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(dir.path()).unwrap();
        let mut text = String::new();
        for (name, lines) in ('A'..).zip(items) {
            text += &format!("[{name} *]\nLangSecRef=3021\n{lines}\n");
        }
        let parsed = mcl_cleaners::winapp2::parse("test", &text);
        assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
        let mut items = parsed.items;
        for item in &mut items {
            item.unread = false;
        }
        World {
            own: protect(&root.join("Mister Cleaner")).unwrap(),
            _dir: dir,
            root,
            items,
            registry: String::new(),
            limits: Limits::default(),
            open: HashSet::new(),
            excluded: Exclusions::default(),
            now: SystemTime::now(),
        }
    }

    fn data(&self, rel: &str) -> PathBuf {
        self.root.join(r"Users\tester\AppData\Roaming").join(rel)
    }

    fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.data(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn analyze(&self) -> Analysis {
        let items: Vec<&Item> = self.items.iter().collect();
        let options = mcl_cleaners::Options {
            limits: self.limits,
            progress: None,
            now: Some(self.now),
        };
        let registry = memory_registry(&self.registry);
        analyze(
            &items,
            &test_env(&self.root),
            &registry,
            &self.own,
            &options,
        )
        .unwrap()
    }

    fn plan_of(
        &self,
        analysis: &Analysis,
        stop: &dyn Fn() -> bool,
    ) -> Result<CleanPlan, NotPlanned> {
        let items: Vec<&Item> = self.items.iter().collect();
        plan(&Ask {
            items: &items,
            analysis,
            env: &test_env(&self.root),
            registry: &memory_registry(&self.registry),
            open: &self.open,
            excluded: &self.excluded,
            contents: &Plain,
            stop,
            now: self.now,
        })
    }

    fn plan(&self) -> CleanPlan {
        self.plan_of(&self.analyze(), &|| false).unwrap()
    }

    /// What goes, each with its item: files and folders below the account's data, or the entry.
    fn goes(&self, plan: &CleanPlan) -> Vec<(String, usize)> {
        let at = |path: &Path| {
            path.strip_prefix(self.data(""))
                .unwrap()
                .display()
                .to_string()
        };
        let name = |change: &Change| match change {
            Change::Clean { path, .. } => at(path),
            Change::RemoveEmptyFolder { path, .. } => format!(r"{}\", at(path)),
            Change::DeleteValue { key, name } => format!("{key}|{name}"),
            Change::DeleteKey { key } => key.to_string(),
            other => panic!("{other:?}"),
        };
        plan.changes.iter().map(|(c, n)| (name(c), *n)).collect()
    }

    fn stays(&self, plan: &CleanPlan) -> Vec<(String, usize, Why)> {
        let at = |path: &Path| {
            path.strip_prefix(self.data(""))
                .unwrap()
                .display()
                .to_string()
        };
        let name = |target: &Target| match target {
            Target::File { path, .. } => at(path),
            Target::Folder { path } => format!(r"{}\", at(path)),
            Target::RegistryValue { key, name } => format!("{key}|{name}"),
            Target::RegistryKey { key } => key.to_string(),
        };
        let mut stays: Vec<_> = plan
            .stays
            .iter()
            .map(|s| (name(&s.target), s.item, s.why))
            .collect();
        stays.sort_by(|a, b| a.0.cmp(&b.0));
        stays
    }
}

fn want(all: &[(&str, usize)]) -> Vec<(String, usize)> {
    all.iter().map(|(name, n)| (name.to_string(), *n)).collect()
}

fn left(all: &[(&str, usize, Why)]) -> Vec<(String, usize, Why)> {
    all.iter()
        .map(|(name, n, why)| (name.to_string(), *n, *why))
        .collect()
}

/// The files of one database are next to each other and named as a set, also one nobody listed; and
/// everything has the number of its place.
#[test]
fn a_database_goes_whole_and_item_by_item() {
    let w = World::new(&[
        r"FileKey1=%AppData%\Z|*.tmp",
        "FileKey1=%AppData%\\D|a.db\nFileKey2=%AppData%\\D|one.txt",
        r"FileKey1=%AppData%\D|a.db-journal",
    ]);
    w.file(r"Z\1.tmp", b"x");
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-journal", b"j");
    w.file(r"D\a.db-wal", b"w");
    w.file(r"D\one.txt", b"x");
    let p = w.plan();
    assert_eq!(w.stays(&p), []);
    let goes = w.goes(&p);
    assert_eq!(goes.len(), 5, "{goes:?}");
    assert_eq!(goes[0], (r"Z\1.tmp".to_string(), 0), "item by item");
    let [set] = &p.sets[..] else {
        panic!("{:?}", p.sets)
    };
    assert_eq!(
        goes[set.first as usize - 1..set.last as usize],
        want(&[(r"D\a.db", 1), (r"D\a.db-journal", 2), (r"D\a.db-wal", 1)]),
        "the one nobody listed belongs to the database's item"
    );
    assert_eq!(set.folders, [(w.data("D"), false)]);
    assert!((set.claims)(&w.data(r"D\a.db-shm")));
    assert!(!(set.claims)(&w.data(r"D\one.txt")));
    // Each change names the folder of its own item.
    for (change, _) in &p.changes {
        let Change::Clean { path, root } = change else {
            panic!("{change:?}")
        };
        assert_eq!(Some(root.as_path()), path.parent());
    }
}

#[test]
fn an_items_exclusion_counts_for_its_own_files() {
    let w = World::new(&[
        "FileKey1=%AppData%\\D|*.txt\nExcludeKey1=FILE|%AppData%\\D\\|both.txt;mine.txt",
        r"FileKey1=%AppData%\D|both.txt",
        "FileKey1=%AppData%\\E|a.db\nExcludeKey1=FILE|%AppData%\\E\\|a.db-wal",
    ]);
    for name in ["both.txt", "mine.txt", "other.txt"] {
        w.file(&format!(r"D\{name}"), b"x");
    }
    w.file(r"E\a.db", &database());
    w.file(r"E\a.db-wal", b"w");
    let p = w.plan();
    assert_eq!(w.goes(&p), want(&[(r"D\other.txt", 0), (r"D\both.txt", 1)]));
    let kept = Why::Set(sets::Why::Kept);
    assert_eq!(w.stays(&p), left(&[(r"E\a.db", 2, kept)]));
}

/// An exclusion of an item that takes nothing there doesn't keep another item's database.
#[test]
fn another_items_exclusion_elsewhere_keeps_nothing() {
    let w = World::new(&[
        "FileKey1=%AppData%\\Z|*.txt\nExcludeKey1=PATH|%AppData%\\|*-wal",
        r"FileKey1=%AppData%\D|a.db",
    ]);
    w.file(r"Z\1.txt", b"x");
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    assert_eq!(w.goes(&w.plan()).len(), 3);
}

#[test]
fn what_the_person_excluded_stays_for_every_item() {
    let mut w = World::new(&[
        "FileKey1=%AppData%\\D|*.*|REMOVESELF\nRegKey1=HKCU\\Software\\X\nRegKey2=HKCU\\Software\\Y",
        r"FileKey1=%AppData%\E|a.db",
        r"FileKey1=%AppData%\F|*.*",
        r"FileKey1=%AppData%\G|*.*",
    ]);
    w.registry = "HKCU\\Software\\X\nHKCU\\Software\\X\\Deep\nHKCU\\Software\\Y".into();
    w.file(r"D\1.txt", b"x");
    w.file(r"D\deep\2.txt", b"x");
    w.file(r"E\a.db", &database());
    w.file(r"E\a.db-wal", b"w");
    w.file(r"F\3.txt", b"x");
    w.file(r"G\4.txt", b"x");
    // Excluded by another path that leads there.
    junction(&w.data("link"), &w.data("G"));
    w.excluded = Exclusions {
        paths: vec![
            w.data(r"D\DEEP"),
            w.data(r"E\a.db-wal"),
            w.data("F"),
            w.data("link"),
        ],
        keys: vec![EngineKey::new(RegRoot::CurrentUser, r"software\x\deep")],
    };
    let p = w.plan();
    assert_eq!(
        w.goes(&p),
        want(&[(r"D\1.txt", 0), (r"HKCU\Software\Y", 0)])
    );
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\", 0, Why::Excluded),
            (r"D\deep\", 0, Why::Excluded),
            (r"D\deep\2.txt", 0, Why::Excluded),
            (r"E\a.db", 1, Why::Set(sets::Why::Kept)),
            (r"F\3.txt", 2, Why::Excluded),
            (r"G\4.txt", 3, Why::Excluded),
            (r"HKCU\Software\X", 0, Why::Excluded),
        ])
    );
}

#[test]
fn nothing_goes_that_an_open_programs_item_lists() {
    let mut w = World::new(&[
        r"FileKey1=%AppData%\D|*.*",
        "FileKey1=%AppData%\\D|both.txt;a.db-wal\nRegKey1=HKCU\\Software\\X|v",
        r"RegKey1=HKCU\Software\X",
    ]);
    w.registry = "HKCU\\Software\\X\nHKCU\\Software\\X|v".into();
    w.file(r"D\both.txt", b"x");
    w.file(r"D\one.txt", b"x");
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    w.open.insert(1);
    let p = w.plan();
    assert_eq!(w.goes(&p), want(&[(r"D\one.txt", 0)]));
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\a.db", 0, Why::Set(sets::Why::Kept)),
            (r"D\a.db-wal", 1, Why::Open),
            (r"D\both.txt", 1, Why::Open),
            (r"HKCU\Software\X", 2, Why::Holds),
            (r"HKCU\Software\X|v", 1, Why::Open),
        ])
    );
    assert_eq!(p.refused, []);
}

#[test]
fn an_item_that_cant_be_cleaned_says_why() {
    let mut w = World::new(&[
        r"FileKey1=%AppData%\D|*.*",
        r"FileKey1=%AppData%\D|both.txt",
        "FileKey1=%AppData%\\D|*.*\nExcludeKey1=PATH|%NoSuchVariable%\\X\\",
    ]);
    w.items[0].unread = true;
    w.file(r"D\both.txt", b"x");
    w.file(r"D\one.txt", b"x");
    let p = w.plan();
    assert_eq!(w.goes(&p), want(&[(r"D\both.txt", 1)]));
    assert_eq!(w.stays(&p), left(&[(r"D\one.txt", 0, Why::Unread)]));
    let [(0, Refused::Unread), (2, Refused::Exclusions(why))] = &p.refused[..] else {
        panic!("{:?}", p.refused)
    };
    assert_eq!(why.len(), 1, "{why:?}");
}

/// The deepest first, after every file, and none that holds something that stays.
#[test]
fn folders_come_last_and_only_when_nothing_in_them_stays() {
    let w = World::new(&[r"FileKey1=%AppData%\D|*.*|REMOVESELF"]);
    w.file(r"D\goes\deep\1.txt", b"x");
    // A database that a crash interrupted.
    w.file(r"D\stays\deep\a.db-wal", b"w");
    w.file(r"D\stays\deep\a.db", &database());
    w.file(r"D\stays\deep\a.db-mj5C2E1A90F", b"unfinished");
    let p = w.plan();
    let goes = w.goes(&p);
    assert_eq!(
        goes,
        want(&[
            (r"D\goes\deep\1.txt", 0),
            (r"D\goes\deep\", 0),
            (r"D\goes\", 0)
        ])
    );
    let folders: Vec<_> = w
        .stays(&p)
        .into_iter()
        .filter(|(name, ..)| name.ends_with('\\'))
        .collect();
    assert_eq!(
        folders,
        left(&[
            (r"D\", 0, Why::Holds),
            (r"D\stays\", 0, Why::Holds),
            (r"D\stays\deep\", 0, Why::Holds)
        ])
    );
}

/// The engine refuses a key when an earlier change is in it, so what goes with a key isn't told
/// twice.
#[test]
fn a_key_goes_once_with_what_is_in_it() {
    let mut w = World::new(&[
        "RegKey1=HKCU\\Software\\X|v\nRegKey2=HKCU\\Software\\X\\Sub\nRegKey3=HKCU\\Software\\XY|v",
        "RegKey1=HKCU\\Software\\x",
    ]);
    w.registry =
        "HKCU\\Software\\X\nHKCU\\Software\\X|v\nHKCU\\Software\\X\\Sub\nHKCU\\Software\\XY|v"
            .into();
    let p = w.plan();
    let goes = w.goes(&p);
    assert_eq!(goes.len(), 2, "{goes:?}");
    assert_eq!(goes[0], (r"HKCU\Software\XY|v".to_string(), 0));
    assert_eq!(goes[1].0.to_lowercase(), r"hkcu\software\x");
    assert_eq!(goes[1].1, 1);
    assert_eq!(w.stays(&p), []);
}

/// A list cut short says so, and half a database in it stays.
#[test]
fn an_analyze_that_ended_early_isnt_the_whole() {
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*"]);
    for name in ["000003.log", "CURRENT", "LOCK", "MANIFEST-000001"] {
        w.file(&format!(r"D\{name}"), b"x");
    }
    assert_eq!(w.plan().cut_short, None);
    assert_eq!(w.plan().changes.len(), 4);
    w.limits.max_targets = 2;
    let p = w.plan();
    assert_eq!(p.cut_short, Some(Stopped::Targets));
    assert_eq!(w.goes(&p), []);
    let part = Why::Set(sets::Why::Part);
    assert!(
        p.stays.len() == 2 && p.stays.iter().all(|s| s.why == part),
        "{p:?}"
    );
}

#[test]
fn a_stop_or_other_items_make_no_plan() {
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*", r"FileKey1=%AppData%\E|*.*"]);
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    let mut analysis = w.analyze();
    // Whenever it comes: at the start, or while files are sorted.
    for after in 0..3 {
        let asked = Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() > after
        };
        let p = w.plan_of(&analysis, &stop);
        assert_eq!(p.unwrap_err(), NotPlanned::Stopped, "after {after}");
    }
    analysis.stopped = Some(Stopped::Cancelled);
    let p = w.plan_of(&analysis, &|| false);
    assert_eq!(p.unwrap_err(), NotPlanned::Stopped);
    w.items.swap(0, 1);
    let p = w.plan_of(&w.analyze(), &|| false);
    assert!(p.is_ok());
    let p = w.plan_of(&analysis, &|| false);
    assert_eq!(p.unwrap_err(), NotPlanned::OtherItems);
}

/// A file that became another name of one of Mister Cleaner's own after Analyze stays, and so does
/// a database when a file beside it is one; the own folders come along whole.
#[test]
fn mister_cleaners_own_files_stay() {
    let w = World::new(&[r"FileKey1=%AppData%\D|*.txt;a.db"]);
    let own = w.root.join("Mister Cleaner");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("settings"), b"x").unwrap();
    w.file(r"D\1.txt", b"x");
    let two = w.file(r"D\2.txt", b"x");
    w.file(r"D\a.db", &database());
    let analysis = w.analyze();
    fs::remove_file(&two).unwrap();
    fs::hard_link(own.join("settings"), &two).unwrap();
    fs::hard_link(own.join("settings"), w.data(r"D\a.db-wal")).unwrap();
    let p = w.plan_of(&analysis, &|| false).unwrap();
    assert_eq!(w.goes(&p), want(&[(r"D\1.txt", 0)]));
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\2.txt", 0, Why::Own),
            (r"D\a.db", 0, Why::Set(sets::Why::Kept))
        ])
    );
    let engine = analysis.plan(&memory_registry("")).unwrap().own;
    assert!(!engine.is_empty());
    assert_eq!(p.own, engine);
}

/// A file nobody listed is asked about its age as its database was.
#[test]
fn a_database_stays_when_the_file_beside_it_is_too_recent() {
    let mut w = World::new(&[r"FileKey1=%AppData%\D|a.db"]);
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    w.now += Duration::from_secs(48 * 3600);
    w.items[0].min_age = Some(Duration::from_secs(24 * 3600));
    assert_eq!(w.plan().changes.len(), 2, "both are old enough");
    let changed = fs::File::options().write(true).open(w.data(r"D\a.db-wal"));
    changed.unwrap().set_modified(w.now).unwrap();
    let p = w.plan();
    assert_eq!(w.goes(&p), []);
    let kept = Why::Set(sets::Why::Kept);
    assert_eq!(w.stays(&p), left(&[(r"D\a.db", 0, kept)]));
}

#[test]
fn a_file_to_empty_stays() {
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*"]);
    for rule in &mut w.items[0].rules {
        if let mcl_cleaners::Rule::Files(rule) = rule {
            rule.truncate = true;
        }
    }
    w.file(r"D\1.txt", b"x");
    let p = w.plan();
    assert_eq!(p.changes, []);
    assert_eq!(w.stays(&p), left(&[(r"D\1.txt", 0, Why::Emptied)]));
}
