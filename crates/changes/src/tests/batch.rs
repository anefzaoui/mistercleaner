//! Preview, restore point, failure halfway, skips and the order of undos.

use std::time::Duration;

use super::*;
use crate::fake::Op;
use crate::journal::{End, Record, RestorePointRecord};
use crate::{
    Action, ErrorKind, Outcome, Refusal, RegValue, StartType, State, Status, UndoError, UndoOptions,
};

#[test]
fn preview_lists_each_change_and_changes_nothing() {
    let env = Env::new();
    let key = hklm(r"SOFTWARE\Policies\Example");
    env.fake.put_value(&key, "Telemetry", RegValue::dword(1));
    env.fake.put_file(&p(r"D:\Junk\big.tmp"), 3 * 1024 * 1024);
    env.fake.put_service("DiagSvc", StartType::Automatic);
    let engine = env.open();
    let preview = engine.preview(
        "Privacy",
        vec![
            Change::SetValue {
                key: key.clone(),
                name: "Telemetry".to_owned(),
                value: RegValue::dword(0),
            },
            Change::remove(p(r"D:\Junk\big.tmp")),
            Change::ServiceStart {
                service: "DiagSvc".to_owned(),
                start: StartType::Disabled,
            },
            Change::remove(p(r"D:\Junk\gone.tmp")),
        ],
    );
    assert!(env.fake.ops().is_empty(), "a preview changes nothing");
    let lines = preview.lines();
    assert_eq!(
        lines[0],
        r#"HKLM\SOFTWARE\Policies\Example, value "Telemetry": DWORD 1 → DWORD 0. It can be undone exactly."#
    );
    assert_eq!(
        lines[1],
        r"D:\Junk\big.tmp (file, 3.0 MB): move to the holding area. It can be undone until the holding area is emptied."
    );
    assert_eq!(
        lines[2],
        "Service DiagSvc: start Automatic → Disabled. It can be undone exactly."
    );
    assert!(
        lines[3].ends_with("not there, nothing to do."),
        "{}",
        lines[3]
    );
    assert_eq!(preview.items()[3].action, Action::Missing);
    // The log's form names no path, key or value.
    let summary = preview.summary();
    assert_eq!(
        summary,
        "1 files and folders (3.0 MB), 1 registry values, 1 services"
    );
}

#[test]
fn restore_point_comes_first() {
    let env = Env::new();
    env.fake.put_task(r"\T", true);
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![Change::Task {
            task: r"\T".to_owned(),
            enabled: false,
        }],
    );
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(env.fake.ops(), vec![Op::RestorePoint, Op::SetTask]);
    assert_eq!(
        env.fake.restore_points(),
        vec!["Mister Cleaner: Test".to_owned()]
    );
    assert!(matches!(
        report.restore_point,
        Some(RestorePointRecord::Made { .. })
    ));
}

#[test]
fn no_restore_point_asks_and_no_means_nothing_changes() {
    let env = Env::new();
    env.fake.put_task(r"\T", true);
    let change = Change::Task {
        task: r"\T".to_owned(),
        enabled: false,
    };
    let mut engine = env.open();

    env.fake.fail(
        Op::RestorePoint,
        0,
        SysError::new(ErrorKind::Disabled, "System Restore is off"),
    );
    let preview = engine.preview("Test", vec![change.clone()]);
    let mut asked = Vec::new();
    let report = engine
        .run(&preview, &mut |e: &SysError| {
            asked.push(e.kind);
            false
        })
        .expect("runs");
    assert_eq!(asked, vec![ErrorKind::Disabled]);
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert!(env.fake.ops().is_empty());
    assert_eq!(env.fake.task(r"\T"), Some(true));
    let b = engine
        .batch(report.batch.expect("batch"))
        .expect("journalled");
    assert_eq!(b.end, Some(End::Cancelled));
    assert!(b.steps.is_empty());

    // Saying yes goes on, and the journal says there was none.
    env.fake.fail(
        Op::RestorePoint,
        0,
        SysError::new(ErrorKind::Disabled, "System Restore is off"),
    );
    let preview = engine.preview("Test", vec![change]);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(env.fake.task(r"\T"), Some(false));
    assert!(matches!(
        report.restore_point,
        Some(RestorePointRecord::Failed {
            continued: true,
            ..
        })
    ));
}

#[test]
fn a_failure_halfway_stops_the_batch_and_its_undo_puts_everything_back() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Half");
    env.fake.put_value(&k, "a", RegValue::dword(1));
    env.fake.put_value(&k, "b", RegValue::dword(1));
    env.fake.put_file(&p(r"D:\Half\x.tmp"), 10);
    env.fake.put_service("HalfSvc", StartType::Manual);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    // The second registry write fails.
    env.fake.fail(
        Op::SetValue,
        1,
        SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5),
    );
    let report = run(
        &mut engine,
        vec![
            Change::remove(p(r"D:\Half\x.tmp")),
            Change::SetValue {
                key: k.clone(),
                name: "a".to_owned(),
                value: RegValue::dword(0),
            },
            Change::SetValue {
                key: k.clone(),
                name: "b".to_owned(),
                value: RegValue::dword(0),
            },
            Change::ServiceStart {
                service: "HalfSvc".to_owned(),
                start: StartType::Disabled,
            },
        ],
    );
    let batch = report.batch.expect("batch");
    assert_eq!(
        report.outcome,
        Outcome::Halted {
            at: 3,
            error: "access denied (error 0x5)".to_owned()
        }
    );
    assert_eq!(report.done, vec![1, 2]);
    // Made: 1 and 2. Not made: 3 (failed, nothing changed) and 4 (never tried).
    assert!(!exists(&env, &p(r"D:\Half\x.tmp")));
    assert_eq!(env.fake.value(&k, "a"), Some(RegValue::dword(0)));
    assert_eq!(env.fake.value(&k, "b"), Some(RegValue::dword(1)));
    assert_eq!(env.fake.service("HalfSvc"), Some(StartType::Manual));
    let view = engine.batch(batch).expect("batch");
    assert_eq!(view.steps[&3].status, Status::Failed { partial: false });
    assert!(!view.steps.contains_key(&4));
    assert!(matches!(view.end, Some(End::Halted { at: 3, .. })));

    let undo = engine.undo_batch(batch, UndoOptions::default());
    assert_eq!(undo.undone, vec![(batch, 2), (batch, 1)], "last first");
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_key_removal_that_fails_partway_is_put_back_whole() {
    let env = Env::new();
    let key = hkcu(r"Software\Partly");
    env.fake.put_value(&key, "top", RegValue::dword(7));
    env.fake.put_value(&key.child("A"), "a", RegValue::sz("a"));
    env.fake.put_value(&key.child("B"), "b", RegValue::sz("b"));
    let before = env.fake.snapshot();
    let mut engine = env.open();
    env.fake.fail_key_delete_partway();
    let report = run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    let batch = report.batch.expect("batch");
    assert!(matches!(report.outcome, Outcome::Halted { at: 1, .. }));
    assert_ne!(env.fake.snapshot(), before, "a subkey went");
    assert_eq!(
        engine.batch(batch).expect("batch").steps[&1].status,
        Status::Failed { partial: true }
    );
    let undo = engine.undo_batch(batch, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn a_target_changed_since_the_preview_is_skipped_untouched() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 10);
    env.fake.put_file(&p(r"D:\Junk\b.tmp"), 10);
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\Junk\a.tmp")),
            Change::remove(p(r"D:\Junk\b.tmp")),
        ],
    );
    // Another program writes a.tmp after the preview.
    env.fake.touch(&p(r"D:\Junk\a.tmp"), 99);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![2]);
    assert_eq!(
        report.skipped,
        vec![(1, "changed since the preview".to_owned())]
    );
    assert_eq!(
        env.fake.file(&p(r"D:\Junk\a.tmp")).map(|f| f.size),
        Some(99)
    );
    assert!(!exists(&env, &p(r"D:\Junk\b.tmp")));
}

#[test]
fn overlapping_changes_in_one_batch_are_refused() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let k = hklm(r"SOFTWARE\Over");
    env.fake.put_value(&k, "v", RegValue::dword(1));
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\Junk")),
            Change::remove(p(r"d:/junk/A.TMP")),
            Change::DeleteKey { key: k.clone() },
            Change::SetValue {
                key: k,
                name: "V".to_owned(),
                value: RegValue::dword(2),
            },
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Apply,
            Action::Refused(Refusal::Overlaps(1)),
            Action::Apply,
            Action::Refused(Refusal::Overlaps(3)),
        ]
    );

    // The other way round: the inner one first, then what holds it.
    let deep = hklm(r"SOFTWARE\Over\Deep");
    env.fake.put_value(&deep, "d", RegValue::dword(1));
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\Junk\a.tmp")),
            Change::remove(p(r"D:\Junk")),
            Change::SetValue {
                key: deep.clone(),
                name: "d".to_owned(),
                value: RegValue::dword(2),
            },
            Change::DeleteKey {
                key: hklm(r"SOFTWARE\Over"),
            },
            Change::DeleteKey { key: deep },
            // A neighbour whose name starts the same is not inside.
            Change::remove(p(r"D:\Junk2")),
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Apply,
            Action::Refused(Refusal::Overlaps(1)),
            Action::Apply,
            Action::Refused(Refusal::Overlaps(3)),
            Action::Refused(Refusal::Overlaps(3)),
            Action::Missing,
        ]
    );
}

#[test]
fn nothing_to_do_makes_no_batch_and_no_restore_point() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Same");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![
            Change::SetValue {
                key: k,
                name: "v".to_owned(),
                value: RegValue::dword(0),
            },
            Change::remove(p(r"relative\path")),
        ],
    );
    assert_eq!(report.outcome, Outcome::NothingToDo);
    assert_eq!(report.batch, None);
    assert!(env.fake.ops().is_empty());
    assert!(env.fake.restore_points().is_empty());
    assert_eq!(engine.batches().count(), 0);
}

#[test]
fn a_later_change_on_the_same_target_is_undone_first() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Order");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    let mut engine = env.open();
    let set = |n| Change::SetValue {
        key: k.clone(),
        name: "v".to_owned(),
        value: RegValue::dword(n),
    };
    let start = env.fake.now();
    let first = run(&mut engine, vec![set(1)]).batch.expect("batch");
    env.fake.advance(Duration::from_secs(5));
    let second = run(&mut engine, vec![set(2)]).batch.expect("batch");
    assert_eq!(
        engine.undo_change(first, 1, UndoOptions::default()),
        Err(UndoError::Conflict {
            batch: second,
            seq: 1
        })
    );
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(2)));
    let undo = engine.undo_since(start, UndoOptions::default());
    assert_eq!(undo.undone, vec![(second, 1), (first, 1)]);
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(0)));
    assert_eq!(
        engine.undo_change(first, 1, UndoOptions::default()),
        Err(UndoError::AlreadyUndone)
    );
}

#[test]
fn a_target_changed_since_needs_force() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\Drift");
    env.fake.put_value(&k, "v", RegValue::dword(0));
    let mut engine = env.open();
    let batch = run(
        &mut engine,
        vec![Change::SetValue {
            key: k.clone(),
            name: "v".to_owned(),
            value: RegValue::dword(1),
        }],
    )
    .batch
    .expect("batch");
    // Something else writes the value afterwards.
    env.fake.put_value(&k, "v", RegValue::dword(9));
    assert_eq!(
        engine.undo_change(batch, 1, UndoOptions::default()),
        Err(UndoError::Drifted("DWORD 9".to_owned()))
    );
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(9)));
    engine
        .undo_change(batch, 1, UndoOptions { force: true })
        .expect("forced undo");
    assert_eq!(env.fake.value(&k, "v"), Some(RegValue::dword(0)));
}

#[test]
fn each_change_is_journalled_before_and_after() {
    let env = Env::new();
    let k = hklm(r"SOFTWARE\J");
    env.fake.put_value(&k, "v", RegValue::dword(3));
    let mut engine = env.open();
    let time = crate::engine::ms(env.fake.now());
    run(
        &mut engine,
        vec![Change::DeleteValue {
            key: k.clone(),
            name: "v".to_owned(),
        }],
    );
    let records = env.journal();
    let kinds: Vec<&str> = records
        .iter()
        .map(|r| match r {
            Record::Header { .. } => "header",
            Record::Batch { .. } => "batch",
            Record::RestorePoint { .. } => "restore point",
            Record::Intent { .. } => "intent",
            Record::Done { .. } => "done",
            Record::End { .. } => "end",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["header", "batch", "restore point", "intent", "done", "end"]
    );
    let Record::Intent {
        batch,
        seq,
        time: t,
        step,
    } = &records[3]
    else {
        panic!("an intent")
    };
    assert_eq!((*batch, *seq, *t), (1, 1, time));
    assert_eq!(step.old, State::Value(Some(RegValue::dword(3))));
    assert_eq!(step.new, State::Value(None));
}

/// Two spellings of one place (a short 8.3 name and the long one) overlap like one spelling:
/// compared by file identity, not by text.
#[test]
fn two_spellings_of_one_place_overlap() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\LongFolder"));
    env.fake.put_file(&p(r"D:\LongFolder\x.tmp"), 1);
    env.fake.put_file(&p(r"D:\LongFolder\y.tmp"), 1);
    env.fake.put_dir(&p(r"D:\Other"));
    env.fake.put_file(&p(r"D:\Other\z.tmp"), 1);
    env.fake
        .short_name(&p(r"D:\LONGFO~1"), &p(r"D:\LongFolder"));
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\LongFolder\x.tmp")),
            // The same file by its short folder name.
            Change::remove(p(r"D:\LONGFO~1\x.tmp")),
            // The folder that holds change 1, by its short name.
            Change::remove(p(r"D:\LONGFO~1")),
            Change::remove(p(r"D:\Other\z.tmp")),
            // An empty folder's removal may follow the removal of what is inside it.
            Change::remove_empty_folder(p(r"D:\Other")),
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Apply,
            Action::Refused(Refusal::Overlaps(1)),
            Action::Refused(Refusal::Overlaps(1)),
            Action::Apply,
            Action::Apply,
        ]
    );
}
