//! What another program writes while a batch or its undo is under way: up to 256 changes are checked
//! together and made one after another, so each place is looked at again right before it is written.

use super::*;
use crate::fake::Op;
use crate::system::ErrorKind;
use crate::{BatchKind, HOLDING, Left, RegValue, StartType, Status, UndoError, UndoOptions};
use std::time::{Duration, SystemTime};

fn place(n: u32) -> RegKey {
    hkcu(&format!(r"Software\Again{n}"))
}

fn delete(n: u32) -> Change {
    Change::DeleteValue {
        key: place(n),
        name: "v".to_owned(),
    }
}

fn set(n: u32) -> Change {
    Change::SetValue {
        key: place(n),
        name: "v".to_owned(),
        value: RegValue::dword(50),
    }
}

fn log() -> PathBuf {
    p(r"D:\Logs\a.log")
}

fn empty() -> Change {
    Change::Truncate {
        path: log(),
        root: None,
    }
}

/// The value `v` of place 1 and of place 2, a service, a task and a log.
fn world() -> Env {
    let env = Env::new();
    for n in 1..=2 {
        env.fake.put_value(&place(n), "v", RegValue::dword(n));
    }
    env.fake.put_service("Again", StartType::Manual);
    env.fake.put_task(r"\Again", true);
    env.fake.put_dir(&p(r"D:\Logs"));
    env.fake.put_file(&log(), 7);
    env
}

const NINE: u32 = 9;

fn nine(f: &FakeSystem) {
    f.put_value(&place(2), "v", RegValue::dword(NINE));
}

#[test]
fn what_is_written_after_the_check_of_its_chunk_isnt_changed() {
    type Scene = fn(&FakeSystem);
    let service = Change::ServiceStart {
        service: "Again".to_owned(),
        start: StartType::Disabled,
    };
    let task = Change::Task {
        task: r"\Again".to_owned(),
        enabled: false,
    };
    let gone: Scene = |f| {
        let mut f = f.clone();
        f.reg_delete_value(&place(2), "v").expect("removed");
    };
    let scenes: [(&str, Change, Scene, Left); 6] = [
        ("a value to delete", delete(2), nine, Left::Changed),
        ("a value to set", set(2), nine, Left::Changed),
        ("a value gone since", delete(2), gone, Left::Gone),
        ("a value to set, gone since", set(2), gone, Left::Changed),
        (
            "a service",
            service,
            |f| f.put_service("Again", StartType::Automatic),
            Left::Changed,
        ),
        (
            "a task, gone and made again switched off",
            task,
            |f| f.put_task(r"\Again", false),
            Left::Changed,
        ),
    ];
    for (what, change, scene, why) in scenes {
        let env = world();
        let mut engine = env.open();
        // Both are checked and their intents written before the first is made.
        let preview = engine.preview("Test", vec![set(1), change]);
        env.fake.before_op(Op::SetValue, 0, scene);
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.done, [1], "{what}");
        assert_eq!(report.left, [(2, why)], "{what}");
        let theirs = |f: &FakeSystem| {
            let value = f.value(&place(2), "v");
            (value, f.service("Again"), f.task(r"\Again"))
        };
        let left = theirs(&env.fake);
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{what}: {:?}", undo.failed);
        assert_eq!(env.fake.value(&place(1), "v"), Some(RegValue::dword(1)));
        assert_eq!(
            theirs(&env.fake),
            left,
            "{what}: theirs, after the undo too"
        );
    }
}

/// The copy is what the undo has: what is written to a log after it was copied is in no copy.
#[test]
fn a_log_written_after_its_copy_isnt_emptied() {
    let env = world();
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![empty()]);
    env.fake.after_op(Op::Copy, 0, |f| f.touch(&log(), 99));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.left, [(1, Left::Changed)]);
    assert_eq!(env.fake.file(&log()).expect("there").size, 99);
    let copy = env.dir().join(HOLDING).join("b1").join("1");
    assert!(!exists(&env, &copy), "its copy is in the way of nothing");
}

/// The first of the undo is written, and by then something new is where the second goes.
#[test]
fn an_undo_writes_over_nothing_that_appeared_since_its_check() {
    for made in [delete(2), set(2)] {
        let env = world();
        let mut engine = env.open();
        assert_eq!(run(&mut engine, vec![made.clone(), delete(1)]).done, [1, 2]);
        env.fake.before_op(Op::SetValue, 0, nine);
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert_eq!(undo.undone, [(1, 2)], "{made:?}");
        assert!(
            matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
            "{made:?}: {:?}",
            undo.failed
        );
        assert_eq!(
            env.fake.value(&place(2), "v"),
            Some(RegValue::dword(NINE)),
            "{made:?}"
        );
        // It stands, also after a start, and only the person's own yes writes over it.
        drop(engine);
        let mut engine = env.open();
        let again = engine.undo_change(1, 1, UndoOptions::default());
        assert!(matches!(again, Err(UndoError::Drifted(_))), "{again:?}");
        engine
            .undo_change(1, 1, UndoOptions { force: true })
            .expect("undone");
        assert_eq!(env.fake.value(&place(2), "v"), Some(RegValue::dword(2)));
    }
}

/// Even between that look and the write: Windows says whether it made the key or found one.
#[test]
fn a_key_made_at_the_last_moment_isnt_written_into() {
    let env = world();
    let mut engine = env.open();
    let key = place(2);
    run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    env.fake.before_op(Op::ImportKey, 0, nine);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(
        matches!(&undo.failed[..], [(1, 1, UndoError::System(e))] if e.kind == ErrorKind::AlreadyExists),
        "{:?}",
        undo.failed
    );
    assert_eq!(env.fake.value(&key, "v"), Some(RegValue::dword(NINE)));
    // Nothing was put back, so the change stands as it was made: asked again, still not over it.
    assert_eq!(
        engine.batch(1).expect("there").steps[&1].status,
        Status::Done
    );
    let again = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(again, Err(UndoError::Drifted(_))), "{again:?}");
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.value(&key, "v"), Some(RegValue::dword(2)));
}

/// Key 2 half removed in batch 1, then value 1 removed in batch 2: undone together, value 1 goes back
/// first, after both were looked at.
fn half_a_key() -> (Env, Engine<FakeSystem>) {
    let env = world();
    for sub in ["A", "B"] {
        env.fake
            .put_value(&place(2).child(sub), "x", RegValue::dword(1));
    }
    let mut engine = env.open();
    env.fake.fail_key_delete_partway();
    run(&mut engine, vec![Change::DeleteKey { key: place(2) }]);
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert_eq!(status, Status::Failed { partial: true });
    assert!(!env.fake.key_exists(&place(2).child("A")));
    assert_eq!(run(&mut engine, vec![delete(1)]).done, [1]);
    (env, engine)
}

/// Its program writes into the half removed key between the undo's look at it and its turn.
#[test]
fn a_half_removed_key_written_into_during_the_undo_is_asked_about() {
    let (env, mut engine) = half_a_key();
    env.fake.before_op(Op::SetValue, 0, nine);
    let undo = engine.undo_since(SystemTime::UNIX_EPOCH, UndoOptions::default());
    assert_eq!(undo.undone, [(2, 1)]);
    assert!(
        matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "{:?}",
        undo.failed
    );
    assert_eq!(env.fake.value(&place(2), "v"), Some(RegValue::dword(NINE)));
    assert_kept_and_whole_with_force(&env, engine);
}

/// Half a key is there: its saved copy outlives a deletion for good, a plain undo asks, and the person's
/// word brings all of it back.
fn assert_kept_and_whole_with_force(env: &Env, engine: Engine<FakeSystem>) {
    drop(engine);
    let mut engine = env.open();
    env.fake.advance(Duration::from_secs(90 * 24 * 3600));
    let purged = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert!(purged.kept.contains(&(1, 1)), "{purged:?}");
    let again = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(again, Err(UndoError::Drifted(_))), "{again:?}");
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.value(&place(2), "v"), Some(RegValue::dword(2)));
    for sub in ["A", "B"] {
        let sub = place(2).child(sub);
        assert_eq!(env.fake.value(&sub, "x"), Some(RegValue::dword(1)));
    }
}

/// Even as it is put back, whatever its program does by then: nothing newer is written over, and what
/// isn't whole after it isn't called undone.
#[test]
fn a_half_removed_key_changed_as_it_is_put_back_isnt_called_undone() {
    type Scene = fn(&FakeSystem);
    let scenes: [(&str, Scene); 4] = [
        ("a value written", nine),
        ("the missing part made", |f| {
            f.put_value(&place(2).child("A"), "x", RegValue::dword(NINE))
        }),
        ("the key gone", |f| f.take_key(&place(2))),
        ("the other part gone", |f| f.take_key(&place(2).child("B"))),
    ];
    for (what, scene) in scenes {
        let (env, mut engine) = half_a_key();
        env.fake.before_op(Op::ImportKey, 0, scene);
        let undo = engine.undo_change(1, 1, UndoOptions::default());
        assert!(undo.is_err(), "{what}");
        let theirs = match what {
            "a value written" => env.fake.value(&place(2), "v"),
            "the missing part made" => env.fake.value(&place(2).child("A"), "x"),
            _ => Some(RegValue::dword(NINE)),
        };
        assert_eq!(theirs, Some(RegValue::dword(NINE)), "{what}");
        assert_kept_and_whole_with_force(&env, engine);
    }
}

/// The removal of a value failed because the value had just gone. What its program makes of it later is
/// its own.
#[test]
fn a_value_made_again_after_a_failure_is_asked_about() {
    let env = world();
    let mut engine = env.open();
    env.fake
        .before_op(Op::DeleteValue, 0, |f| f.take_key(&place(2)));
    let report = run(&mut engine, vec![delete(2)]);
    assert!(report.done.is_empty(), "{report:?}");
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert_eq!(status, Status::Failed { partial: true });
    nine(&env.fake);
    let undo = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(undo, Err(UndoError::Drifted(_))), "{undo:?}");
    assert_eq!(env.fake.value(&place(2), "v"), Some(RegValue::dword(NINE)));
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.value(&place(2), "v"), Some(RegValue::dword(2)));
}

/// The same for a log: emptied, and written again at the last moment.
#[test]
fn a_log_written_at_the_last_moment_isnt_put_back_over() {
    let env = world();
    let mut engine = env.open();
    run(&mut engine, vec![empty()]);
    env.fake
        .before_op(Op::WriteBack, 0, |f| f.touch(&log(), 99));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(
        matches!(&undo.failed[..], [(1, 1, UndoError::System(e))] if e.kind == ErrorKind::Changed),
        "{:?}",
        undo.failed
    );
    assert_eq!(env.fake.file(&log()).expect("there").size, 99);
    let again = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(again, Err(UndoError::Drifted(_))), "{again:?}");
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.file(&log()).expect("there").size, 7);
}

/// A part of it was written before Windows refused the rest: its copy is the only whole one.
#[test]
fn a_log_put_back_in_part_keeps_its_copy() {
    let env = world();
    let mut engine = env.open();
    run(&mut engine, vec![empty()]);
    env.fake.fail_write_back_partway();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!((undo.undone.len(), undo.failed.len()), (0, 1));
    let status = &engine.batch(1).expect("there").steps[&1].status;
    assert!(matches!(status, Status::Unknown(_)), "{status:?}");
    let report = engine.purge_batch(1).expect("freed");
    assert_eq!((report.purged, report.kept), (vec![], vec![(1, 1)]));
    drop(engine);
    let mut engine = env.open();
    assert_eq!(engine.purge_batch(1).expect("freed").kept, [(1, 1)]);
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.file(&log()).expect("there").size, 7);
}

/// A file or folder goes back only where nothing is: the move itself refuses.
#[test]
fn a_file_made_at_the_last_moment_isnt_replaced() {
    for force in [false, true] {
        let env = world();
        let mut engine = env.open();
        run(&mut engine, vec![Change::remove(log())]);
        env.fake.before_op(Op::Move, 0, |f| f.put_file(&log(), 99));
        let undo = engine.undo_batch(1, UndoOptions { force });
        assert!(
            matches!(&undo.failed[..], [(1, 1, UndoError::System(e))] if e.kind == ErrorKind::AlreadyExists),
            "{:?}",
            undo.failed
        );
        assert_eq!(env.fake.file(&log()).expect("there").size, 99);
        assert!(env.fake.take_away(&log()));
        engine
            .undo_change(1, 1, UndoOptions::default())
            .expect("undone once its place is free");
        assert_eq!(env.fake.file(&log()).expect("there").size, 7);
    }
}

/// A key goes from its subkeys up, which takes a moment: each part is looked at again right before it
/// goes. What is newer than the saved copy stays, and only the person can say that it may go.
#[test]
fn what_is_written_into_a_key_as_it_goes_stays() {
    let key = hkcu(r"Software\Going");
    let scene = || {
        let env = Env::new();
        env.fake.put_value(&key, "top", RegValue::dword(1));
        for sub in ["A", "B"] {
            env.fake.put_value(&key.child(sub), "v", RegValue::dword(1));
        }
        env.fake.put_value(&place(1), "v", RegValue::dword(1));
        env
    };
    let both = || vec![Change::DeleteKey { key: key.clone() }, delete(1)];
    // Before anything of it went: it stays whole, and the clean goes on.
    let env = scene();
    let mut engine = env.open();
    let theirs = key.child("B");
    env.fake.before_op(Op::DeleteKey, 0, move |f| {
        f.put_value(&theirs, "v", RegValue::dword(NINE));
    });
    let report = run(&mut engine, both());
    assert_eq!(report.done, vec![2], "{report:?}");
    assert_eq!(report.left.len(), 1, "{report:?}");
    assert!(env.fake.key_exists(&key.child("A")));
    assert_eq!(
        env.fake.value(&key.child("B"), "v"),
        Some(RegValue::dword(NINE))
    );

    // After a part went: in a subkey that is still to go, in the key itself, and a new subkey.
    for (sub, name) in [("A", "v"), ("A", "new"), ("", "top"), ("C", "v")] {
        let env = scene();
        let mut engine = env.open();
        let theirs = match sub {
            "" => key.clone(),
            sub => key.child(sub),
        };
        let at = theirs.clone();
        env.fake.during_key_delete(0, move |f| {
            f.put_value(&at, name, RegValue::dword(NINE));
        });
        let report = run(&mut engine, both());
        assert!(report.done.is_empty(), "{report:?}");
        assert!(matches!(
            report.outcome,
            crate::Outcome::Halted { at: 1, .. }
        ));
        let status = engine.batch(1).expect("batch").steps[&1].status.clone();
        assert!(matches!(status, Status::Unknown(_)), "{status:?}");
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert!(
            matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
            "{undo:?}"
        );
        assert_eq!(env.fake.value(&theirs, name), Some(RegValue::dword(NINE)));
        engine
            .undo_change(1, 1, UndoOptions { force: true })
            .expect("undone");
        assert_eq!(
            env.fake.value(&key.child("B"), "v"),
            Some(RegValue::dword(1))
        );
    }
}

/// A folder that is held, that a program put a file in meanwhile, and that can't go back because the
/// folder above it was replaced: it is held with the program's file, so the journal has to say so.
#[test]
fn a_folder_that_cant_go_back_is_never_dropped_from_the_journal() {
    let env = Env::new();
    let (above, folder) = (p(r"D:\App"), p(r"D:\App\Cache"));
    env.fake.put_dir(&above);
    env.fake.put_dir(&folder);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![Change::remove_empty_folder(folder.clone())]);
    let theirs = folder.join("new.txt");
    let file = theirs.clone();
    env.fake
        .before_op(Op::Move, 0, move |f| f.put_file(&file, 5));
    env.fake.after_op(Op::Move, 0, move |f| {
        assert!(f.take_away(&above));
        f.put_dir(&above);
    });
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert!(!exists(&env, &theirs));
    assert!(
        matches!(report.outcome, crate::Outcome::Halted { at: 1, .. }),
        "{report:?}"
    );
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert_eq!(status, Status::Failed { partial: true });
    assert!(engine.stray_items().is_empty());
    // A refused undo doesn't make it an empty folder that may be deleted for good.
    let denied = SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5);
    env.fake.fail(Op::Move, 0, denied);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.failed.len(), 1, "{undo:?}");
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert!(matches!(status, Status::Unknown(_)), "{status:?}");
    env.fake.advance(Duration::from_secs(90 * 24 * 3600));
    let purged = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!(purged.kept, [(1, 1)], "{purged:?}");
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert!(exists(&env, &theirs));
}

/// A removal that failed in the middle, and its key written into before the undo.
#[test]
fn a_key_half_removed_by_a_failure_and_written_into_since_is_asked_about() {
    let env = Env::new();
    let key = hkcu(r"Software\Half");
    env.fake.put_value(&key, "v", RegValue::dword(1));
    env.fake
        .put_value(&key.child("sub"), "x", RegValue::dword(1));
    let mut engine = env.open();
    env.fake.fail_key_delete_partway();
    run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert_eq!(status, Status::Failed { partial: true });
    env.fake.put_value(&key, "v", RegValue::dword(NINE));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(
        matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "{undo:?}"
    );
    assert_eq!(env.fake.value(&key, "v"), Some(RegValue::dword(NINE)));
}
