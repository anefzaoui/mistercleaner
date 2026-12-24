//! A browser's file that is no database goes as a set of one, with the browser's lock files
//! (`Kind::BrowserFile`, #19). The plan looks only at its locks, so the engine has to refuse for it
//! what it refuses for a single file.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime};

use mcl_changes::{Action, Change, Engine, Exclusions, Outcome, Refusal, SysError};
use mcl_cleaners::{Copies, Env, Item, MemoryRegistry, Options, OwnFolders, sets};

use super::super::super::tests::{junction, lock_bytes, set_every_date};
use super::engine::World;
use crate::cleaning::account::protect;
use crate::cleaning::contents::RealFiles;
use crate::cleaning::hold::NotHeld;
use crate::cleaning::plan::{self, CleanPlan, Why, plan_with_databases};

/// The plan for these lines of a Winapp2 entry, made as the app makes it, `AppData` being `work`.
fn planned(work: &Path, own: &OwnFolders, lines: &str, room: usize, after: &dyn Fn()) -> CleanPlan {
    planned_with(work, own, lines, None, room, after)
}

/// [`planned`] for an item with this age limit; `Temp` is `work` too.
fn planned_with(
    work: &Path,
    own: &OwnFolders,
    lines: &str,
    min_age: Option<Duration>,
    room: usize,
    after: &dyn Fn(),
) -> CleanPlan {
    let text = format!("[Demo *]\nLangSecRef=3021\n{lines}\n");
    let parsed = mcl_cleaners::winapp2::parse("test", &text);
    let mut item = parsed.items[0].clone();
    item.unread = false;
    item.min_age = min_age;
    let items: [&Item; 1] = [&item];
    let env = Env::new()
        .with("AppData", work.to_str().unwrap())
        .with("Temp", work.to_str().unwrap());
    let registry = MemoryRegistry::default();
    let analysis =
        mcl_cleaners::analyze(&items, &env, &registry, own, &Options::default()).unwrap();
    after();
    let files = RealFiles { stop: || false };
    plan_with_databases(&plan::Ask {
        items: &items,
        analysis: &analysis,
        env: &env,
        registry: &registry,
        open: &HashSet::new(),
        excluded: &Exclusions::default(),
        contents: &files,
        cloud: &|path| files.in_cloud(path),
        changed: &|path| files.changed(path),
        room,
        stop: &|| false,
        now: SystemTime::now(),
    })
    .unwrap()
}

#[test]
fn a_browser_file_is_checked_like_a_single_file() {
    let w = World::new();
    // As Analyze lists it: a temporary folder can be named by its short name.
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    let outside = w.root().join("outside");
    std::fs::create_dir(&outside).unwrap();
    let (browser, program) = (work.join("User Data"), work.join("Program"));
    let mut listed = Vec::new();
    // The browser is closed: its `lockfile` isn't there.
    let homes = [browser.join("Default"), program.clone()];
    for home in &homes {
        std::fs::create_dir_all(home.join("link")).unwrap();
        for name in ["goes.tmp", "read-only.tmp", "excluded.tmp", r"link\far.tmp"] {
            let path = home.join(name);
            std::fs::write(&path, b"a file").unwrap();
            listed.push(path);
        }
        // No database yet when the plan is made.
        let path = home.join("database.tmp");
        std::fs::write(&path, b"nothing of the kind yet").unwrap();
        listed.push(path);
        let path = home.join("read-only.tmp");
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&path, rights).unwrap();
    }

    let own = protect(&w.root().join("own")).unwrap();
    let lines = "FileKey1=%AppData%|*.tmp|RECURSE";
    let made = planned(&work, &own, lines, usize::MAX, &|| {});
    assert_eq!(made.stays, []);
    // The browser's are sets of one, each with the browser's lock file.
    assert_eq!(made.sets.len(), 5);
    for set in &made.sets {
        assert_eq!(
            (set.first, &set.locks[..]),
            (set.last, &[browser.join("lockfile")][..])
        );
        let change = &made.changes[set.first as usize - 1].change;
        assert!(change.path().unwrap().0.starts_with(&browser), "{change:?}");
    }
    // After that look, a folder is moved away and a link to it put in its place, and a file becomes a
    // database.
    for (n, home) in homes.iter().enumerate() {
        let far = outside.join(n.to_string());
        std::fs::rename(home.join("link"), &far).unwrap();
        junction(&home.join("link"), &far);
        std::fs::write(home.join("database.tmp"), b"SQLite format 3\0 and more").unwrap();
    }
    let sets: Vec<(u32, u32)> = made.sets.iter().map(|s| (s.first, s.last)).collect();
    let changes: Vec<Change> = made.changes.into_iter().map(|step| step.change).collect();
    assert_eq!(changes.len(), 10);

    let exclusions = Exclusions {
        paths: homes.iter().map(|h| h.join("excluded.tmp")).collect(),
        keys: Vec::new(),
    };
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let mut preview = engine.preview_excluding("Test", changes, exclusions);
    for (first, last) in sets {
        preview = preview.together(first, last);
    }
    for item in preview.items() {
        let Change::Clean { path, .. } = &item.change else {
            panic!("{}", item.text())
        };
        let want = match path.file_name().unwrap().to_str().unwrap() {
            "goes.tmp" | "database.tmp" => Action::Apply,
            "read-only.tmp" => Action::Refused(Refusal::ReadOnly),
            "excluded.tmp" => Action::Refused(Refusal::Excluded),
            _ => Action::Refused(Refusal::Link),
        };
        assert_eq!(item.action, want, "{}", path.display());
    }
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    // One of each kind went; the others stay, the databases too, found as they were to be moved.
    let gone: Vec<_> = listed.iter().filter(|path| !path.exists()).collect();
    assert_eq!(gone, [&listed[0], &listed[5]]);
}

/// The engine is opened with the plan's own folders. A copy of Mister Cleaner that Analyze met keeps
/// its data beside its marker: a change there is refused, whoever asks for it.
#[test]
fn the_engine_protects_what_the_plan_names_as_mister_cleaners_own() {
    let w = World::new();
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    let copy = work.join("Unpacked");
    std::fs::create_dir_all(copy.join("data")).unwrap();
    let settings = copy.join("data").join("settings.tmp");
    let (marker, other) = (copy.join("copy.marker"), copy.join("other.tmp"));
    for path in [&settings, &marker, &other] {
        std::fs::write(path, b"a file").unwrap();
    }
    let own = protect(&w.root().join("own")).unwrap().with_copies(Copies {
        marker: "copy.marker",
        others: &["data"],
    });
    let lines = "FileKey1=%AppData%|*.tmp|RECURSE";
    let made = planned(&work, &own, lines, usize::MAX, &|| {});
    let clean = |path: &Path| Change::Clean {
        path: path.to_owned(),
        root: work.clone(),
    };
    let [step] = &made.changes[..] else {
        panic!("{made:?}")
    };
    assert_eq!(step.change, clean(&other));
    let mut config = w.config();
    config.protected_paths.extend_from_slice(&made.own);
    // What was there already stays protected.
    assert!(config.protected_paths.contains(&w.data()));
    let engine = Engine::open(w.system(), config).expect("engine opens").0;
    let preview = engine.preview(
        "Test",
        vec![clean(&settings), clean(&marker), clean(&other)],
    );
    let actions: Vec<_> = preview.items().iter().map(|i| i.action.clone()).collect();
    let refused = Action::Refused(Refusal::OwnFiles);
    assert_eq!(actions, [refused.clone(), refused, Action::Apply]);
}

/// From the plan to the engine: the database goes whole, with a file nobody listed, and one that a
/// program holds a part of isn't handed over at all.
#[test]
fn a_database_goes_whole_when_it_can_be_held() {
    let w = World::new();
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    let mut database = b"SQLite format 3\0".to_vec();
    database.resize(512, 0);
    let names = ["a.db", "a.db-wal"];
    for folder in ["free", "used"] {
        std::fs::create_dir(work.join(folder)).unwrap();
        std::fs::write(work.join(folder).join(names[0]), &database).unwrap();
        std::fs::write(work.join(folder).join(names[1]), b"changes").unwrap();
    }
    let own = protect(&w.root().join("own")).unwrap();
    let lines = "FileKey1=%AppData%|a.db|RECURSE";
    let made = planned(&work, &own, lines, usize::MAX, &|| {});
    assert_eq!((made.changes.len(), made.sets.len()), (4, 2), "{made:?}");
    let program = std::fs::File::options()
        .read(true)
        .write(true)
        .open(work.join("used").join(names[1]))
        .unwrap();
    lock_bytes(&program, 3, 2);
    let mut config = w.config();
    config.protected_paths.extend_from_slice(&made.own);
    let mut engine = Engine::open(w.system(), config).expect("engine opens").0;
    for set in &made.sets {
        let changes = &made.changes[set.first as usize - 1..set.last as usize];
        let used = changes[0]
            .change
            .path()
            .unwrap()
            .0
            .starts_with(work.join("used"));
        let _held = match set.hold() {
            Ok(held) => held,
            Err(why) => {
                assert_eq!((why, used), (NotHeld::InUse, true));
                continue;
            }
        };
        assert!(!used);
        let changes: Vec<Change> = changes.iter().map(|step| step.change.clone()).collect();
        assert!(set.database);
        let last = names.len() as u32;
        let preview = engine.preview("Test", changes).together(1, last);
        // As the real cleaner says it: without that word the engine leaves what starts like a database.
        let preview = preview.known_database(1, last);
        let report = engine
            .run(&preview, &mut |_: &SysError| true)
            .expect("batch runs");
        assert_eq!(report.done, [1, 2], "{report:?}");
    }
    for name in names {
        assert!(!work.join("free").join(name).exists(), "{name}");
        assert!(work.join("used").join(name).exists(), "{name}");
    }
}

/// The engine's own answers count: its room, and a file that became a folder.
#[test]
fn a_plan_keeps_to_the_engines_room_and_to_files() {
    let w = World::new();
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    for name in ["1.tmp", "2.tmp", "3.tmp"] {
        std::fs::write(work.join(name), b"a file").unwrap();
    }
    let own = protect(&w.root().join("own")).unwrap();
    let engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let lines = "FileKey1=%AppData%|*.tmp";
    let made = planned(&work, &own, lines, 2, &|| {});
    assert_eq!((made.changes.len(), made.waiting()), (2, 1));
    let made = planned(&work, &own, lines, engine.room(), &|| {
        std::fs::remove_file(work.join("2.tmp")).unwrap();
        std::fs::create_dir(work.join("2.tmp")).unwrap();
        std::fs::write(work.join("2.tmp").join("own.txt"), b"a person's").unwrap();
    });
    assert_eq!((made.changes.len(), made.waiting()), (2, 0));
    let [stay] = &made.stays[..] else {
        panic!("{made:?}")
    };
    assert_eq!(stay.why, Why::Set(sets::Why::NoFile));
}

/// A real move, with real dates: what is in an old folder that was moved to the temporary folder just
/// now has old dates everywhere, and stays by its folder's.
#[test]
fn an_old_folder_moved_to_the_temporary_folder_stays() {
    let w = World::new();
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    let own = protect(&w.root().join("own")).unwrap();
    let day = Duration::from_secs(24 * 3600);
    let old = SystemTime::now() - 3 * day;
    let (away, here) = (w.root().join("away"), work.join("was here"));
    for folder in [&away, &here] {
        std::fs::create_dir_all(folder.join("deep")).unwrap();
        for path in ["1.tmp", r"deep\2.tmp", "deep", ""] {
            let path = folder.join(path);
            if path.extension().is_some() {
                std::fs::write(&path, b"a file").unwrap();
            }
        }
        for path in ["1.tmp", r"deep\2.tmp", "deep", ""] {
            set_every_date(&folder.join(path), old);
        }
    }
    let lines = "FileKey1=%Temp%|*.tmp|RECURSE";
    let planned = || planned_with(&work, &own, lines, Some(day), usize::MAX, &|| {});
    let made = planned();
    assert_eq!((made.changes.len(), &made.stays[..]), (2, &[][..]));
    let moved = work.join("moved");
    std::fs::rename(&away, &moved).unwrap();
    let files = RealFiles { stop: || false };
    let later = SystemTime::now() - day;
    assert!(
        files.changed(&moved.join("1.tmp")).unwrap() < later,
        "as old as before"
    );
    let made = planned();
    assert_eq!(made.changes.len(), 2, "{made:?}");
    assert_eq!(made.stays.len(), 2, "{made:?}");
    for stay in &made.stays {
        assert_eq!(stay.why, Why::Recent);
    }
    let goes = |step: &plan::Step| step.change.path().unwrap().0.starts_with(&here);
    assert!(made.changes.iter().all(goes), "{made:?}");
}
