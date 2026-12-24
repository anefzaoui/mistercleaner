//! Files that are worth something only together (#19), on this computer and in a test's own folder: all
//! go or none does, also when Windows refuses in the middle, and no other program gets in between.

use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

use mcl_changes::{
    BatchReport, Change, Engine, ErrorKind, HOLDING, Left, Named, Names, Outcome, Preview,
    SysError, System, UndoError, UndoOptions,
};

use super::super::take_set::MOVED;
use super::super::{Win32System, take_set};
use super::engine::World;
use super::{Entry, Probe, snapshot};

const DB: [&str; 3] = ["a.db", "a.db-wal", "a.db-shm"];

fn yes(_: &SysError) -> bool {
    true
}

/// A world with the database in a folder of its own.
fn world() -> World {
    let w = World::new();
    std::fs::create_dir(folder(&w)).unwrap();
    for name in DB {
        std::fs::write(folder(&w).join(name), format!("SQLite format 3\0 {name}")).unwrap();
    }
    w
}

fn folder(w: &World) -> PathBuf {
    w.work().join("profile")
}

fn place(w: &World, name: &str) -> PathBuf {
    folder(w).join(name)
}

fn held(w: &World, seq: usize) -> PathBuf {
    w.config()
        .dir
        .join(HOLDING)
        .join("b1")
        .join(seq.to_string())
}

fn files(w: &World) -> Vec<Entry> {
    let mut all = snapshot(&Win32System::new(), &folder(w));
    // Its own write time moves with what goes and comes.
    all.retain(|e| !e.0.as_os_str().is_empty());
    all
}

fn open(w: &World) -> Engine<Probe> {
    Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0
}

fn preview(w: &World, engine: &Engine<Probe>) -> Preview {
    let clean = |name: &&str| Change::Clean {
        path: place(w, name),
        root: w.work(),
    };
    let names = Names {
        folder: folder(w),
        below: false,
        which: vec![Named::Starts("a.db".to_owned())],
    };
    engine
        .preview("Test", DB.iter().map(clean).collect())
        .together(1, 3)
        .belongs(1, vec![names])
        .known_database(1, 3)
}

fn run(w: &World, engine: &mut Engine<Probe>) -> BatchReport {
    let preview = preview(w, engine);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    report
}

/// Calls `act` with how many files have moved, at each step of the moves in `during`.
fn while_moving<T>(act: impl FnMut(usize) + 'static, during: impl FnOnce() -> T) -> T {
    MOVED.set(Some(Box::new(act)));
    let r = during();
    MOVED.set(None);
    r
}

#[test]
fn a_set_goes_and_comes_back_exactly() {
    let w = world();
    let before = files(&w);
    let mut engine = open(&w);
    let report = run(&w, &mut engine);
    assert_eq!(report.done, vec![1, 2, 3], "{report:?}");
    assert!(files(&w).is_empty());
    let undo = engine.undo_change(1, 2, UndoOptions::default());
    assert_eq!(undo, Ok(()));
    assert_eq!(files(&w), before);
}

/// Whichever is open in another program, though it shares everything: none goes.
#[test]
fn one_that_is_open_keeps_all_of_it() {
    for name in DB {
        let w = world();
        let before = files(&w);
        let mut engine = open(&w);
        let preview = preview(&w, &engine);
        let mut options = std::fs::OpenOptions::new();
        let other = options.read(true).share_mode(7).open(place(&w, name));
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert!(report.done.is_empty(), "{name}");
        assert!(report.left.iter().all(|l| l.1 == Left::InUse), "{report:?}");
        assert_eq!(report.left.len(), 3);
        drop(other);
        assert_eq!(files(&w), before);
    }
}

/// From the first move to the last, no program can open a file of it, neither one that has moved nor
/// one that hasn't.
#[test]
fn nobody_gets_in_between() {
    let w = world();
    let (at, kept): (Vec<_>, Vec<_>) = (1..=3).map(|n| (place(&w, DB[n - 1]), held(&w, n))).unzip();
    let mut engine = open(&w);
    let look = move |count: usize| {
        for n in 0..3 {
            let now = if n < count { &kept[n] } else { &at[n] };
            let e = std::fs::File::open(now).expect_err("opened");
            // ERROR_SHARING_VIOLATION
            assert_eq!(e.raw_os_error(), Some(32), "{count} moved, file {n}: {e}");
        }
    };
    let report = while_moving(look, || run(&w, &mut engine));
    assert_eq!(report.done.len(), 3);
}

/// Windows refuses a move in the middle: those that moved are back, as they were.
#[test]
fn a_move_that_windows_refuses_brings_all_of_it_back() {
    for at in 1..3 {
        let w = world();
        let before = files(&w);
        let mut engine = open(&w);
        let blocked = held(&w, at + 1);
        let block = move |count| {
            if count == at {
                std::fs::write(&blocked, "in the way").unwrap();
            }
        };
        let report = while_moving(block, || run(&w, &mut engine));
        assert!(report.done.is_empty(), "{report:?}");
        assert_eq!(report.left.len(), 3);
        assert_eq!(files(&w), before, "{at}");
        assert!(!held(&w, 1).exists());
    }
}

/// The same on the way back: a place taken in the last moment, and all are held again, locked.
#[test]
fn an_undo_that_windows_refuses_takes_all_of_it_again() {
    for at in 0..3 {
        let w = world();
        let before = files(&w);
        let mut engine = open(&w);
        run(&w, &mut engine);
        // The last goes back first.
        let taken = place(&w, DB[2 - at]);
        let new = taken.clone();
        let take = move |count| {
            if count == at {
                std::fs::write(&new, "new").unwrap();
            }
        };
        let force = UndoOptions { force: true };
        let undo = while_moving(take, || engine.undo_change(1, 1, force));
        assert!(matches!(undo, Err(UndoError::InTheWay(_))), "{undo:?}");
        assert_eq!(files(&w).len(), 1);
        let sys = w.system();
        for n in 1..=3 {
            let id = sys.file_id(&held(&w, n)).unwrap().expect("held");
            assert!(sys.has_held_security(&held(&w, n), id).unwrap());
        }
        std::fs::remove_file(taken).unwrap();
        assert_eq!(engine.undo_change(1, 1, force), Ok(()));
        assert_eq!(files(&w), before);
    }
}

/// A log that the set never had keeps it, going and coming back.
#[test]
fn a_file_with_a_name_of_the_set_is_in_the_way() {
    let w = world();
    let mut engine = open(&w);
    let journal = place(&w, "A.DB-journal");
    let told = preview(&w, &engine);
    std::fs::write(&journal, "new").unwrap();
    let report = engine.run(&told, &mut yes).expect("batch runs");
    assert_eq!(report.done.len(), 0, "{report:?}");
    std::fs::remove_file(&journal).unwrap();
    let told = preview(&w, &engine);
    assert_eq!(engine.run(&told, &mut yes).expect("runs").done.len(), 3);
    std::fs::write(&journal, "new").unwrap();
    let batch = engine.batches().last().expect("a batch").id;
    match engine.undo_change(batch, 1, UndoOptions { force: true }) {
        Err(UndoError::InTheWay(what)) => assert!(what.ends_with("A.DB-journal"), "{what}"),
        r => panic!("{r:?}"),
    }
    assert_eq!(files(&w).len(), 1);
}

/// The folder went with its profile: it is made anew, once for all of the set.
#[test]
fn a_set_comes_back_into_a_folder_that_is_gone() {
    let w = world();
    let mut engine = open(&w);
    run(&w, &mut engine);
    std::fs::remove_dir(folder(&w)).unwrap();
    assert_eq!(engine.undo_change(1, 3, UndoOptions::default()), Ok(()));
    for name in DB {
        let text = std::fs::read(place(&w, name)).unwrap();
        assert_eq!(text, format!("SQLite format 3\0 {name}").as_bytes());
    }
}

/// A browser's lock file, held open by the browser: the set stays, and it doesn't come back. While the set
/// moves, no browser can open it, and afterwards one can.
#[test]
fn a_lock_file_keeps_the_set_and_the_browser_apart() {
    let w = world();
    let lock = w.work().join("parent.lock");
    std::fs::write(&lock, "").unwrap();
    let before = files(&w);
    let mut engine = open(&w);
    let told = |engine: &Engine<Probe>| preview(&w, engine).locked_by(1, vec![lock.clone()]);
    // As Firefox opens it: for itself alone. Chromium lets others read.
    for share in [0, 1] {
        let mut options = std::fs::OpenOptions::new();
        let browser = options.read(true).write(true).share_mode(share).open(&lock);
        let report = engine.run(&told(&engine), &mut yes).expect("batch runs");
        assert!(report.done.is_empty(), "{report:?}");
        assert!(report.left.iter().all(|l| l.1 == Left::InUse), "{report:?}");
        drop(browser.unwrap());
        assert_eq!(files(&w), before);
    }
    let started = lock.clone();
    let starts = move |count| {
        let e = std::fs::File::open(&started).expect_err("the browser started");
        assert_eq!(e.raw_os_error(), Some(32), "{count} moved: {e}");
    };
    let preview = told(&engine);
    let report = while_moving(starts.clone(), || engine.run(&preview, &mut yes));
    let batch = report.expect("batch runs");
    assert_eq!(batch.done.len(), 3, "{batch:?}");
    let batch = batch.batch.expect("a batch");

    let browser = std::fs::File::open(&lock).unwrap();
    match engine.undo_change(batch, 1, UndoOptions { force: true }) {
        Err(UndoError::System(e)) => assert_eq!(e.kind, ErrorKind::InUse),
        r => panic!("{r:?}"),
    }
    assert!(files(&w).is_empty());
    drop(browser);
    let undo = while_moving(starts, || engine.undo_batch(batch, UndoOptions::default()));
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(files(&w), before);
    std::fs::File::open(&lock).expect("nobody keeps it any more");
}

/// A set cut in two, and a program has a file open that never went: nothing is put beside it.
#[test]
fn a_file_at_its_place_is_opened_before_the_others_come_back() {
    let w = world();
    let before = files(&w);
    let mut engine = open(&w);
    let told = preview(&w, &engine);
    let cut = |count| assert!(count < 1, "cut");
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        while_moving(cut, || engine.run(&told, &mut yes))
    }));
    MOVED.set(None);
    assert!(died.is_err());
    drop(engine);
    assert!(held(&w, 1).exists() && place(&w, DB[2]).exists());
    let mut options = std::fs::OpenOptions::new();
    let other = options.read(true).share_mode(7).open(place(&w, DB[2]));
    let (engine, recovery) = Engine::open(w.system(), w.config()).expect("opens");
    assert!(!place(&w, DB[0]).exists(), "put beside an open file");
    assert_eq!(recovery.halves.len(), 1);
    assert!(recovery.halves[0].waiting);
    drop((engine, other));
    let (_, recovery) = Engine::open(w.system(), w.config()).expect("opens");
    assert!(recovery.halves.is_empty(), "{recovery:?}");
    assert_eq!(files(&w), before);
}

/// Its program made a new database meanwhile: the old one is taken out into a folder of its own, whole, and
/// never into one with something in it.
#[test]
fn a_set_is_taken_out_beside_a_new_one() {
    let w = world();
    let mut engine = open(&w);
    run(&w, &mut engine);
    std::fs::write(place(&w, DB[0]), "new").unwrap();
    let refused = engine.take_out(1, 1, &folder(&w));
    assert!(
        matches!(refused, Err(UndoError::InTheWay(_))),
        "{refused:?}"
    );
    let out = w.work().join("out");
    let copies = engine.take_out(1, 1, &out).expect("taken out");
    for (copy, name) in copies.iter().zip(DB) {
        assert_eq!(copy, &out.join(name));
        let text = std::fs::read(copy).unwrap();
        assert_eq!(text, format!("SQLite format 3\0 {name}").as_bytes());
    }
    assert_eq!(copies.len(), 3);
    assert_eq!(std::fs::read(place(&w, DB[0])).unwrap(), b"new");
    assert!((1..=3).all(|n| !held(&w, n).exists()));
}

/// What is in a folder: a link is shown and not entered, a folder that isn't there has nothing.
#[test]
fn entries_dont_follow_links() {
    let w = world();
    let sub = folder(&w).join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("x"), "x").unwrap();
    super::junction(&folder(&w).join("link"), &sub);
    let sys = Win32System::new();
    let list = |dir: PathBuf, below| {
        let mut all: Vec<(PathBuf, bool)> = take_set::entries(&sys, &dir, below)
            .unwrap()
            .into_iter()
            .map(|e| (e.path.strip_prefix(&dir).unwrap().to_owned(), e.folder))
            .collect();
        all.sort();
        all
    };
    let all = list(folder(&w), true);
    assert_eq!(all.len(), 6, "{all:?}");
    assert!(all.contains(&("link".into(), false)));
    assert!(all.contains(&("sub".into(), true)));
    assert!(all.contains(&(r"sub\x".into(), false)));
    assert_eq!(list(folder(&w), false).len(), 5);
    assert!(list(w.work().join("nothing"), true).is_empty());
    assert!(take_set::entries(&sys, &folder(&w).join("link"), true).is_err());
}
