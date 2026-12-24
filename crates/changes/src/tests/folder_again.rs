//! An emptied folder that is there again at the undo: its program made it anew, as a cache's folder is at
//! each start. The files that went still come back, into the new one.

use super::*;
use crate::fake::Op;
use crate::journal::Found;
use crate::{HOLDING, RegValue, Status, UndoError, UndoOptions};

const PLAIN: UndoOptions = UndoOptions { force: false };
const CACHE: &str = r"D:\App\Cache";
const DEEP: &str = r"D:\App\Cache\deep";
/// The changes' numbers: the files, then their folders, the deepest first.
const FILES: [(u32, &str, u64); 2] = [
    (1, r"D:\App\Cache\1.tmp", 5),
    (2, r"D:\App\Cache\deep\2.tmp", 6),
];
const DEEP_GOES: u32 = 3;
const CACHE_GOES: u32 = 4;

fn put(env: &Env) {
    env.fake.put_dir(&p(r"D:\App"));
    env.fake.put_dir(&p(CACHE));
    env.fake.put_dir(&p(DEEP));
    for (_, file, size) in FILES {
        env.fake.put_file(&p(file), size);
    }
}

fn changes() -> Vec<Change> {
    let root = p(CACHE);
    let files = FILES.map(|(_, file, _)| Change::Clean {
        path: p(file),
        root: root.clone(),
    });
    let folders = [DEEP, CACHE].map(|folder| Change::RemoveEmptyFolder {
        path: p(folder),
        root: Some(root.clone()),
    });
    files.into_iter().chain(folders).collect()
}

/// Both files and both folders are cleaned.
fn cleaned(env: &Env) -> Engine<FakeSystem> {
    put(env);
    let mut engine = env.open();
    let report = run(&mut engine, changes());
    assert_eq!(report.done, [1, 2, DEEP_GOES, CACHE_GOES]);
    assert!(!exists(env, &p(CACHE)));
    engine
}

fn size(env: &Env, path: &str) -> Option<u64> {
    env.fake.file(&p(path)).map(|f| f.size)
}

fn held(env: &Env, batch: u64, seq: u32) -> PathBuf {
    env.dir()
        .join(HOLDING)
        .join(format!("b{batch}"))
        .join(seq.to_string())
}

fn status(engine: &Engine<FakeSystem>, seq: u32) -> Status {
    engine.batch(1).expect("batch").steps[&seq].status.clone()
}

/// Nothing is held and nothing waits: the journal can drop the clean.
fn nothing_is_left(env: &Env, engine: &mut Engine<FakeSystem>, batch: u64) {
    assert_eq!(engine.held_files(), 0);
    for seq in 1..=CACHE_GOES {
        assert!(!exists(env, &held(env, batch, seq)), "{seq}");
    }
    engine.compact().expect("compacts");
    // Of the newest only its number stays.
    assert!(engine.batch(batch).expect("batch").steps.is_empty());
}

/// Whichever of the folders are there again. The new one stays as its program made it, with its own
/// rights, and with what is in it.
#[test]
fn files_come_back_into_a_folder_that_was_made_again() {
    const THEIRS: &str = "O:BAD:(A;;FA;;;WD)";
    for again in [&[CACHE][..], &[CACHE, DEEP]] {
        let env = Env::new();
        let mut engine = cleaned(&env);
        for folder in again {
            env.fake.put_dir(&p(folder));
            env.fake.set_security(&p(folder), THEIRS);
        }
        let new = r"D:\App\Cache\new.tmp";
        env.fake.put_file(&p(new), 9);
        let undo = engine.undo_batch(1, PLAIN);
        assert_eq!(undo.failed, [], "{again:?}");
        assert_eq!(undo.undone.len(), 4, "{again:?}");
        for (_, file, was) in FILES {
            assert_eq!(size(&env, file), Some(was), "{file}, {again:?}");
        }
        assert_eq!(size(&env, new), Some(9));
        for folder in again {
            let path = p(folder);
            let id = env.fake.file_id(&path).expect("reads").expect("there");
            let rights = env.fake.file_security(&path, id).expect("reads");
            assert_eq!(rights, THEIRS, "{folder}");
        }
        nothing_is_left(&env, &mut engine, 1);
    }
}

/// A file with an old one's name in the new folder stays, and only the old one is refused, as its place is
/// taken: no later clean has it. It comes back once the new one is gone.
#[test]
fn a_new_file_with_the_same_name_keeps_only_that_one_away() {
    let env = Env::new();
    let mut engine = cleaned(&env);
    env.fake.put_dir(&p(CACHE));
    env.fake.put_file(&p(FILES[0].1), 9);
    let undo = engine.undo_batch(1, PLAIN);
    assert!(
        matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "{undo:?}"
    );
    assert_eq!(undo.undone.len(), 3);
    assert_eq!(size(&env, FILES[0].1), Some(9));
    assert_eq!(size(&env, FILES[1].1), Some(6));
    assert_eq!(status(&engine, 1), Status::Done);
    assert!(env.fake.take_away(&p(FILES[0].1)));
    let undo = engine.undo_batch(1, PLAIN);
    assert_eq!(undo.undone, [(1, 1)], "{undo:?}");
    assert_eq!(size(&env, FILES[0].1), Some(5));
    nothing_is_left(&env, &mut engine, 1);
}

/// What only looks like the folder isn't it: a link leads somewhere else, a file is none, and what is kept
/// in the cloud isn't looked into.
#[test]
fn only_a_plain_folder_counts_as_the_old_one() {
    for what in ["link", "file", "cloud"] {
        let env = Env::new();
        let mut engine = cleaned(&env);
        env.fake.put_dir(&p(r"D:\Other"));
        match what {
            "link" => assert!(env.fake.junction(&p(CACHE), &p(r"D:\Other"))),
            "file" => env.fake.put_file(&p(CACHE), 9),
            _ => {
                env.fake.put_dir(&p(CACHE));
                env.fake.keep_in_cloud(&p(CACHE));
            }
        }
        let before = env.fake.snapshot();
        let undo = engine.undo_batch(1, PLAIN);
        assert_eq!(undo.undone, [], "{what}");
        let of_cache = undo.failed.iter().find(|f| f.1 == CACHE_GOES);
        let why = &of_cache.expect("told").2;
        match what {
            "link" => assert!(matches!(why, UndoError::Refused(_)), "{why:?}"),
            _ => assert!(matches!(why, UndoError::Drifted(_)), "{what}: {why:?}"),
        }
        assert_eq!(env.fake.snapshot(), before, "{what}");
        assert_eq!(status(&engine, CACHE_GOES), Status::Done, "{what}");
        for seq in 1..=CACHE_GOES {
            assert!(exists(&env, &held(&env, 1, seq)), "{what}: {seq}");
        }
    }
}

/// Something was put in the held folder by a program that still had it open: it stays held, with that, for a
/// person to look at. The files don't wait for it, as another folder is at its place.
#[test]
fn a_held_folder_with_something_in_it_stays_held() {
    for late in [false, true] {
        let env = Env::new();
        let mut engine = cleaned(&env);
        env.fake.put_dir(&p(CACHE));
        let theirs = held(&env, 1, CACHE_GOES).join("new.tmp");
        let file = theirs.clone();
        match late {
            false => env.fake.put_file(&file, 1),
            true => env
                .fake
                .before_op(Op::DeleteFolder, 0, move |f| f.put_file(&file, 1)),
        }
        let undo = engine.undo_batch(1, PLAIN);
        assert!(
            matches!(undo.failed[..], [(1, CACHE_GOES, UndoError::Drifted(_))]),
            "{late}: {undo:?}"
        );
        for (_, file, was) in FILES {
            assert_eq!(size(&env, file), Some(was), "{late}: {file}");
        }
        assert!(exists(&env, &theirs), "{late}");
        assert_eq!(status(&engine, CACHE_GOES), Status::Done, "{late}");
        // Another start sees it the same way.
        drop(engine);
        let mut engine = env.open();
        let undo = engine.undo_batch(1, PLAIN);
        let refused = undo.failed.iter().filter(|f| f.1 == CACHE_GOES).count();
        assert_eq!(refused, 1, "{late}: {undo:?}");
        assert!(exists(&env, &theirs), "{late}");
    }
}

/// The program makes the folder right as it is moved back, or takes it away again after it was looked at.
#[test]
fn a_folder_made_as_the_old_one_goes_back_is_enough() {
    let env = Env::new();
    let mut engine = cleaned(&env);
    env.fake.before_op(Op::Move, 0, |f| f.put_dir(&p(CACHE)));
    let undo = engine.undo_batch(1, PLAIN);
    assert_eq!(undo.failed, []);
    for (_, file, was) in FILES {
        assert_eq!(size(&env, file), Some(was), "{file}");
    }
    nothing_is_left(&env, &mut engine, 1);

    let env = Env::new();
    let mut engine = cleaned(&env);
    // The inner one: Windows makes the folders above a file that goes back, the fake system doesn't.
    for folder in [CACHE, DEEP] {
        env.fake.put_dir(&p(folder));
    }
    env.fake
        .before_op(Op::DeleteFolder, 1, |f| assert!(f.take_away(&p(DEEP))));
    let undo = engine.undo_batch(1, PLAIN);
    assert_eq!(undo.failed, []);
    for (_, file, was) in FILES {
        assert_eq!(size(&env, file), Some(was), "{file}");
    }
    nothing_is_left(&env, &mut engine, 1);
}

/// The PC stops in the undo, before or after the held folder went: the next start says which, and the next
/// undo brings the rest.
#[test]
fn an_undo_cut_at_a_folder_goes_on_at_the_next_start() {
    for gone in [false, true] {
        let env = Env::new();
        let mut engine = cleaned(&env);
        env.fake.put_dir(&p(CACHE));
        match gone {
            false => env.fake.before_op(Op::DeleteFolder, 0, |_| panic!("cut")),
            true => env.fake.after_op(Op::DeleteFolder, 0, |_| panic!("cut")),
        }
        let undo = catch_unwind(AssertUnwindSafe(|| engine.undo_batch(1, PLAIN)));
        assert!(undo.is_err());
        drop(engine);
        let (mut engine, recovery) = env.reopen();
        let found = match gone {
            true => Found::Undone,
            false => Found::NotUndone,
        };
        assert_eq!(recovery.found, [(1, CACHE_GOES, found)]);
        let undo = engine.undo_batch(1, PLAIN);
        assert!(
            undo.failed
                .iter()
                .all(|f| gone && f.1 == CACHE_GOES && f.2 == UndoError::AlreadyUndone),
            "{undo:?}"
        );
        for (_, file, was) in FILES {
            assert_eq!(size(&env, file), Some(was), "{gone}: {file}");
        }
        nothing_is_left(&env, &mut engine, 1);
    }
}

/// The clean was cut right after its folder went, and the program made it anew before Mister Cleaner started
/// again: that start writes down that the folder went, and the files still come back.
#[test]
fn a_folder_of_a_cut_clean_is_in_nobodys_way() {
    let env = Env::new();
    put(&env);
    let engine = env.open();
    let preview = engine.preview("Test", changes());
    let last = held(&env, 1, CACHE_GOES);
    // The files and the folders are moved by the same kind of call.
    env.fake.after_op(Op::Move, 3, move |f| {
        assert!(f.path_info(&last).expect("reads").is_some());
        panic!("cut");
    });
    run_crashing(engine, &preview);
    env.fake.put_dir(&p(CACHE));
    let (mut engine, _) = env.reopen();
    let undo = engine.undo_batch(1, PLAIN);
    assert_eq!(undo.failed, []);
    for (_, file, was) in FILES {
        assert_eq!(size(&env, file), Some(was), "{file}");
    }
    nothing_is_left(&env, &mut engine, 1);
}

/// Cleaned twice, with its folder: the first clean's files wait for the second only where both took the same
/// one. Undone together, the newest is back and the older one is refused as its place is taken.
#[test]
fn a_later_clean_is_in_the_way_only_of_the_same_file() {
    for together in [false, true] {
        let env = Env::new();
        let mut engine = cleaned(&env);
        env.fake.put_dir(&p(CACHE));
        env.fake.put_file(&p(FILES[0].1), 50);
        let root = p(CACHE);
        let again = vec![
            Change::Clean {
                path: p(FILES[0].1),
                root: root.clone(),
            },
            Change::RemoveEmptyFolder {
                path: root.clone(),
                root: Some(root),
            },
        ];
        assert_eq!(run(&mut engine, again).done, [1, 2]);
        env.fake.put_dir(&p(CACHE));
        if together {
            assert_eq!(engine.undo_batch(2, PLAIN).failed, []);
            assert_eq!(size(&env, FILES[0].1), Some(50));
        }
        let undo = engine.undo_batch(1, PLAIN);
        match (&undo.failed[..], together) {
            ([(1, 1, UndoError::Conflict { batch: 2, seq: 1 })], false)
            | ([(1, 1, UndoError::Drifted(_))], true) => {}
            _ => panic!("{together}: {undo:?}"),
        }
        assert_eq!(size(&env, FILES[1].1), Some(6), "{together}");
    }
}

/// A key above another that stays in the way, for comparison: the rule is of folders alone.
#[test]
fn a_key_made_again_is_still_asked_about() {
    let env = Env::new();
    let key = hkcu(r"Software\Again");
    env.fake.put_value(&key, "v", RegValue::dword(1));
    let mut engine = env.open();
    run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    env.fake.put_value(&key, "v", RegValue::dword(2));
    let undo = engine.undo_batch(1, PLAIN);
    assert!(
        matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "{undo:?}"
    );
    assert_eq!(env.fake.value(&key, "v"), Some(RegValue::dword(2)));
}

/// A deletion for good left the held folder, as a program had put something in it: the journal can't say how
/// it stands. Once that is gone and its program has made the folder anew, the undo is done with it.
#[test]
fn a_folder_the_deletion_left_is_settled_by_the_undo() {
    let env = Env::new();
    let mut engine = cleaned(&env);
    let theirs = held(&env, 1, CACHE_GOES).join("new.tmp");
    env.fake.put_file(&theirs, 1);
    engine.purge_batch(1).expect("deletes");
    let unknown = status(&engine, CACHE_GOES);
    assert!(matches!(unknown, Status::Unknown(_)), "{unknown:?}");
    assert!(env.fake.take_away(&theirs));
    env.fake.put_dir(&p(CACHE));
    assert_eq!(engine.undo_change(1, CACHE_GOES, PLAIN), Ok(()));
    assert!(exists(&env, &p(CACHE)));
    nothing_is_left(&env, &mut engine, 1);
}
