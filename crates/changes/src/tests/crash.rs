//! Crashes between a change and its record, a cut journal line, a damaged journal, and undo
//! after a restart from the journal alone.

use std::fs::{self, OpenOptions};
use std::io::Write;

use super::*;
use crate::fake::Op;
use crate::journal::{End, FILE, Found, JournalError};
use crate::{EngineError, Outcome, RegValue, StartType, Status, UndoError, UndoOptions};

fn set(key: &RegKey, n: u32) -> Change {
    Change::SetValue {
        key: key.clone(),
        name: "v".to_owned(),
        value: RegValue::dword(n),
    }
}

#[test]
fn a_crash_after_a_change_before_its_record_is_found_applied() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Crash");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    env.fake.put_service("CrashSvc", StartType::Automatic);
    let before = env.fake.snapshot();
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            set(&k, 1),
            Change::ServiceStart {
                service: "CrashSvc".to_owned(),
                start: StartType::Disabled,
            },
        ],
    );
    // The restore point, then the registry write takes effect and the process dies.
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(1)));

    let (mut engine, recovery) = env.reopen();
    // Both intents were on the disk (one chunk); the replay looks at the system for each.
    assert_eq!(
        recovery.found,
        vec![(1, 1, Found::Applied), (1, 2, Found::NotApplied)]
    );
    assert_eq!(recovery.interrupted, vec![1]);
    let b = engine.batch(1).expect("batch");
    assert_eq!(b.steps[&1].status, Status::Done);
    assert_eq!(b.steps[&2].status, Status::Failed { partial: false });
    assert_eq!(b.end, Some(End::Interrupted));
    assert_eq!(env.fake.service("CrashSvc"), Some(StartType::Automatic));

    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_crash_after_the_intent_before_the_change_is_found_not_applied() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\x.tmp"), 5);
    let before = env.fake.snapshot();
    let engine = env.open();
    let preview = engine.preview("Test", vec![Change::remove(p(r"D:\Junk\x.tmp"))]);
    env.fake.crash_before(Op::Move);
    run_crashing(engine, &preview);
    assert_eq!(env.fake.snapshot(), before);

    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::NotApplied)]);
    assert_eq!(
        engine.batch(1).expect("batch").steps[&1].status,
        Status::Failed { partial: false }
    );
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.undone.is_empty() && undo.failed.is_empty(), "{undo:?}");
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_crash_partway_through_a_key_removal_is_found_partial_and_undone_whole() {
    let env = Env::new();
    let key = hkcu(r"Software\CrashKey");
    env.fake.put_value(&key, "top", RegValue::dword(1));
    env.fake
        .put_value(&key.child("One"), "x", RegValue::sz("one"));
    env.fake
        .put_value(&key.child("Two"), "y", RegValue::sz("two"));
    let before = env.fake.snapshot();
    let engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    env.fake.crash_key_delete_partway();
    run_crashing(engine, &preview);
    assert_ne!(env.fake.snapshot(), before);

    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Partial)]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_crash_during_an_undo_is_settled_both_ways() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\UndoCrash");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    let mut engine = env.open();
    run(&mut engine, vec![set(&k, 1)]);
    run(&mut engine, vec![set(&hklm(r"SOFTWARE\Other"), 1)]);

    // The undo's write takes effect, then the process dies before "undone".
    env.fake.crash_after(0);
    let mut engine = engine;
    let r = catch_unwind(AssertUnwindSafe(|| {
        engine.undo_change(1, 1, UndoOptions::default())
    }));
    assert!(r.is_err());
    drop(engine);
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Undone)]);
    assert_eq!(
        engine.batch(1).expect("batch").steps[&1].status,
        Status::Undone
    );
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(0)));

    // The process dies before the undo's write (removing the value the change created): the
    // change stands, and undo works afterwards.
    env.fake.crash_before(Op::DeleteValue);
    let mut engine = engine;
    let r = catch_unwind(AssertUnwindSafe(|| {
        engine.undo_change(2, 1, UndoOptions::default())
    }));
    assert!(r.is_err());
    drop(engine);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(2, 1, Found::NotUndone)]);
    engine
        .undo_change(2, 1, UndoOptions::default())
        .expect("undo after restart");
    assert_eq!(env.fake.value(&hklm(r"SOFTWARE\Other"), "v"), None);
}

#[test]
fn undo_after_a_restart_needs_only_the_journal() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Restart");
    env.fake.put_value(&k, "v", RegValue::sz("before"));
    env.fake
        .put_value(&hkcu(r"Software\Gone\Sub"), "deep", RegValue::dword(5));
    env.fake.put_file(&p(r"D:\Junk\keep.tmp"), 77);
    env.fake
        .put_service("RestartSvc", StartType::AutomaticDelayed);
    env.fake.put_task(r"\Restart\T", true);
    let before = env.fake.snapshot();
    {
        let mut engine = env.open();
        let report = run(
            &mut engine,
            vec![
                set(&k, 1),
                Change::SetValue {
                    key: hklm(r"SOFTWARE\Brand\New\Key"),
                    name: "n".to_owned(),
                    value: RegValue::dword(1),
                },
                Change::DeleteKey {
                    key: hkcu(r"Software\Gone"),
                },
                Change::remove(p(r"D:\Junk\keep.tmp")),
                Change::ServiceStart {
                    service: "RestartSvc".to_owned(),
                    start: StartType::Disabled,
                },
                Change::Task {
                    task: r"\Restart\T".to_owned(),
                    enabled: false,
                },
            ],
        );
        assert_eq!(report.outcome, Outcome::Complete);
    }
    // A new engine (a new process) over the same system, with nothing but the journal.
    let mut engine = env.open();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone.len(), 6);
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_cut_last_line_is_dropped() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Torn");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    {
        let mut engine = env.open();
        run(&mut engine, vec![set(&k, 1)]);
    }
    let path = env.dir().join(FILE);
    let good = fs::read(&path).expect("journal");
    let mut f = OpenOptions::new()
        .append(true)
        .open(&path)
        .expect("journal");
    f.write_all(br#"{"t":"undo_intent","batch":1,"se"#)
        .expect("cut line");
    drop(f);
    let mut engine = env.open();
    assert_eq!(
        fs::read(&path).expect("journal"),
        good,
        "the cut line is gone"
    );
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undo");
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(0)));
    assert!(env.journal().len() > 6);
}

#[test]
fn a_damaged_line_with_good_lines_after_it_refuses_to_open() {
    let env = Env::new();
    {
        let mut engine = env.open();
        env.fake.put_task(r"\T", true);
        run(
            &mut engine,
            vec![Change::Task {
                task: r"\T".to_owned(),
                enabled: false,
            }],
        );
    }
    let path = env.dir().join(FILE);
    let text = fs::read_to_string(&path).expect("journal");
    let mut lines: Vec<&str> = text.lines().collect();
    lines[2] = "{not json";
    fs::write(&path, lines.join("\n") + "\n").expect("damage");
    match Engine::open(env.fake.clone(), env.config()) {
        Err(EngineError::Journal(JournalError::Corrupt { line: 3 })) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("opened a damaged journal"),
    }
    // The way on: the damaged journal is set aside for a person to look at, untouched, and a
    // new one starts, its batch numbers after the old ones.
    let aside = crate::journal::set_aside(&env.dir()).expect("set aside");
    assert_eq!(
        fs::read_to_string(&aside).expect("kept"),
        lines.join("\n") + "\n"
    );
    let mut engine = env.open();
    env.fake.put_task(r"\U", true);
    let report = run(
        &mut engine,
        vec![Change::Task {
            task: r"\U".to_owned(),
            enabled: false,
        }],
    );
    assert_eq!(report.batch, Some(2));
}

#[test]
fn one_engine_at_a_time() {
    let env = Env::new();
    let _first = env.open();
    match Engine::open(env.fake.clone(), env.config()) {
        Err(EngineError::Journal(JournalError::Busy)) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("two engines on one journal"),
    }
}

#[test]
fn a_newer_journal_is_left_alone() {
    let env = Env::new();
    fs::create_dir_all(env.dir()).expect("folder");
    fs::write(env.dir().join(FILE), "{\"t\":\"header\",\"format\":99}\n").expect("journal");
    match Engine::open(env.fake.clone(), env.config()) {
        Err(EngineError::Journal(JournalError::NewerFormat(99))) => {}
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("opened a newer journal"),
    }
}

/// A folder other accounts can write is never used: what the journal says steers an elevated
/// program, so the engine doesn't even read it.
#[test]
fn a_journal_folder_others_can_write_is_refused() {
    let env = Env::new();
    {
        let mut engine = env.open();
        env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
        run(&mut engine, vec![Change::remove(p(r"D:\Junk\a.tmp"))]);
    }
    env.fake.make_insecure(&env.dir());
    match Engine::open(env.fake.clone(), env.config()) {
        Err(crate::EngineError::Insecure(e)) => {
            assert_eq!(e.kind, crate::ErrorKind::AccessDenied)
        }
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("the engine opened a folder others can write"),
    }
}

/// A journal lost (deleted, or set aside when damaged) doesn't start the batch numbers again:
/// what the earlier batches left in the holding area keeps its place, and a new batch never
/// writes over it.
#[test]
fn batch_numbers_go_on_after_the_journal_is_lost() {
    let env = Env::new();
    let key = hkcu(r"Software\Old");
    env.fake.put_value(&key, "v", crate::RegValue::dword(1));
    {
        let mut engine = env.open();
        let report = run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
        assert_eq!(report.batch, Some(1));
    }
    let export = env.dir().join(crate::HOLDING).join("b1").join("1.key.json");
    let saved = std::fs::read(&export).expect("export");
    std::fs::remove_file(env.dir().join(crate::journal::FILE)).expect("journal deleted");
    let other = hkcu(r"Software\Other");
    env.fake.put_value(&other, "w", crate::RegValue::dword(2));
    let mut engine = env.open();
    let report = run(&mut engine, vec![Change::DeleteKey { key: other }]);
    assert_eq!(report.outcome, crate::Outcome::Complete);
    assert_eq!(report.batch, Some(2));
    assert_eq!(
        std::fs::read(&export).expect("export"),
        saved,
        "left as it was"
    );
}

/// A compaction cut by a crash before its rename leaves the journal as it was; what it had
/// written beside it is dropped when the engine opens.
#[test]
fn a_cut_compaction_leaves_the_journal_whole() {
    let env = Env::new();
    {
        let mut engine = env.open();
        env.fake.put_task(r"\T", true);
        run(
            &mut engine,
            vec![Change::Task {
                task: r"\T".to_owned(),
                enabled: false,
            }],
        );
    }
    let new = env.dir().join("journal.jsonl.new");
    fs::write(&new, "{\"t\":\"header\",\"format\":1}\n{\"t\":\"bat").expect("leftover");
    let engine = env.open();
    assert!(!new.exists());
    assert_eq!(engine.batches().count(), 1);
}

/// A crash between a move into the holding area and the held item's lockdown: the engine,
/// opening again, finds the move made and locks the item down then.
#[test]
fn a_held_item_left_open_by_a_crash_is_locked_down_on_opening() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let engine = env.open();
    let preview = engine.preview("Test", vec![Change::remove(p(r"D:\Junk\a.tmp"))]);
    // The restore point, then the move: the process dies right after it.
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    let held = env.dir().join(crate::HOLDING).join("b1").join("1");
    assert_eq!(
        env.fake.security(&held).as_deref(),
        Some(crate::fake::PLAIN_SDDL)
    );
    let (_engine, recovery) = env.reopen();
    assert_eq!(recovery.found.len(), 1, "{recovery:?}");
    assert_eq!(
        env.fake.security(&held).as_deref(),
        Some(crate::HELD_SECURITY)
    );
}

/// The engine's folder is used only when nothing on its way can lead elsewhere: a junction on
/// it, or a folder above it others can write (a `Mister Cleaner` folder a standard program made
/// first under `ProgramData`), keeps the engine closed.
#[test]
fn the_engines_folder_is_used_only_when_its_whole_way_is_safe() {
    let refused = |env: &Env| match Engine::open(env.fake.clone(), env.config()) {
        Err(crate::EngineError::Insecure(_)) => {}
        Err(e) => panic!("another error: {e}"),
        Ok(_) => panic!("the engine opened"),
    };
    // A junction where the engine's folder is.
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Elsewhere"));
    env.fake.junction(&env.dir(), &p(r"D:\Elsewhere"));
    refused(&env);
    // A folder above it that others can write.
    let env = Env::new();
    env.fake.make_insecure(env.tmp.path());
    refused(&env);
}

/// While the engine is open, its folder and the folders above it are held open: no other
/// program can take them away or put a junction in their place.
#[test]
fn the_engines_folder_cant_be_swapped_while_it_is_open() {
    let env = Env::new();
    env.fake.put_dir(&env.dir());
    let _engine = env.open();
    assert!(!env.fake.take_away(&env.dir()));
    assert!(!env.fake.take_away(env.tmp.path()));
    assert!(!env.fake.junction(&env.dir(), &p(r"D:\Elsewhere")));
}

/// What the batches of a journal set aside left in the holding area isn't stuck there: the
/// engine lists it, and deletes it when a person says so.
#[test]
fn what_a_journal_set_aside_left_in_the_holding_area_can_go() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let key = hkcu(r"Software\Old");
    env.fake.put_value(&key, "v", crate::RegValue::dword(1));
    {
        let mut engine = env.open();
        let report = run(
            &mut engine,
            vec![
                Change::remove(p(r"D:\Junk\a.tmp")),
                Change::DeleteKey { key: key.clone() },
            ],
        );
        assert_eq!(report.done, vec![1, 2]);
    }
    crate::journal::set_aside(&env.dir()).expect("set aside");
    let held = env.dir().join(crate::HOLDING).join("b1");
    // (The fake's view of the folder the engine made on the disk.)
    env.fake.put_dir(&held);
    let mut engine = env.open();
    assert_eq!(engine.orphaned(), vec![1]);
    engine.purge_orphaned(1).expect("purged");
    assert!(engine.orphaned().is_empty());
    assert!(!exists(&env, &held.join("1")), "the held file is gone");
    assert!(!held.exists(), "the key's export too");
    assert!(
        engine.purge_orphaned(7).is_ok(),
        "nothing there: nothing to do"
    );
}

/// The PC stopped as a log was being copied: a part of a copy, which has no write time of the log's yet.
fn log_with_half_a_copy(since: impl Fn(&Env)) -> (Env, Engine<FakeSystem>, Recovery) {
    let env = Env::new();
    let log = p(r"D:\Logs\app.log");
    env.fake.put_file(&log, 9);
    let engine = env.open();
    let change = Change::Truncate {
        path: log,
        root: None,
    };
    let preview = engine.preview("Test", vec![change]);
    let copy = engine.holding_dir().join("b1").join("1");
    env.fake.after_op(Op::Copy, 0, move |f| {
        f.touch(&copy, 4);
        panic!("crash");
    });
    run_crashing(engine, &preview);
    since(&env);
    let (engine, recovery) = env.reopen();
    (env, engine, recovery)
}

/// Its program went on writing to the log, or emptied it itself: the half copy never goes over it.
#[test]
fn half_a_copy_of_a_log_is_never_written_over_it() {
    let log = p(r"D:\Logs\app.log");
    for size in [20, 0] {
        let (env, mut engine, recovery) = log_with_half_a_copy(|env| env.fake.touch(&log, size));
        assert_eq!(recovery.found, vec![(1, 1, Found::NotApplied)], "{size}");
        for force in [false, true] {
            let undo = engine.undo_change(1, 1, UndoOptions { force });
            assert_eq!(undo, Err(UndoError::NothingToUndo), "{size}");
        }
        assert_eq!(env.fake.file(&log).map(|f| f.size), Some(size));
        // The half copy goes with the next purge.
        engine.purge_batch(1).expect("purge");
        assert!(!exists(&env, &engine.holding_dir().join("b1").join("1")));
    }
}

/// A copy that isn't the one the emptying was made with brings nothing back.
#[test]
fn a_copy_that_isnt_whole_brings_nothing_back() {
    let env = Env::new();
    let log = p(r"D:\Logs\app.log");
    env.fake.put_file(&log, 9);
    let mut engine = env.open();
    let change = Change::Truncate {
        path: log.clone(),
        root: None,
    };
    run(&mut engine, vec![change]);
    env.fake
        .touch(&engine.holding_dir().join("b1").join("1"), 4);
    let undo = engine.undo_change(1, 1, UndoOptions { force: true });
    assert!(
        matches!(undo, Err(UndoError::HoldingMissing(_))),
        "{undo:?}"
    );
    assert_eq!(env.fake.file(&log).map(|f| f.size), Some(0));
}

/// What a start says of the second key, whose first copy says `x = 1`, and what is in the key after a
/// plain undo of the whole batch.
fn second_key_after(scene: impl FnOnce(&Env, &RegKey, Engine<FakeSystem>, Preview)) {
    let env = Env::new();
    let (first, second) = (hkcu(r"Software\First"), hkcu(r"Software\Second"));
    for key in [&first, &second] {
        env.fake.put_value(key, "x", RegValue::dword(1));
        env.fake
            .put_value(&key.child("Sub"), "y", RegValue::sz("one"));
        env.fake
            .put_value(&key.child("Tail"), "z", RegValue::sz("two"));
    }
    let engine = env.open();
    let changes = [&first, &second].map(|key| Change::DeleteKey { key: key.clone() });
    let preview = engine.preview("Test", changes.to_vec());
    scene(&env, &second, engine, preview);
    let theirs = env.fake.export(&second);

    let (mut engine, recovery) = env.reopen();
    assert!(
        matches!(recovery.found.last(), Some((1, 2, Found::Unknown(_)))),
        "{:?}",
        recovery.found
    );
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(
        matches!(undo.failed[..], [(1, 2, UndoError::Drifted(_))]),
        "{undo:?}"
    );
    assert!(env.fake.key_exists(&first), "the other one comes back");
    assert_eq!(env.fake.export(&second), theirs, "written over");
    // The person says that it may go.
    engine
        .undo_change(1, 2, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.value(&second, "x"), Some(RegValue::dword(1)));
}

/// The cut came before the key was touched, and its program wrote into it later: nothing of it was
/// removed, so what is there is newer than the copy.
#[test]
fn a_key_its_program_changed_after_the_cut_is_asked_about() {
    second_key_after(|env, second, engine, preview| {
        env.fake.crash_before(Op::DeleteKey);
        run_crashing(engine, &preview);
        env.fake.put_value(second, "x", RegValue::dword(2));
    });
    // In a subkey, and a new subkey, with all the copy has still there.
    second_key_after(|env, second, engine, preview| {
        env.fake.crash_before(Op::DeleteKey);
        run_crashing(engine, &preview);
        env.fake
            .put_value(&second.child("Sub"), "y", RegValue::sz("newer"));
    });
    second_key_after(|env, second, engine, preview| {
        env.fake.crash_before(Op::DeleteKey);
        run_crashing(engine, &preview);
        env.fake
            .put_value(&second.child("New"), "n", RegValue::dword(2));
    });
}

/// The key went, the cut came before its line, and its program made it again since.
#[test]
fn a_key_its_program_made_again_after_the_cut_is_asked_about() {
    second_key_after(|env, second, engine, preview| {
        // The restore point, the first key, the second.
        env.fake.crash_after(2);
        run_crashing(engine, &preview);
        assert!(!env.fake.key_exists(second));
        env.fake.put_value(second, "x", RegValue::dword(2));
    });
}

/// Really half removed, and written into since: before the start looks, or between that and the undo.
#[test]
fn a_half_removed_key_written_into_since_is_asked_about() {
    for early in [true, false] {
        let env = Env::new();
        let key = hkcu(r"Software\Half");
        env.fake.put_value(&key, "x", RegValue::dword(1));
        for sub in ["One", "Two"] {
            env.fake
                .put_value(&key.child(sub), "y", RegValue::sz("one"));
        }
        let engine = env.open();
        let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
        env.fake.crash_key_delete_partway();
        run_crashing(engine, &preview);
        let write = || env.fake.put_value(&key, "x", RegValue::dword(2));
        if early {
            write();
        }
        let (mut engine, recovery) = env.reopen();
        match &recovery.found[..] {
            [(1, 1, Found::Unknown(_))] if early => {}
            [(1, 1, Found::Partial)] if !early => {}
            other => panic!("{other:?}"),
        }
        if !early {
            write();
        }
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert!(
            matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
            "{undo:?}"
        );
        assert_eq!(env.fake.value(&key, "x"), Some(RegValue::dword(2)));
    }
}

/// Half of a key is there, after a removal or an undo that was cut, and another program changed it since:
/// a value, a new value, a new subkey, or who may use it. Before the start looks, or between that and the
/// undo. A plain undo asks, and leaves it all as it is.
#[test]
fn half_a_key_that_another_program_changed_is_asked_about() {
    type Theirs = (&'static str, fn(&Env, &RegKey));
    let theirs: [Theirs; 5] = [
        ("a value", |env, key| {
            env.fake.put_value(key, "x", RegValue::dword(2));
        }),
        ("a new value", |env, key| {
            env.fake.put_value(key, "new", RegValue::dword(2));
        }),
        ("a new subkey", |env, key| {
            env.fake
                .put_value(&key.child("New"), "n", RegValue::dword(2));
        }),
        ("its permissions", |env, key| {
            env.fake
                .set_key_security(key, "O:BAG:SYD:P(A;CI;KA;;;SY)(A;CI;KR;;;WD)");
        }),
        ("a subkey's permissions", |env, key| {
            env.fake
                .set_key_security(&key.child("Two"), "O:BAG:SYD:P(A;CI;KA;;;SY)(A;CI;KR;;;WD)");
        }),
    ];
    for (what, change) in theirs {
        for (cut_undo, early) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("{what}, cut undo: {cut_undo}, early: {early}");
            let env = Env::new();
            let key = hkcu(r"Software\Half");
            env.fake.put_value(&key, "x", RegValue::dword(1));
            for sub in ["One", "Two"] {
                env.fake
                    .put_value(&key.child(sub), "y", RegValue::sz("one"));
            }
            let before = env.fake.snapshot();
            let mut engine = env.open();
            let delete = vec![Change::DeleteKey { key: key.clone() }];
            if cut_undo {
                run(&mut engine, delete);
                env.fake.crash_before(Op::ImportKey);
                let died = catch_unwind(AssertUnwindSafe(|| {
                    engine.undo_change(1, 1, UndoOptions::default())
                }));
                assert!(died.is_err(), "{what}");
                drop(engine);
                // What a cut import leaves: its values, and some of its subkeys.
                env.fake.put_value(&key, "x", RegValue::dword(1));
                env.fake
                    .put_value(&key.child("Two"), "y", RegValue::sz("one"));
            } else {
                let preview = engine.preview("Test", delete);
                env.fake.crash_key_delete_partway();
                run_crashing(engine, &preview);
            }
            assert!(!env.fake.key_exists(&key.child("One")), "{what}");
            assert!(env.fake.key_exists(&key.child("Two")), "{what}");
            if early {
                change(&env, &key);
            }
            let (mut engine, recovery) = env.reopen();
            match &recovery.found[..] {
                [(1, 1, Found::Unknown(_))] if early => {}
                [(1, 1, Found::Partial)] if !early => {}
                other => panic!("{what}: {other:?}"),
            }
            if !early {
                change(&env, &key);
            }
            let now = env.fake.snapshot();
            let undo = engine.undo_batch(1, UndoOptions::default());
            assert!(
                matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
                "{what}: {undo:?}"
            );
            assert_eq!(env.fake.snapshot(), now, "{what}");
            assert_ne!(now, before, "{what}");
        }
    }
}
