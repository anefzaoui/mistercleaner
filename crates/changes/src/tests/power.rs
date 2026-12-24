//! The power goes while the registry is only in memory: Windows puts it on the disk seconds after a
//! write, the journal at once. What the journal says must be true after the cut too.

use super::*;
use crate::fake::Op;
use crate::journal::{Found, Synced, synced};
use crate::system::ErrorKind;
use crate::{BatchKind, RegValue, Status, UndoError, UndoOptions};
use std::time::Duration;

fn app() -> RegKey {
    hkcu(r"Software\Cut")
}

/// A key with something under it, on the disk.
fn with_key() -> Env {
    let env = Env::new();
    env.fake.put_value(&app(), "top", RegValue::dword(1));
    env.fake
        .put_value(&app().child("Sub"), "x", RegValue::sz("one"));
    env.fake.registry_written();
    env
}

/// The changes to try: a key removed, a value set, a value removed, a value made in a new key.
fn kinds() -> Vec<Change> {
    vec![
        Change::DeleteKey { key: app() },
        Change::SetValue {
            key: app(),
            name: "top".to_owned(),
            value: RegValue::dword(2),
        },
        Change::DeleteValue {
            key: app(),
            name: "top".to_owned(),
        },
        Change::SetValue {
            key: app().child("New"),
            name: "made".to_owned(),
            value: RegValue::dword(3),
        },
    ]
}

/// The change made, and Windows has had the time to put it on the disk.
fn made(env: &Env, change: &Change) -> Engine<FakeSystem> {
    let mut engine = env.open();
    let report = run(&mut engine, vec![change.clone()]);
    assert_eq!(report.done, vec![1], "{report:?}");
    env.fake.registry_written();
    engine
}

fn status(engine: &Engine<FakeSystem>) -> Status {
    engine.batch(1).expect("batch").steps[&1].status.clone()
}

fn undo_dying(engine: Engine<FakeSystem>) {
    let mut engine = engine;
    let died = catch_unwind(AssertUnwindSafe(|| {
        engine.undo_change(1, 1, UndoOptions::default())
    }));
    assert!(died.is_err(), "it was to die");
}

#[test]
fn what_is_undone_is_still_undone_after_a_power_cut() {
    for change in kinds() {
        let env = with_key();
        let before = env.fake.snapshot();
        let mut engine = made(&env, &change);
        engine
            .undo_change(1, 1, UndoOptions::default())
            .expect("undone");
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Undone);
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

#[test]
fn a_power_cut_between_the_write_and_the_flush_leaves_the_undo_to_do() {
    for change in kinds() {
        let env = with_key();
        let before = env.fake.snapshot();
        let engine = made(&env, &change);
        env.fake.crash_before(Op::FlushKey);
        undo_dying(engine);
        env.fake.power_cut();
        let (mut engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::NotUndone)]);
        engine
            .undo_change(1, 1, UndoOptions::default())
            .expect("undone");
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

/// The program dies first, its next start finds the undo made; then the power goes.
#[test]
fn an_undo_the_next_start_settles_is_on_the_disk_before_it_says_so() {
    for change in kinds() {
        let env = with_key();
        let before = env.fake.snapshot();
        let engine = made(&env, &change);
        env.fake.crash_before(Op::FlushKey);
        undo_dying(engine);
        let (engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::Undone)]);
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Undone);
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

#[test]
fn an_undo_that_cant_reach_the_disk_isnt_undone_and_can_be_tried_again() {
    let no = || SysError::new(ErrorKind::Other, "the disk said no");
    for change in kinds() {
        let env = with_key();
        let before = env.fake.snapshot();
        let mut engine = made(&env, &change);
        env.fake.fail(Op::FlushKey, 0, no());
        let e = engine
            .undo_change(1, 1, UndoOptions::default())
            .expect_err("not undone");
        assert!(matches!(e, UndoError::NotOnDisk(_)), "{e}");
        assert!(e.to_string().contains("the disk said no"), "{e}");
        assert_eq!(status(&engine), Status::Undoing);
        // Again, without force, also when it is found as it was before: on the disk this time.
        engine
            .undo_change(1, 1, UndoOptions::default())
            .expect("undone");
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Undone);
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
    // The same when the next start finds it: it stays open until its undo is on the disk.
    let env = with_key();
    let engine = made(&env, &kinds()[0]);
    env.fake.crash_before(Op::FlushKey);
    undo_dying(engine);
    env.fake.fail(Op::FlushKey, 0, no());
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![]);
    assert_eq!(status(&engine), Status::Undoing);
}

/// Also of a value: set, removed, or made in a new key. No cut brings back what was called done.
#[test]
fn what_is_done_is_still_done_after_a_power_cut() {
    for change in kinds() {
        let env = with_key();
        let mut engine = env.open();
        let report = run(&mut engine, vec![change.clone()]);
        assert_eq!(report.done, vec![1], "{report:?}");
        let made = env.fake.snapshot();
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Done);
        assert_eq!(env.fake.snapshot(), made, "{change:?}");

        // The same when the program dies before the line, and its next start settles it.
        let env = with_key();
        let engine = env.open();
        let preview = engine.preview("Test", vec![change.clone()]);
        // The restore point, then the change.
        env.fake.crash_after(1);
        run_crashing(engine, &preview);
        let (engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
        let made = env.fake.snapshot();
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Done);
        assert_eq!(
            env.fake.snapshot(),
            made,
            "settled by the start: {change:?}"
        );
    }
}

/// Its saved copy and its line are on the disk before the key goes, and it is gone from the disk
/// before it says so: no cut leaves half a key behind a "done".
#[test]
fn a_removed_key_is_gone_from_the_disk_before_it_says_so() {
    let env = with_key();
    let mut engine = env.open();
    let report = run(&mut engine, vec![Change::DeleteKey { key: app() }]);
    assert_eq!(report.done, vec![1]);
    drop(engine);
    env.fake.power_cut();
    assert!(!env.fake.key_exists(&app()));
    let mut engine = env.open();
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undone");
    assert!(env.fake.key_exists(&app().child("Sub")));
}

/// The program dies right after the removal, its next start finds the key gone; then the power goes.
#[test]
fn a_removal_the_next_start_settles_is_on_the_disk_before_it_says_so() {
    let env = with_key();
    let before = env.fake.snapshot();
    let engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: app() }]);
    env.fake.crash_before(Op::FlushKey);
    run_crashing(engine, &preview);
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
    drop(engine);
    env.fake.power_cut();
    assert!(!env.fake.key_exists(&app()), "back behind a \"done\"");
    env.open()
        .undo_change(1, 1, UndoOptions::default())
        .expect("undone");
    assert_eq!(env.fake.snapshot(), before);
    // A flush that fails there settles nothing: the start after it does.
    let engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: app() }]);
    env.fake.crash_before(Op::FlushKey);
    run_crashing(engine, &preview);
    env.fake
        .fail(Op::FlushKey, 0, SysError::new(ErrorKind::Other, "no"));
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![]);
    drop(engine);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(2, 1, Found::Applied)]);
    engine
        .undo_change(2, 1, UndoOptions::default())
        .expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

fn the_disk_says_no(env: &Env) {
    let no = SysError::new(ErrorKind::Other, "the disk said no");
    env.fake.fail(Op::FlushKey, 0, no);
}

fn deleted_for_good(env: &Env, engine: &mut Engine<FakeSystem>) {
    env.fake.advance(Duration::from_secs(90 * 24 * 3600));
    engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
}

/// A change that Windows couldn't put on the disk isn't called done: the next start settles it, whether
/// the power went or not, and no deletion for good takes what its undo needs before that.
#[test]
fn what_isnt_on_the_disk_isnt_called_done() {
    for change in kinds() {
        for (cut, back) in [(false, false), (false, true), (true, false), (true, true)] {
            let env = with_key();
            let before = env.fake.snapshot();
            let mut engine = env.open();
            the_disk_says_no(&env);
            let report = run(&mut engine, vec![change.clone()]);
            assert!(report.done.is_empty(), "{report:?}");
            assert!(matches!(report.unknown[..], [(1, _)]), "{report:?}");
            assert_eq!(report.outcome, crate::Outcome::Unsettled);
            let made = env.fake.snapshot();
            assert_eq!(status(&engine), Status::Pending);
            deleted_for_good(&env, &mut engine);
            assert_eq!(status(&engine), Status::Pending, "{change:?}");
            drop(engine);
            if cut {
                env.fake.power_cut();
            } else {
                // Still not: it stays open.
                the_disk_says_no(&env);
                let (engine, recovery) = env.reopen();
                assert_eq!(recovery.found, vec![]);
                assert_eq!(status(&engine), Status::Pending);
            }
            let (mut engine, recovery) = env.reopen();
            let (found, after) = match cut {
                true => (Found::NotApplied, &before),
                false => (Found::Applied, &made),
            };
            assert_eq!(recovery.found, vec![(1, 1, found)], "{change:?}");
            if back && !cut {
                engine
                    .undo_change(1, 1, UndoOptions::default())
                    .expect("undone");
            }
            deleted_for_good(&env, &mut engine);
            drop(engine);
            env.fake.power_cut();
            let after = if back { &before } else { after };
            assert_eq!(&env.fake.snapshot(), after, "{change:?}, {cut}, {back}");
        }
    }
}

/// The same of an undo: it stands, with what a next undo needs, whatever comes first: a cut, or a deletion
/// for good.
#[test]
fn an_undo_that_isnt_on_the_disk_isnt_called_undone() {
    for change in kinds() {
        for deletion_first in [true, false] {
            let env = with_key();
            let before = env.fake.snapshot();
            let mut engine = made(&env, &change);
            the_disk_says_no(&env);
            let undo = engine.undo_change(1, 1, UndoOptions::default());
            assert!(matches!(undo, Err(UndoError::NotOnDisk(_))), "{undo:?}");
            assert_eq!(status(&engine), Status::Undoing);
            if deletion_first {
                deleted_for_good(&env, &mut engine);
            }
            drop(engine);
            // The change is back, and so is what its undo needs.
            env.fake.power_cut();
            let (mut engine, recovery) = env.reopen();
            assert_eq!(recovery.found, vec![(1, 1, Found::NotUndone)]);
            engine
                .undo_change(1, 1, UndoOptions::default())
                .expect("undone");
            deleted_for_good(&env, &mut engine);
            drop(engine);
            env.fake.power_cut();
            assert_eq!(env.fake.snapshot(), before, "{change:?}, {deletion_first}");
        }
    }
}

/// Windows can't write its registry to the disk at all: not after the change, not at the next start, not
/// after the undo. What was there is back in the running Windows all the same, with its copy kept.
#[test]
fn a_change_comes_back_though_the_disk_never_takes_it() {
    for change in kinds() {
        let env = with_key();
        let before = env.fake.snapshot();
        let mut engine = env.open();
        the_disk_says_no(&env);
        run(&mut engine, vec![change.clone()]);
        drop(engine);
        the_disk_says_no(&env);
        let mut engine = env.open();
        for _ in 0..2 {
            the_disk_says_no(&env);
            let undo = engine.undo_change(1, 1, UndoOptions::default());
            assert!(matches!(undo, Err(UndoError::NotOnDisk(_))), "{undo:?}");
            assert_eq!(env.fake.snapshot(), before, "{change:?}");
            assert_eq!(status(&engine), Status::Undoing);
        }
        deleted_for_good(&env, &mut engine);
        assert_eq!(status(&engine), Status::Undoing, "its copy is kept");
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert_eq!(undo.undone, vec![(1, 1)], "{undo:?}");
        drop(engine);
        env.fake.power_cut();
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

/// The undo of an open removal is refused by Windows: the step stays open, neither "done" nor asked about.
/// The next undo completes what is there of the key by then.
#[test]
fn an_open_step_whose_undo_fails_stays_open() {
    let env = with_key();
    env.fake
        .put_value(&app().child("Tail"), "y", RegValue::sz("two"));
    env.fake.registry_written();
    let before = env.fake.snapshot();
    let mut engine = env.open();
    the_disk_says_no(&env);
    run(&mut engine, vec![Change::DeleteKey { key: app() }]);
    let no = SysError::new(ErrorKind::AccessDenied, "access denied");
    env.fake.fail(Op::ImportKey, 0, no);
    let undo = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(undo, Err(UndoError::System(_))), "{undo:?}");
    assert_eq!(status(&engine), Status::Undoing);
    // A part of it is back, as after an import that was cut.
    env.fake.put_value(&app(), "top", RegValue::dword(1));
    env.fake
        .put_value(&app().child("Sub"), "x", RegValue::sz("one"));
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

/// A half removed key that is on the disk as it is.
fn half_removed(env: &Env) -> Engine<FakeSystem> {
    let mut engine = env.open();
    env.fake.fail_key_delete_partway();
    run(&mut engine, vec![Change::DeleteKey { key: app() }]);
    assert_eq!(status(&engine), Status::Failed { partial: true });
    env.fake.registry_written();
    engine
}

/// The undo of a half removed key completes it, and that doesn't reach the disk: a cut brings the half
/// back, which must not stand as "done", or a deletion for good would take its copy.
#[test]
fn a_half_removed_key_whose_undo_isnt_on_the_disk_stays_open() {
    for restarted in [false, true] {
        let env = with_key();
        env.fake
            .put_value(&app().child("Tail"), "y", RegValue::sz("two"));
        env.fake.registry_written();
        let before = env.fake.snapshot();
        let mut engine = half_removed(&env);
        if restarted {
            env.fake.crash_before(Op::FlushKey);
            undo_dying(engine);
            the_disk_says_no(&env);
            engine = env.open();
        } else {
            the_disk_says_no(&env);
            let undo = engine.undo_change(1, 1, UndoOptions::default());
            assert!(matches!(undo, Err(UndoError::NotOnDisk(_))), "{undo:?}");
        }
        assert_eq!(status(&engine), Status::Undoing);
        assert_eq!(env.fake.snapshot(), before);
        drop(engine);
        env.fake.power_cut();
        assert_ne!(env.fake.snapshot(), before, "the half is back");
        let (mut engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::Partial)]);
        deleted_for_good(&env, &mut engine);
        engine
            .undo_change(1, 1, UndoOptions::default())
            .expect("undone");
        assert_eq!(env.fake.snapshot(), before);
    }
}

/// 1 to 7, not on the disk, then 7 to 1 as a change of its own: the first is settled before the second is
/// made, or the second isn't made. Undoing both gives 1.
#[test]
fn an_open_change_is_settled_before_another_on_the_same_place() {
    for (what, settles) in [("value", true), ("value", false), ("key", false)] {
        let env = with_key();
        let before = env.fake.snapshot();
        let to = |n: u32| Change::SetValue {
            key: app(),
            name: "top".to_owned(),
            value: RegValue::dword(n),
        };
        let mut engine = env.open();
        the_disk_says_no(&env);
        run(&mut engine, vec![to(7)]);
        assert_eq!(status(&engine), Status::Pending);
        if !settles {
            the_disk_says_no(&env);
        }
        let second = match what {
            "key" => Change::DeleteKey { key: app() },
            _ => to(1),
        };
        let other = Change::SetValue {
            key: hkcu(r"Software\Other"),
            name: "v".to_owned(),
            value: RegValue::dword(1),
        };
        let report = run(&mut engine, vec![second, other]);
        if settles {
            assert_eq!(status(&engine), Status::Done);
            assert_eq!(report.done, vec![1, 2], "{report:?}");
        } else {
            assert_eq!(status(&engine), Status::Pending);
            assert_eq!(report.done, vec![2], "{report:?}");
            assert!(matches!(report.skipped[..], [(1, _)]), "{report:?}");
            assert_eq!(env.fake.value(&app(), "top"), Some(RegValue::dword(7)));
        }
        drop(engine);
        let (mut engine, recovery) = env.reopen();
        let found = match settles {
            true => vec![],
            false => vec![(1, 1, Found::Applied)],
        };
        assert_eq!(recovery.found, found);
        for batch in [2, 1] {
            let undo = engine.undo_batch(batch, UndoOptions::default());
            assert!(undo.failed.is_empty(), "{undo:?}");
        }
        assert_eq!(env.fake.snapshot(), before, "{what}, {settles}");
    }
}

/// A flush that fails is of its hive alone: all that was changed in it isn't done, and the rest is.
#[test]
fn a_hive_that_isnt_on_the_disk_leaves_the_others_done() {
    let env = with_key();
    let machine = hklm(r"SOFTWARE\Cut");
    env.fake.put_value(&machine, "v", RegValue::dword(1));
    env.fake.registry_written();
    let mut engine = env.open();
    let set = |key: &RegKey, name: &str| Change::SetValue {
        key: key.clone(),
        name: name.to_owned(),
        value: RegValue::dword(7),
    };
    the_disk_says_no(&env);
    let changes = vec![set(&app(), "a"), set(&machine, "b"), set(&app(), "c")];
    let report = run(&mut engine, changes);
    assert_eq!(report.done, vec![2], "{report:?}");
    let open: Vec<u32> = report.unknown.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(open, vec![1, 3]);
}

/// A key that isn't removed after all needs no saved copy, and no purge would find it.
#[test]
fn a_key_left_as_it_is_leaves_no_saved_copy() {
    let env = with_key();
    let other = hkcu(r"Software\Cut2");
    env.fake.put_value(&other, "v", RegValue::dword(1));
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::DeleteKey { key: other },
            Change::DeleteKey { key: app() },
        ],
    );
    // Another program writes in the second one after both copies were saved.
    let key = app();
    env.fake.after_op(Op::DeleteKey, 0, move |fake| {
        fake.put_value(&key, "top", RegValue::dword(9));
    });
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!((report.done.len(), report.skipped.len()), (1, 1));
    assert!(env.fake.key_exists(&app()));
    let saved = |seq: u32| env.dir().join(format!(r"holding\b1\{seq}.key.json"));
    assert!(saved(1).exists());
    assert!(!saved(2).exists(), "its copy is still held");
    env.fake.advance(Duration::from_secs(60));
    engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!(engine.stray_items(), vec![]);
}

/// One flush writes one hive: each that a batch wrote in is flushed, and once.
#[test]
fn each_hive_a_batch_wrote_in_is_put_on_the_disk_once() {
    let env = with_key();
    // Two hives of the computer's, beside the account's own.
    let machine = [hklm(r"SOFTWARE\Cut"), hklm(r"SYSTEM\Cut")];
    for key in &machine {
        env.fake.put_value(key, "v", RegValue::dword(1));
    }
    env.fake.registry_written();
    let mut engine = env.open();
    let mut changes = kinds();
    changes.retain(|c| !matches!(c, Change::DeleteKey { .. }));
    for key in &machine {
        for n in [2, 3] {
            changes.push(Change::SetValue {
                key: key.clone(),
                name: format!("v{n}"),
                value: RegValue::dword(n),
            });
        }
    }
    // Two changes to one value aren't for one batch.
    changes.remove(1);
    let count = changes.len();
    let report = run(&mut engine, changes);
    assert_eq!(report.done.len(), count, "{report:?}");
    let flushes = env
        .fake
        .ops()
        .iter()
        .filter(|o| **o == Op::FlushKey)
        .count();
    assert_eq!(flushes, 3);
    let made = env.fake.snapshot();
    drop(engine);
    env.fake.power_cut();
    assert_eq!(env.fake.snapshot(), made);
}

/// What an undo needs is on the disk before anything counts on it: the journal's lines, the new journal
/// of a rewrite before it takes the old one's place and after, and a key's saved copy before the key goes.
#[test]
fn what_an_undo_needs_is_put_on_the_disk() {
    let env = with_key();
    let mut engine = env.open();
    let (lines, copies) = (synced(Synced::Journal), synced(Synced::KeyCopy));
    env.fake.before_op(Op::DeleteKey, 0, move |_| {
        assert_eq!(synced(Synced::KeyCopy), copies + 1);
        assert!(synced(Synced::Journal) > lines);
    });
    let report = run(&mut engine, vec![Change::DeleteKey { key: app() }]);
    assert_eq!(report.done, [1]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    // The first one's copy keeps it in the journal until a deletion, and the newest would stay.
    let value = Change::SetValue {
        key: app(),
        name: "top".to_owned(),
        value: RegValue::dword(2),
    };
    run(&mut engine, vec![value.clone()]);
    let undo = engine.undo_batch(2, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    run(&mut engine, vec![value]);
    let (lines, new) = (synced(Synced::Journal), synced(Synced::NewJournal));
    assert_eq!(engine.compact().expect("compact"), 1);
    assert_eq!(synced(Synced::NewJournal), new + 1);
    assert_eq!(synced(Synced::Journal), lines + 1);
    // The undone removal stays as long as its saved copy: without its line nothing would say whose that is.
    let saved = env.dir().join(r"holding\b1\1.key.json");
    assert!(saved.exists() && engine.batch(1).is_some());
    env.fake.advance(Duration::from_secs(90 * 24 * 3600));
    engine.purge_batch(1).expect("deleted");
    engine.compact().expect("compact");
    assert!(!saved.exists() && engine.batch(1).is_none());
}

/// A file's move is in memory too until the journal's next flush: a cut takes it back, and the start
/// sees that. Behind a "done" nothing is taken back.
#[test]
fn a_move_no_line_was_written_after_is_taken_back() {
    for power in [true, false] {
        let env = Env::new();
        let file = p(r"D:\Junk\a.tmp");
        env.fake.put_file(&file, 5);
        env.fake.registry_written();
        let engine = env.open();
        let preview = engine.preview("Test", vec![Change::remove(file.clone())]);
        env.fake.crash_after(1);
        run_crashing(engine, &preview);
        assert!(!exists(&env, &file));
        if power {
            env.fake.power_cut();
            assert!(exists(&env, &file));
        }
        let (mut engine, recovery) = env.reopen();
        let found = if power {
            Found::NotApplied
        } else {
            Found::Applied
        };
        assert_eq!(recovery.found, vec![(1, 1, found)]);
        if !power {
            continue;
        }
        run(&mut engine, vec![Change::remove(file.clone())]);
        drop(engine);
        env.fake.power_cut();
        assert!(!exists(&env, &file), "back behind a \"done\"");
        assert_eq!(status(&env.open()), Status::Failed { partial: false });
    }
}

/// A removal that can't be put on the disk stays, and so does the rest of its set.
#[test]
fn a_set_with_a_removal_not_on_the_disk_stays_whole() {
    let env = with_key();
    let file = p(r"D:\Junk\a.tmp");
    env.fake.put_file(&file, 5);
    let mut engine = env.open();
    let changes = vec![
        Change::DeleteValue {
            key: app(),
            name: "top".to_owned(),
        },
        Change::remove(file.clone()),
    ];
    let preview = engine.preview("Test", changes).together(1, 2);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    let no = SysError::new(ErrorKind::Other, "the disk said no");
    env.fake.fail(Op::FlushKey, 0, no);
    let freed = engine.purge_batch(1).expect("purge");
    assert!(freed.purged.is_empty(), "{freed:?}");
    assert_eq!(freed.kept, vec![(1, 2)]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert!(exists(&env, &file));
}
