//! Plans for made-up accounts in temporary folders, from what Analyze really lists there.

use std::fs;
use std::time::Duration;

use mcl_cleaners::sets::{Head, Lock};
use mcl_cleaners::{Limits, OwnFolders, analyze};

use super::*;

#[cfg(windows)]
mod hold;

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
    /// The values that name what waits for a restart, each with its lines; `None`: no text.
    restart: Vec<(&'static str, Option<String>)>,
    /// Below the account's data: what is kept in the cloud.
    cloud: Vec<&'static str>,
    room: usize,
    rules: Rules,
    /// The plan as the app gets it, whatever `rules` says.
    as_it_is: bool,
    /// Below the account's data, or beside it: what the file system changed just now, whatever its dates say.
    moved: Vec<&'static str>,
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
            restart: Vec::new(),
            cloud: Vec::new(),
            room: usize::MAX,
            // As it will be: that databases stay until then has tests of its own.
            rules: Rules {
                databases: true,
                ..Rules::now()
            },
            as_it_is: false,
            moved: Vec::new(),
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
        let ask = Ask {
            items: &items,
            analysis,
            env: &test_env(&self.root),
            registry: &self.registry_now(),
            open: &self.open,
            excluded: &self.excluded,
            contents: &Plain,
            cloud: &|path| self.cloud.iter().any(|c| path.starts_with(self.data(c))),
            changed: &|path| {
                let moved = self.moved.iter().any(|m| match m.strip_prefix(r"..\") {
                    Some(beside) => path == self.root.join(r"Users\tester\AppData").join(beside),
                    None => path == self.data(m),
                });
                Some(if moved {
                    self.now
                } else {
                    SystemTime::UNIX_EPOCH
                })
            },
            room: self.room,
            stop,
            now: self.now,
        };
        match self.as_it_is {
            true => plan(&ask),
            false => plan_with(&ask, self.rules),
        }
    }

    /// What is in the registry; `restart` and what waits for a restart, as Windows writes it.
    fn registry_now(&self) -> mcl_cleaners::MemoryRegistry {
        let mut registry = memory_registry(&self.registry);
        for (value, text) in &self.restart {
            let key = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager";
            let key = RegKey::parse(key).unwrap();
            match text {
                Some(text) => registry.add_text(&key, value, text),
                None => registry.add_value(&key, value),
            }
        }
        registry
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
        plan.changes
            .iter()
            .map(|s| (name(&s.change), s.item))
            .collect()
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
    for step in &p.changes {
        let Change::Clean { path, root } = &step.change else {
            panic!("{step:?}")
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
        "RegKey1=HKCU\\Software\\Z\\In|v\nRegKey2=HKCU\\Software\\ZZ|v",
    ]);
    w.registry = "HKCU\\Software\\X\nHKCU\\Software\\X\\Deep\nHKCU\\Software\\Y\nHKCU\\Software\\Z\\In|v\nHKCU\\Software\\ZZ|v".into();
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
        keys: vec![
            EngineKey::new(RegRoot::CurrentUser, r"software\x\deep"),
            EngineKey::new(RegRoot::CurrentUser, r"software\z"),
        ],
    };
    let p = w.plan();
    assert_eq!(
        w.goes(&p),
        want(&[
            (r"D\1.txt", 0),
            (r"HKCU\Software\ZZ|v", 4),
            (r"HKCU\Software\Y", 0)
        ])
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
            (r"HKCU\Software\Z\In|v", 4, Why::Excluded),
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

/// Only so many files go at once, a database with all its files or not at all; what doesn't fit is
/// counted for the page, and a folder with something in it that waits isn't tried.
#[test]
fn what_doesnt_fit_waits_and_is_counted() {
    let mut w = World::new(&[
        r"FileKey1=%AppData%\Z|*.tmp",
        "FileKey1=%AppData%\\D|a.db;one.txt|REMOVESELF\nFileKey2=%AppData%\\E|*.*|REMOVESELF",
    ]);
    w.file(r"Z\1.tmp", b"x");
    w.file(r"Z\2.tmp", b"x");
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    w.file(r"D\one.txt", b"x");
    w.file(r"E\two.txt", b"x");
    let p = w.plan();
    assert_eq!((p.changes.len(), p.waiting()), (8, 0), "all of it fits");
    let all = [
        (
            3,
            vec![(r"Z\1.tmp", 0), (r"Z\2.tmp", 0), (r"D\one.txt", 1)],
            3,
        ),
        (
            4,
            vec![
                (r"Z\1.tmp", 0),
                (r"Z\2.tmp", 0),
                (r"D\a.db", 1),
                (r"D\a.db-wal", 1),
            ],
            2,
        ),
        (0, vec![], 6),
    ];
    for (room, goes, waits) in all {
        w.room = room;
        let p = w.plan();
        let mut told: Vec<String> = w.goes(&p).into_iter().map(|(name, _)| name).collect();
        let mut names: Vec<_> = goes.iter().map(|(name, _)| name.to_string()).collect();
        told.sort();
        names.sort();
        assert_eq!(told, names, "room for {room}");
        assert_eq!(p.waiting(), waits, "room for {room}");
        assert_eq!(p.wait[0], if room == 0 { 2 } else { 0 });
        let stays = w.stays(&p);
        assert!(
            stays.iter().all(|(_, _, why)| *why == Why::Holds) && stays.len() == 2,
            "both folders hold what waits: {stays:?}"
        );
    }
    // Room for the files, and none for the folders they were in.
    w.room = 6;
    let p = w.plan();
    assert_eq!((p.changes.len(), p.waiting()), (6, 0));
    assert_eq!(
        w.stays(&p),
        left(&[(r"D\", 1, Why::NoRoom), (r"E\", 1, Why::NoRoom)])
    );
    // Whatever room the engine has, one plan has no more than this.
    w.rules.most = 6;
    w.room = usize::MAX;
    assert_eq!(w.plan().changes.len(), 6);
    assert_eq!(Rules::now().most, 50_000);
    // A database with more files than that would wait for ever.
    w.rules.most = 1;
    let p = w.plan();
    let too_many: Vec<_> = w
        .stays(&p)
        .into_iter()
        .filter(|s| s.2 == Why::TooMany)
        .collect();
    assert_eq!(too_many, left(&[(r"D\a.db", 1, Why::TooMany)]));
}

/// What is kept in the cloud would go from the person's other devices too: one file keeps the whole
/// database, and an empty folder stays.
#[test]
fn nothing_kept_in_the_cloud_goes() {
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*|REMOVESELF"]);
    w.file(r"D\a\a.db", &database());
    w.file(r"D\a\a.db-wal", b"w");
    w.file(r"D\b\1.txt", b"x");
    assert_eq!(w.plan().stays, []);
    w.cloud = vec![r"D\a", r"D\b"];
    let p = w.plan();
    // The engine asks it of a file by itself, once more right before it goes.
    assert_eq!(w.goes(&p), want(&[(r"D\b\1.txt", 0)]));
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\", 0, Why::Holds),
            (r"D\a\", 0, Why::Holds),
            (r"D\a\a.db", 0, Why::Cloud),
            (r"D\a\a.db-wal", 0, Why::Cloud),
            (r"D\b\", 0, Why::Cloud),
        ])
    );
}

/// Between Analyze and the plan a file was written to, and a folder took the place of another one.
#[test]
fn what_changed_since_analyze_stays() {
    let mut w = World::new(&[
        r"FileKey1=%AppData%\D|*.*",
        r"FileKey1=%AppData%\D|both.txt",
        r"FileKey1=%AppData%\E|*.*",
    ]);
    for name in [
        r"D\1.txt",
        r"D\2.txt",
        r"D\both.txt",
        r"E\3.txt",
        r"E\4.txt",
    ] {
        w.file(name, b"x");
    }
    w.now += Duration::from_secs(48 * 3600);
    w.items[0].min_age = Some(Duration::from_secs(24 * 3600));
    let analysis = w.analyze();
    for name in [r"D\1.txt", r"D\both.txt"] {
        let file = fs::File::options().write(true).open(w.data(name));
        file.unwrap().set_modified(w.now).unwrap();
    }
    fs::remove_file(w.data(r"E\3.txt")).unwrap();
    w.file(r"E\3.txt\inside.txt", b"a person's");
    let p = w.plan_of(&analysis, &|| false).unwrap();
    assert_eq!(
        w.goes(&p),
        want(&[(r"D\2.txt", 0), (r"D\both.txt", 1), (r"E\4.txt", 2)]),
        "the second item has no age limit"
    );
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\1.txt", 0, Why::Recent),
            (r"E\3.txt", 2, Why::Set(sets::Why::NoFile)),
        ])
    );
}

/// Both the plan and what runs it go by the limit: the plan names it with each change, and a file that
/// was moved here since is recent whatever its dates say.
#[test]
fn an_age_limit_goes_with_each_change() {
    let day = Duration::from_secs(24 * 3600);
    let mut w = World::new(&[
        r"FileKey1=%AppData%\D|*.*|RECURSE",
        "FileKey1=%AppData%\\E|*.*\nFileKey2=%AppData%\\F|a.db",
        r"FileKey1=%AppData%\F|*.txt",
    ]);
    for name in [r"D\1.txt", r"D\sub\2.txt", r"D\sub\deep\3.txt", r"E\4.txt"] {
        w.file(name, b"x");
    }
    w.file(r"F\a.db", &database());
    w.file(r"F\a.db-wal", b"w");
    w.file(r"F\5.txt", b"x");
    w.now += 2 * day;
    w.items[0].min_age = Some(day);
    w.items[2].min_age = Some(day);
    let p = w.plan();
    assert_eq!(w.stays(&p), []);
    let settled = Some(w.now - day);
    for step in &p.changes {
        let beside = step.change.path().unwrap().0.ends_with("a.db-wal");
        let want = if step.item == 1 && !beside {
            None
        } else {
            settled
        };
        assert_eq!(step.older_than, want, "{step:?}");
    }
    // The second item has no limit, and folders are asked in the temporary folder only.
    w.moved = vec!["D", r"D\sub", r"D\1.txt", r"E\4.txt"];
    assert_eq!(w.stays(&w.plan()), left(&[(r"D\1.txt", 0, Why::Recent)]));
}

/// A folder moved into the temporary folder today: all that is in it stays, however old it is.
#[test]
fn a_folder_moved_to_the_temporary_folder_stays() {
    let day = Duration::from_secs(24 * 3600);
    let mut w = World::new(&["FileKey1=%Temp%|*.*|RECURSE\nFileKey2=%Temp%\\new|*.*"]);
    w.items[0].min_age = Some(day);
    w.now += 2 * day;
    for name in [r"new\deep\1.txt", r"new\2.txt", r"old\deep\3.txt", "4.txt"] {
        let path = w.root.join(r"Users\tester\AppData\Local\Temp").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }
    let stays = |p: &CleanPlan| -> Vec<String> {
        assert!(p.stays.iter().all(|s| s.why == Why::Recent), "{p:?}");
        let name = |s: &Stay| match &s.target {
            Target::File { path, .. } => path.file_name().unwrap().to_string_lossy().into_owned(),
            other => panic!("{other:?}"),
        };
        let mut names: Vec<_> = p.stays.iter().map(name).collect();
        names.sort();
        names
    };
    assert_eq!(stays(&w.plan()), [""; 0]);
    // The temporary folder itself changes all the time, and a folder deeper down with it: neither says
    // that something was moved here.
    w.moved = vec![r"..\Local\Temp", r"..\Local\Temp\old\deep"];
    assert_eq!(stays(&w.plan()), [""; 0]);
    w.moved = vec![r"..\Local\Temp\new"];
    assert_eq!(stays(&w.plan()), ["1.txt", "2.txt"]);
}

/// Written while the plan is made, after its age was asked: it stays, and so does its database.
#[test]
fn what_is_written_while_the_plan_is_made_stays() {
    let day = Duration::from_secs(24 * 3600);
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*"]);
    w.file(r"D\1.txt", b"x");
    w.file(r"D\2.txt", b"x");
    w.file(r"D\a.db", &database());
    w.file(r"D\a.db-wal", b"w");
    w.now += 2 * day;
    w.items[0].min_age = Some(day);
    let analysis = w.analyze();
    assert_eq!(w.plan_of(&analysis, &|| false).unwrap().changes.len(), 4);
    let asked = Cell::new(false);
    let stop = || {
        // The second time is asked while files are sorted, after their age was.
        if asked.replace(true) {
            for name in [r"D\1.txt", r"D\a.db"] {
                let file = fs::File::options().write(true).open(w.data(name));
                file.unwrap().set_modified(w.now).unwrap();
            }
        }
        false
    };
    let p = w.plan_of(&analysis, &stop).unwrap();
    assert_eq!(w.goes(&p), want(&[(r"D\2.txt", 0)]));
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\1.txt", 0, Why::Recent),
            (r"D\a.db", 0, Why::Recent),
            (r"D\a.db-wal", 0, Why::Recent)
        ])
    );
}

/// A folder made or changed since Analyze is as recent as a file.
#[test]
fn a_recent_folder_stays() {
    let day = Duration::from_secs(24 * 3600);
    let mut w = World::new(&[r"FileKey1=%AppData%\D|*.*|REMOVESELF"]);
    fs::create_dir_all(w.data(r"D\old")).unwrap();
    w.now += 2 * day;
    w.items[0].min_age = Some(day);
    assert_eq!(
        w.goes(&w.plan()),
        want(&[(r"D\old\", 0), (r"D\", 0)]),
        "both are old enough"
    );
    w.moved = vec![r"D\old"];
    assert_eq!(
        w.stays(&w.plan()),
        left(&[(r"D\", 0, Why::Holds), (r"D\old\", 0, Why::Recent)])
    );
}

/// The files count for the first item, and the loss is named from every one that would take them.
#[test]
fn every_item_that_would_take_a_file_is_named() {
    let mut w = World::new(&[
        "FileKey1=%AppData%\\D|*.txt\nRegKey1=HKCU\\Software\\X",
        "FileKey1=%AppData%\\D|both.txt|REMOVESELF",
        "FileKey1=%AppData%\\D|both.txt\nExcludeKey1=FILE|%AppData%\\D\\|both.txt",
        r"RegKey1=HKCU\Software\X\In|v",
        r"FileKey1=%AppData%\E|none.txt",
        r"FileKey1=%AppData%\D|both.txt",
    ]);
    w.items[5].unread = true;
    w.registry = "HKCU\\Software\\X\\In|v".into();
    w.file(r"D\both.txt", b"x");
    w.file(r"D\one.txt", b"x");
    let p = w.plan();
    let takers: Vec<_> = p.changes.iter().map(|s| (s.item, &s.takers[..])).collect();
    let want: [(usize, &[usize]); 4] = [(0, &[0, 1]), (0, &[0]), (1, &[1]), (0, &[0, 3])];
    assert_eq!(takers, want, "{p:?}");
    assert_eq!(p.takers(), [0, 1, 3]);
    // What waits isn't lost now.
    w.room = 0;
    assert_eq!(w.plan().takers(), [0, 3]);
}

/// An item that got an exclusion since Analyze listed its files.
#[test]
fn an_exclusion_counts_also_when_analyze_didnt_know_it() {
    let line = r"FileKey1=%AppData%\D|*.txt";
    let mut w = World::new(&[line]);
    w.file(r"D\1.txt", b"x");
    w.file(r"D\2.txt", b"x");
    let analysis = w.analyze();
    let excluding = format!("{line}\nExcludeKey1=FILE|%AppData%\\D\\|1.txt");
    w.items = World::new(&[&excluding]).items;
    let p = w.plan_of(&analysis, &|| false).unwrap();
    assert_eq!(w.goes(&p), want(&[(r"D\2.txt", 0)]));
    assert_eq!(w.stays(&p), left(&[(r"D\1.txt", 0, Why::Excluded)]));
}

/// Windows' own places are for a clean of their own: they are told apart and take no room.
#[test]
fn windows_own_places_stay_and_take_no_room() {
    let mut w = World::new(&[
        "FileKey1=%WinDir%\\Temp|*.*\nFileKey2=%ProgramData%\\D|*.*\nFileKey3=%SystemDrive%\\Old|*.*\nRegKey1=HKLM\\Software\\X\nRegKey2=HKCR\\.x\\A\\B",
        "FileKey1=%Temp%|*.tmp\nFileKey2=%SystemDrive%\\Users\\tester\\AppData\\Roaming\\D|1.txt",
    ]);
    w.registry = "HKLM\\Software\\X\nHKCR\\.x\\A\\B".into();
    for rel in [
        r"Windows\Temp\1.tmp",
        r"Windows\Temp\2.tmp",
        r"ProgramData\D\1.txt",
        r"Old\1.txt",
        r"Users\tester\AppData\Local\Temp\3.tmp",
        r"Users\tester\AppData\Roaming\D\1.txt",
    ] {
        let path = w.root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }
    w.room = 2;
    let p = w.plan();
    assert_eq!((p.changes.len(), p.waiting()), (2, 0), "{p:?}");
    assert!(p.changes.iter().all(|s| s.item == 1));
    let whys: Vec<Why> = p.stays.iter().map(|s| s.why).collect();
    let count = |why| whys.iter().filter(|w| **w == why).count();
    assert_eq!((count(Why::Windows), count(Why::Nobodys)), (5, 1), "{p:?}");
    // The person's own folders are what the engine is opened with.
    let persons = places::persons(&test_env(&w.root));
    assert!(persons.contains(&w.root.join(r"Users\tester")));
    assert!(!persons.contains(&w.root));
}

/// A folder that no variable names, neither the person's nor Windows'.
#[test]
fn a_place_that_is_nobodys_stays() {
    let mut w = World::new(&[]);
    let place = w.root.join("Elsewhere");
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("1.txt"), b"x").unwrap();
    let env = Env::new().with("AppData", w.data("").display().to_string());
    let sides = Sides::of(&env);
    let path = place.join("1.txt");
    let file = |path: PathBuf| Target::File {
        path,
        size: 1,
        truncate: false,
    };
    assert_eq!(sides.side(&file(path)), Side::Nobody);
    assert_eq!(sides.side(&file(w.data("1.txt"))), Side::Person);
    // A folder that both name isn't the person's alone.
    w.root = PathBuf::from(r"C:\Both");
    let both = Env::new()
        .with("Temp", r"C:\Both")
        .with("SystemDrive", "C:")
        .with("Public", r"c:\both\");
    let side = Sides::of(&both).side(&file(w.root.join("1.txt")));
    assert_eq!(side, Side::Windows);
}

/// An update that waits for a restart keeps its files, in the temporary folder with all that came
/// beside them; what else is there goes.
#[test]
fn what_waits_for_a_restart_stays() {
    let mut w = World::new(&[
        r"FileKey1=%Temp%|*.*|RECURSE",
        r"FileKey1=%AppData%\D|*.*|REMOVESELF",
    ]);
    let temp = w.root.join(r"Users\tester\AppData\Local\Temp");
    for rel in [
        r"setup\deep\new.dll",
        r"setup\help.txt",
        r"setup2\1.txt",
        "old.tmp",
    ] {
        let path = temp.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }
    w.file(r"D\used.dll", b"x");
    w.file(r"D\1.txt", b"x");
    let gone = |p: &CleanPlan| -> Vec<String> {
        let paths = p.changes.iter().map(|s| s.change.path().unwrap().0);
        let mut names: Vec<String> = paths
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let every = [
        "1.txt", "1.txt", "D", "help.txt", "new.dll", "old.tmp", "used.dll",
    ];
    assert_eq!(gone(&w.plan()), every);
    // From, to; and one that is deleted, in the second list.
    let (new, to) = (temp.join(r"SETUP\deep\new.dll"), w.root.join("to.dll"));
    let renamed = format!("\\??\\{}\n!\\??\\{}\n", new.display(), to.display());
    let deleted = format!("\\??\\{}\n\n", w.data(r"D\used.dll").display());
    w.restart = vec![
        ("PendingFileRenameOperations", Some(renamed)),
        ("PendingFileRenameOperations2", Some(deleted)),
    ];
    let p = w.plan();
    assert_eq!(gone(&p), ["1.txt", "1.txt", "old.tmp"]);
    let waiting = p.stays.iter().filter(|s| s.why == Why::Restart);
    assert_eq!(waiting.count(), 4, "three files and the folder: {p:?}");
    // One that can't be read or understood: nothing in the temporary folder goes.
    for lists in [
        ("PendingFileRenameOperations", None),
        (
            "PendingFileRenameOperations2",
            Some("what is this".to_string()),
        ),
    ] {
        w.restart = vec![lists];
        assert_eq!(gone(&w.plan()), ["1.txt", "D", "used.dll"]);
    }
}

/// Until sets are proven, no part of a database goes, listed with the rest or by itself, its main file
/// there or not. This is the plan as the app gets it.
#[test]
fn no_part_of_a_database_goes_yet() {
    assert_eq!(Rules::now().databases, SETS_PROVEN);
    if SETS_PROVEN {
        return;
    }
    let mut w = World::new(&[
        r"FileKey1=%AppData%\Whole|*.*|RECURSE",
        "FileKey1=%AppData%\\Parts|a.db-wal;a.db-journal;a.db-shm\nFileKey2=%AppData%\\Parts\\level|*.log;*.ldb",
        r"FileKey1=%AppData%\Lone|*.*|REMOVESELF",
        r"FileKey1=%AppData%\User Data\Default|*.*",
    ]);
    w.as_it_is = true;
    for folder in ["Whole", "Parts"] {
        w.file(&format!(r"{folder}\a.db"), &database());
        w.file(&format!(r"{folder}\one.db"), &database());
        for end in ["wal", "journal", "shm"] {
            w.file(&format!(r"{folder}\a.db-{end}"), b"x");
        }
        for name in [
            "CURRENT",
            "LOCK",
            "MANIFEST-000001",
            "000003.log",
            "000005.ldb",
        ] {
            w.file(&format!(r"{folder}\level\{name}"), b"x");
        }
    }
    let lone = [
        "a.db-wal",
        "a.db-journal",
        "a.db-shm",
        "000003.log",
        "000005.ldb",
        "000006.sst",
        "NTUSER.DAT{0a}.tm.blf",
        "NTUSER.DAT.LOG1",
        "V0100012.log",
    ];
    for name in &lone[..6] {
        w.file(&format!(r"User Data\Default\{name}"), b"x");
    }
    for name in lone {
        w.file(&format!(r"Lone\{name}"), b"x");
    }
    w.file(r"Whole\plain.log", b"x");
    w.file(r"User Data\Default\plain.txt", b"x");
    let p = w.plan();
    assert_eq!(
        w.goes(&p),
        want(&[(r"Whole\plain.log", 0), (r"User Data\Default\plain.txt", 3)])
    );
    let whys = |why: Why| p.stays.iter().filter(|s| s.why == why).count();
    // Whole: a.db with its three, one.db, the five of LevelDB. Parts: the five that are listed.
    assert_eq!(whys(Why::Database), 10 + 5 + 6 + 9, "{p:?}");
    assert_eq!(whys(Why::Holds), 1, "the folder of the lone ones");
    // The page has a sentence with their number for it, and none when no database is there.
    let stay = p.databases_stay().unwrap();
    assert_eq!(stay.files, 30);
    // Two databases, and one byte in each of the others.
    assert_eq!(stay.bytes, 2 * 512 + 28);
    assert!(
        stay.sentence().starts_with(
            "30 files belong to databases or are named like a part of one, and stay: "
        )
    );
    let one = DatabasesStay { files: 1, bytes: 1 };
    assert!(
        one.sentence().starts_with(
            "1 file belongs to a database or is named like a part of one, and stays: "
        )
    );
    let mut other = World::new(&[r"FileKey1=%AppData%\D|*.*"]);
    other.as_it_is = true;
    other.file(r"D\1.txt", b"x");
    assert_eq!(other.plan().databases_stay(), None);
}

/// While databases stay, each says that and nothing else: closing its browser or waiting would change
/// nothing. What is none keeps its own reason, and so does what the person excluded.
#[test]
fn every_database_says_the_same_reason() {
    let mut w = World::new(&[
        r"FileKey1=%AppData%\Open|*.*",
        r"FileKey1=%AppData%\Old|*.*",
        r"FileKey1=%AppData%\P|*.*",
        r"FileKey1=%AppData%\Not|*.*",
    ]);
    w.rules.databases = false;
    w.open.insert(0);
    for folder in ["Open", "Old", "Not"] {
        // Of an odd size, and with a name that says nothing.
        let cut = [&database()[..], b"cut"].concat();
        w.file(&format!(r"{folder}\cookies"), &cut);
        w.file(&format!(r"{folder}\a.txt"), b"x");
    }
    w.file(r"P\parent.lock", b"");
    w.file(r"P\c.sqlite", &database());
    w.excluded.paths = vec![w.data("Not")];
    w.now += Duration::from_secs(48 * 3600);
    w.items[1].min_age = Some(Duration::from_secs(24 * 3600));
    let analysis = w.analyze();
    for name in [r"Old\cookies", r"Old\a.txt"] {
        let file = fs::File::options().write(true).open(w.data(name));
        file.unwrap().set_modified(w.now).unwrap();
    }
    let p = w.plan_of(&analysis, &|| false).unwrap();
    assert_eq!(w.goes(&p), []);
    let lock = Why::Set(sets::Why::LockFile);
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"Not\a.txt", 3, Why::Excluded),
            (r"Not\cookies", 3, Why::Excluded),
            (r"Old\a.txt", 1, Why::Recent),
            (r"Old\cookies", 1, Why::Database),
            (r"Open\a.txt", 0, Why::Open),
            (r"Open\cookies", 0, Why::Database),
            (r"P\c.sqlite", 2, Why::Database),
            (r"P\parent.lock", 2, lock),
        ])
    );
    assert_eq!(p.databases_stay().unwrap().files, 3);
}

/// What something else deleted since Analyze, or what a link leads to now, isn't said to be Mister
/// Cleaner's own.
#[test]
fn what_is_gone_since_analyze_says_so() {
    let w = World::new(&[
        r"FileKey1=%AppData%\D|*.*",
        r"FileKey1=%AppData%\E|*.*|REMOVESELF",
    ]);
    for name in [r"D\1.txt", r"D\2.txt", r"E\3.txt"] {
        w.file(name, b"x");
    }
    let analysis = w.analyze();
    fs::remove_file(w.data(r"D\1.txt")).unwrap();
    fs::rename(w.data("E"), w.data("moved")).unwrap();
    junction(&w.data("E"), &w.data("moved"));
    let p = w.plan_of(&analysis, &|| false).unwrap();
    assert_eq!(w.goes(&p), want(&[(r"D\2.txt", 0)]));
    assert_eq!(
        w.stays(&p),
        left(&[
            (r"D\1.txt", 0, Why::Gone),
            (r"E\", 1, Why::Gone),
            (r"E\3.txt", 1, Why::Gone),
        ])
    );
}

/// Whatever the files are called and however an item spells their folder: with the switch off nothing
/// of a set goes, with it on only whole sets.
#[cfg(windows)]
#[test]
fn a_set_never_goes_as_single_files() {
    let folder = "A Rather Long Folder Name";
    let mut w = World::new(&["FileKey1=%AppData%\\Placeholder|*.*|RECURSE"]);
    let of = |rel: &str| format!(r"{folder}\{rel}");
    let hive = {
        let mut bytes = b"regf".to_vec();
        bytes.resize(512, 0);
        bytes
    };
    let db = database();
    let parts: [(&str, &[u8]); 9] = [
        ("HISTORY.Db", &db[..]),
        ("history.DB-WAL", b"w"),
        // No name that says it.
        ("odd name.xyz", &db[..]),
        ("no ending", &hive[..]),
        (r"level\Current", b"x"),
        (r"level\Lock", b"x"),
        (r"level\Manifest-000001", b"x"),
        (r"level\000003.LOG", b"x"),
        (r"level\000005.LDB", b"x"),
    ];
    for (name, bytes) in parts {
        w.file(&of(name), bytes);
    }
    // Its database isn't there. And large values whose database isn't listed.
    w.file(&of("Gone.db-Wal"), b"w");
    w.file(&of("plain.txt"), b"x");
    let value = w.file(&of(r"values\1.FILES\7"), b"x");
    w.file(&of(r"values\1.sqlite"), &database());
    let short = crate::win32::tests::short_path(&w.data(folder));
    let spelled = short.file_name().unwrap().to_string_lossy().to_lowercase();
    if spelled == folder.to_lowercase() {
        eprintln!("this volume makes no short names: only another case is tried");
    }
    let lines = format!("FileKey1=%AppData%\\{spelled}|*.*|RECURSE");
    w.items = World::new(&[&lines]).items;
    w.excluded.paths = vec![w.data(&of(r"values\1.sqlite"))];

    w.as_it_is = !SETS_PROVEN;
    w.rules.databases = false;
    let p = w.plan();
    assert_eq!(w.goes(&p), want(&[(of("plain.txt").as_str(), 0)]), "{p:?}");
    assert_eq!(p.sets.len(), 0);
    assert_eq!(p.databases_stay().unwrap().files, parts.len() + 2);

    w.as_it_is = false;
    w.rules.databases = true;
    let p = w.plan();
    let mut sizes: Vec<_> = p.sets.iter().map(|s| s.files.len()).collect();
    sizes.sort();
    assert_eq!(sizes, [1, 1, 2, 5], "{p:?}");
    // Each file of a set is in the changes of its set, and of the others only these go.
    let sets: usize = sizes.iter().sum();
    assert_eq!(p.changes.len(), sets + 2, "{p:?}");
    let goes = |path: &Path| p.changes.iter().any(|s| s.change.path().unwrap().0 == path);
    assert!(goes(&w.data(&of("plain.txt"))) && goes(&w.data(&of("Gone.db-Wal"))));
    assert!(!goes(&value), "its database stays");
}
