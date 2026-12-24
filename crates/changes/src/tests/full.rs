//! A full drive: the journal can't grow, and what is held is what would make room.

use std::fs;

use super::*;
use crate::engine::CHUNK;
use crate::fake::Op;
use crate::journal::room;
use crate::{EngineError, Left, Outcome, RegValue, UndoError, UndoOptions};

/// The drive with this much room for the engine's files, until the test ends.
struct Drive;

impl Drive {
    fn left(bytes: u64) -> Drive {
        room::set(Some(bytes));
        Drive
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        room::set(None);
    }
}

fn file(n: usize) -> PathBuf {
    p(&format!(r"D:\Junk\{n}.tmp"))
}

fn cleaning(env: &Env, n: usize) -> Vec<Change> {
    env.fake.put_dir(&p(r"D:\Junk"));
    let clean = |n| {
        env.fake.put_file(&file(n), 5);
        Change::Clean {
            path: file(n),
            root: p(r"D:\Junk"),
        }
    };
    (1..=n).map(clean).collect()
}

fn no_spare(env: &Env) {
    fs::remove_file(env.dir().join("journal.spare")).expect("there was spare room");
}

fn size(env: &Env) -> u64 {
    fs::metadata(env.dir().join(crate::journal::FILE))
        .expect("journal")
        .len()
}

/// Whatever the drive's state, what is held can be put back or deleted for good, after a crash too, and
/// again and again.
#[test]
fn on_a_full_drive_what_is_held_can_be_put_back_or_deleted() {
    for back in [true, false] {
        for crash in [true, false] {
            let env = Env::new();
            let changes = cleaning(&env, 3);
            let mut engine = env.open();
            let preview = engine.preview("Test", changes);
            let _full = if crash {
                env.fake.before_op(Op::Move, 2, |_| panic!("crash"));
                run_crashing(engine, &preview);
                Drive::left(7)
            } else {
                engine.run(&preview, &mut yes).expect("batch runs");
                drop(engine);
                Drive::left(0)
            };
            let (mut engine, recovery) = env.reopen();
            assert_eq!(recovery.found.len(), if crash { 3 } else { 0 });
            let held = if crash { 2 } else { 3 };
            if back {
                for seq in 1..=held {
                    engine
                        .undo_change(1, seq, UndoOptions::default())
                        .expect("undone");
                }
                assert!((1..=3).all(|n| exists(&env, &file(n))));
            } else {
                let freed = engine.purge_batch(1).expect("deleted");
                assert_eq!(freed.purged.len(), held as usize, "{freed:?}");
            }
            assert_eq!(engine.held_files(), 0);
            drop(engine);
            let (_, recovery) = env.reopen();
            assert!(recovery.found.is_empty(), "{recovery:?}");
        }
    }
}

/// With no spare room either, nothing is done that couldn't be written down, the journal is as it was,
/// and the engine goes on as soon as there is room.
#[test]
fn without_any_room_nothing_is_begun_and_nothing_is_lost() {
    let env = Env::new();
    let changes = cleaning(&env, 2);
    let mut engine = env.open();
    run(&mut engine, changes);
    no_spare(&env);
    let before = size(&env);
    let full = Drive::left(20);
    let undo = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(undo, Err(UndoError::Journal(_))), "{undo:?}");
    let freed = engine.purge_batch(1);
    assert!(matches!(freed, Err(EngineError::Full)), "{freed:?}");
    assert_eq!(size(&env), before);
    assert!(!exists(&env, &file(1)));
    drop(full);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert!(exists(&env, &file(1)) && exists(&env, &file(2)));
}

/// A clean doesn't use the room that its own undo may need.
#[test]
fn a_clean_on_a_full_drive_begins_nothing() {
    let env = Env::new();
    let changes = cleaning(&env, 2);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let full = Drive::left(20);
    let report = engine.run(&preview, &mut yes);
    assert!(matches!(report, Err(EngineError::Full)), "{report:?}");
    assert!(env.dir().join("journal.spare").exists());
    assert!(!engine.holding_dir().join("b1").exists());
    assert!(exists(&env, &file(1)) && exists(&env, &file(2)));
    drop(full);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!((report.batch, report.done), (Some(1), vec![1, 2]));
}

/// It gets full as a clean runs: what was moved is written down, the batch ends there, says why and can be
/// undone.
#[test]
fn a_drive_that_gets_full_ends_the_clean_between_two_chunks() {
    let env = Env::new();
    let changes = cleaning(&env, 2 * CHUNK);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    env.fake
        .before_op(Op::Move, CHUNK - 1, |_| room::set(Some(0)));
    let _full = Drive;
    let report = engine.run(&preview, &mut yes).expect("a report");
    assert_eq!(report.done.len(), CHUNK);
    let Outcome::Halted { at, error } = &report.outcome else {
        panic!("{:?}", report.outcome);
    };
    assert_eq!(*at as usize, CHUNK + 1);
    assert!(error.contains("the drive is full"), "{error}");
    assert!((CHUNK + 1..=2 * CHUNK).all(|n| exists(&env, &file(n))));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert!((1..=CHUNK).all(|n| exists(&env, &file(n))));
}

/// What a cut write left is saved before it is taken off: with no room for it each start says so, and
/// leaves no half saved file behind.
#[test]
fn a_start_on_a_full_drive_leaves_no_half_saved_files() {
    let env = Env::new();
    let changes = cleaning(&env, 1);
    let mut engine = env.open();
    run(&mut engine, changes);
    drop(engine);
    let journal = env.dir().join(crate::journal::FILE);
    let mut bytes = fs::read(&journal).expect("journal");
    bytes.extend([b'x'; 500]);
    fs::write(&journal, bytes).expect("a cut write");
    let saved = || {
        let entries = fs::read_dir(env.dir()).expect("folder");
        let names = entries.map(|e| e.expect("entry").file_name());
        names
            .filter(|n| n.to_string_lossy().starts_with("journal.cut-"))
            .count()
    };
    let spare = fs::read(env.dir().join("journal.spare")).expect("spare room");
    no_spare(&env);
    let full = Drive::left(100);
    for _ in 0..2 {
        let opened = Engine::open(env.fake.clone(), env.config()).map(|_| ());
        assert!(matches!(opened, Err(EngineError::Full)), "{opened:?}");
        assert_eq!(saved(), 0);
        room::set(Some(100));
    }
    fs::write(env.dir().join("journal.spare"), spare).expect("spare room");
    let (mut engine, _) = env.reopen();
    assert_eq!(saved(), 1);
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undone");
    drop(full);
}

/// A key whose copy doesn't fit stays, and no half written copy keeps its batch's folder for ever.
#[test]
fn a_key_whose_copy_doesnt_fit_leaves_nothing_behind() {
    let env = Env::new();
    let key = hkcu(r"Software\Large");
    let large = RegValue::sz(&"x".repeat(200_000));
    env.fake.put_value(&key, "large", large);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    let _full = Drive::left(50_000);
    let report = engine.run(&preview, &mut yes).expect("a report");
    assert!(report.done.is_empty(), "{report:?}");
    assert!(report.left.is_empty() || report.left[0].1 != Left::Gone);
    assert!(env.fake.key_exists(&key));
    let folder = engine.holding_dir().join("b1");
    assert_eq!(fs::read_dir(folder).map_or(0, Iterator::count), 0);
}

/// The same when the only change was made in part: "changes nothing" would be untrue.
#[test]
fn a_half_removed_key_that_couldnt_be_written_down_is_said() {
    let env = Env::new();
    let key = hkcu(r"Software\Half");
    for sub in ["A", "B"] {
        env.fake.put_value(&key.child(sub), "v", RegValue::dword(1));
    }
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    let spare = env.dir().join("journal.spare");
    env.fake.before_op(Op::DeleteKey, 0, move |_| {
        fs::remove_file(&spare).expect("there was spare room");
        room::set(Some(0));
    });
    env.fake.fail_key_delete_partway();
    let _full = Drive;
    let result = engine.run(&preview, &mut yes);
    let Err(e @ EngineError::NotWritten { .. }) = result else {
        panic!("{result:?}");
    };
    let said = e.to_string();
    assert!(said.starts_with("1 change was begun or made"), "{said}");
    let EngineError::NotWritten { report, full: true } = e else {
        panic!("{said}");
    };
    assert_eq!((report.done.len(), report.partial), (0, Some(1)));
}

/// The journal can't be written any more as the second 256 are about to begin: the error still says what
/// the first were.
#[test]
fn a_journal_that_fails_between_two_chunks_doesnt_lose_the_report() {
    let env = Env::new();
    let changes = cleaning(&env, CHUNK + 1);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    // The first chunk's outcomes are written, the second one's intents aren't.
    env.fake
        .before_op(Op::Move, CHUNK - 1, |_| room::fail_after(1));
    let result = engine.run(&preview, &mut yes);
    let Err(EngineError::NotWritten {
        report,
        full: false,
    }) = result
    else {
        panic!("{result:?}");
    };
    assert_eq!(report.done.len(), CHUNK);
    assert!(exists(&env, &file(CHUNK + 1)));
    drop(engine);
    let (mut engine, recovery) = env.reopen();
    assert_eq!((recovery.found, recovery.interrupted), (vec![], vec![1]));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(undo.undone.len(), CHUNK);
}

/// The room goes while changes are made, the spare room too: what was made can't be written down as made.
/// The error says so, with the report, and the next start finds it all.
#[test]
fn what_was_made_and_couldnt_be_written_down_is_said() {
    let env = Env::new();
    let changes = cleaning(&env, 3);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let spare = env.dir().join("journal.spare");
    env.fake.before_op(Op::Move, 2, move |_| {
        fs::remove_file(&spare).expect("there was spare room");
        room::set(Some(0));
    });
    let full = Drive;
    let result = engine.run(&preview, &mut yes);
    let Err(e @ EngineError::NotWritten { .. }) = result else {
        panic!("{result:?}");
    };
    let said = e.to_string();
    assert!(said.starts_with("3 changes were made"), "{said}");
    assert!(said.contains("can be put back"), "{said}");
    let EngineError::NotWritten { report, full: true } = e else {
        panic!("{said}");
    };
    assert_eq!(report.done, vec![1, 2, 3]);
    assert_eq!(report.batch, Some(1));
    assert!((1..=3).all(|n| !exists(&env, &file(n))));
    // Nothing more until it is opened again, which needs some room.
    let more = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(more, Err(UndoError::Pending)), "{more:?}");
    drop(engine);
    drop(full);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found.len(), 3);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert!((1..=3).all(|n| exists(&env, &file(n))));
}

/// A deletion for good ends with a rewrite of the journal. One that doesn't fit leaves the old journal as it
/// is, whole and in use: the engine goes on, and the report says that the old data is still told.
#[test]
fn a_rewrite_that_doesnt_fit_stops_nothing() {
    let env = Env::new();
    let k = hkcu(r"Software\Large");
    let large = RegValue::sz(&"x".repeat(30_000));
    env.fake.put_value(&k, "small", RegValue::dword(1));
    env.fake.put_value(&k, "large", large.clone());
    let mut engine = env.open();
    let delete = |name: &str| Change::DeleteValue {
        key: k.clone(),
        name: name.to_owned(),
    };
    run(&mut engine, vec![delete("small")]);
    run(&mut engine, vec![delete("large")]);
    let full = Drive::left(0);
    let freed = engine.purge_batch(1).expect("deleted");
    assert_eq!(freed.purged, vec![(1, 1)]);
    assert!(freed.still_told);
    // The other batch's old data has to stay, and is too much for what is left.
    assert!(matches!(engine.compact(), Err(EngineError::Full)));
    let undo = engine.undo_batch(2, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(env.fake.value(&k, "large"), Some(large));
    // As soon as there is room, the rewrite is made.
    drop(full);
    assert!(engine.compact().expect("rewritten") > 0);
    drop(engine);
    let (_, recovery) = env.reopen();
    assert!(recovery.found.is_empty(), "{recovery:?}");
}

/// The room goes in the middle of a deletion for good: the error names what is gone, and the rest is held.
#[test]
fn a_deletion_that_runs_out_of_room_says_what_is_gone() {
    let env = Env::new();
    let changes = cleaning(&env, 2 * CHUNK);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    engine.run(&preview, &mut yes).expect("batch runs");
    no_spare(&env);
    env.fake
        .before_op(Op::DeleteTree, 0, |_| room::set(Some(0)));
    let full = Drive;
    let result = engine.purge_batch(1);
    let Err(e @ EngineError::NotAllDeleted { .. }) = result else {
        panic!("{result:?}");
    };
    let said = e.to_string();
    assert!(
        said.starts_with(&format!("{CHUNK} items were deleted for good")),
        "{said}"
    );
    let EngineError::NotAllDeleted { report, full: true } = e else {
        panic!("{said}");
    };
    assert_eq!(report.purged.len(), CHUNK);
    let held = |n: &usize| exists(&env, &engine.holding_dir().join("b1").join(n.to_string()));
    assert_eq!((1..=2 * CHUNK).filter(held).count(), CHUNK);
    drop(engine);
    drop(full);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found.len(), CHUNK);
    let rest = engine.purge_batch(1).expect("deleted");
    assert_eq!(rest.purged.len(), CHUNK);
}

fn spare(env: &Env) -> u64 {
    fs::metadata(env.dir().join("journal.spare")).map_or(0, |m| m.len())
}

/// Thousands of files come back on a drive that has no byte left, or go for good, one start after the other.
#[test]
fn thousands_come_back_on_a_full_drive() {
    const MANY: usize = 12_000;
    let env = Env::new();
    let changes = cleaning(&env, MANY);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done.len(), MANY);
    let _full = Drive::left(0);
    // One by one takes the most lines at a time.
    for seq in 1..=30 {
        engine
            .undo_change(1, seq, UndoOptions::default())
            .expect("undone");
    }
    drop(engine);
    let (mut engine, recovery) = env.reopen();
    assert!(recovery.found.is_empty(), "{recovery:?}");
    // A crash in the middle, then the rest.
    env.fake.before_op(Op::Move, 4_000, |_| panic!("crash"));
    let undo = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        engine.undo_batch(1, UndoOptions::default())
    }));
    assert!(undo.is_err());
    drop(engine);
    let (mut engine, _) = env.reopen();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed.first());
    assert!((1..=MANY).all(|n| exists(&env, &file(n))));
    drop(engine);
    env.reopen();
}

/// The spare room is as large as what is left to undo needs, at every start and after every batch, however
/// little a crash or a full drive left of it.
#[test]
fn the_spare_room_is_filled_up_again() {
    let env = Env::new();
    let changes = cleaning(&env, 3_000);
    let mut engine = env.open();
    let empty = spare(&env);
    run(&mut engine, changes);
    let whole = spare(&env);
    assert_eq!(whole - empty, 3_000 * 256);
    drop(engine);
    let path = env.dir().join("journal.spare");
    for left in [0, whole / 2] {
        let f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.set_len(left).unwrap();
        drop(f);
        env.reopen();
        assert_eq!(spare(&env), whole, "{left} left");
    }
    // Used on a full drive, and there again once there is room.
    let (mut engine, _) = env.reopen();
    let full = Drive::left(0);
    let undone = |engine: &mut Engine<FakeSystem>, seqs: std::ops::RangeInclusive<u32>| {
        for seq in seqs {
            engine
                .undo_change(1, seq, UndoOptions::default())
                .expect("undone");
        }
    };
    undone(&mut engine, 1..=50);
    assert!(spare(&env) < whole);
    drop(full);
    undone(&mut engine, 51..=100);
    assert_eq!(spare(&env), empty + 2_900 * 256);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed.first());
    assert_eq!(spare(&env), empty);
}

/// A clean whose undo the spare room couldn't carry isn't begun.
#[test]
fn a_clean_that_couldnt_be_undone_on_a_full_drive_isnt_begun() {
    let env = Env::new();
    let changes = cleaning(&env, 3_000);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let before = (size(&env), spare(&env));
    let full = Drive::left(3_000 * 256 - 1);
    let report = engine.run(&preview, &mut yes);
    assert!(matches!(report, Err(EngineError::Full)), "{report:?}");
    assert_eq!((size(&env), spare(&env)), before);
    assert!(!engine.holding_dir().join("b1").exists());
    assert!((1..=3_000).all(|n| exists(&env, &file(n))));
    drop(full);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done.len(), 3_000);
}
