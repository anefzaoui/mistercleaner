//! What a page reads while the engine works: how many changes were dealt with, and of how many.

use super::*;
use crate::fake::Op;
use crate::system::ErrorKind;
use crate::{Exclusions, RunProgress, UndoOptions};
use std::sync::{Arc, Mutex};

/// More than the engine takes at once.
const FILES: usize = 300;
/// One goes before the clean gets to it: left, and counted all the same.
const LEFT: usize = 1;

fn files() -> (Env, Vec<Change>) {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let changes = (0..FILES).map(|i| {
        let path = p(&format!(r"D:\Junk\{i}.tmp"));
        env.fake.put_file(&path, 1);
        Change::Clean {
            path,
            root: p(r"D:\Junk"),
        }
    });
    let changes = changes.collect();
    (env, changes)
}

/// Notes the count right before the calls of `op` with these numbers.
fn seen(env: &Env, op: Op, calls: &[usize], progress: &Arc<RunProgress>) -> Seen {
    let seen = Seen::default();
    let mut before = 0;
    for &n in calls {
        let (progress, seen) = (progress.clone(), seen.clone());
        // A hook counts the calls since the one before it.
        env.fake.before_op(op, n - before, move |_| {
            seen.lock().expect("lock").push(progress.counted());
        });
        before = n + 1;
    }
    seen
}

type Seen = Arc<Mutex<Vec<(usize, usize)>>>;

fn list(seen: &Seen) -> Vec<(usize, usize)> {
    seen.lock().expect("lock").clone()
}

#[test]
fn each_piece_of_work_counts_its_changes_one_by_one() {
    let (env, changes) = files();
    let mut engine = env.open();

    let progress = RunProgress::new();
    assert_eq!(progress.counted(), (0, 0));
    let none = Exclusions::default();
    let preview = engine
        .preview_counted("Test", changes, none, &progress)
        .expect("not stopped");
    assert_eq!(progress.counted(), (FILES, FILES));

    let progress = RunProgress::new();
    let at = seen(&env, Op::Move, &[0, 1, 299], &progress);
    engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("runs");
    assert_eq!(list(&at), [(0, FILES), (1, FILES), (299, FILES)]);
    assert_eq!(progress.counted(), (FILES, FILES));

    let progress = RunProgress::new();
    let at = seen(&env, Op::Move, &[0, 1, 299], &progress);
    let undo = engine.undo_batch_counted(1, UndoOptions::default(), &progress);
    assert_eq!(undo.undone.len(), FILES);
    assert_eq!(list(&at), [(0, FILES), (1, FILES), (299, FILES)]);
    assert_eq!(progress.counted(), (FILES, FILES));
}

/// What is left counts as dealt with: the bar comes to its end.
#[test]
fn what_is_left_counts_too_and_a_deletion_counts_what_is_held() {
    let (env, changes) = files();
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    env.fake.take_away(&p(r"D:\Junk\7.tmp"));
    let progress = RunProgress::new();
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("runs");
    assert_eq!(report.done.len(), FILES - LEFT);
    assert_eq!(progress.counted(), (FILES, FILES));

    let progress = RunProgress::new();
    let held = FILES - LEFT;
    let at = seen(&env, Op::DeleteTree, &[0, 298], &progress);
    let freed = engine.purge_batch_counted(1, &progress).expect("deletes");
    assert_eq!(freed.purged.len(), held);
    assert_eq!(list(&at), [(0, held), (298, held)]);
    assert_eq!(progress.counted(), (held, held));
}

/// Half a preview would look like a whole one.
#[test]
fn a_stopped_preview_is_none() {
    let (env, changes) = files();
    let engine = env.open();
    let progress = RunProgress::new();
    progress.stop();
    let none = Exclusions::default();
    let preview = engine.preview_counted("Test", changes, none, &progress);
    assert!(preview.is_none());
    assert_eq!(progress.counted(), (0, FILES));
}

/// Stops the work right before the `n`th call of `op`.
fn stop_at(env: &Env, op: Op, n: usize, progress: &Arc<RunProgress>) {
    let progress = progress.clone();
    env.fake.before_op(op, n, move |_| progress.stop());
}

fn there(env: &Env, i: usize) -> bool {
    let info = env.fake.path_info(&p(&format!(r"D:\Junk\{i}.tmp")));
    info.expect("answers").is_some()
}

/// A stop ends the undo after the changes begun with it; the rest stands, and goes back later.
#[test]
fn a_stopped_undo_leaves_the_rest_as_it_stood() {
    let (env, changes) = files();
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    engine.run(&preview, &mut yes).expect("runs");
    let progress = RunProgress::new();
    stop_at(&env, Op::Move, 10, &progress);
    let undo = engine.undo_batch_counted(1, UndoOptions::default(), &progress);
    assert_eq!(undo.undone.len(), crate::CHUNK);
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    let left: Vec<(u64, u32)> = (1..=44).rev().map(|seq| (1, seq)).collect();
    assert_eq!(undo.not_begun, left);
    assert_eq!(progress.counted(), (crate::CHUNK, FILES));
    let back = |i: usize| there(&env, i);
    assert_eq!((0..FILES).filter(|i| back(*i)).count(), crate::CHUNK);

    // Also after a new start.
    drop(engine);
    let mut engine = env.open();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone, left);
    assert!((0..FILES).all(back));
}

/// The files of a set go back together, also when the stop comes among them and a chunk ends there.
#[test]
fn a_stopped_undo_never_ends_inside_a_set() {
    let (env, changes) = files();
    let mut engine = env.open();
    // Undone last first: the first chunk ends at 45, in the middle of this one.
    let preview = engine.preview("Test", changes).together(40, 50);
    engine.run(&preview, &mut yes).expect("runs");
    let progress = RunProgress::new();
    stop_at(&env, Op::Move, 10, &progress);
    let undo = engine.undo_batch_counted(1, UndoOptions::default(), &progress);
    let left: Vec<(u64, u32)> = (1..=39).rev().map(|seq| (1, seq)).collect();
    assert_eq!(undo.not_begun, left);
    assert_eq!(undo.undone.len(), FILES - left.len());
    assert_eq!(progress.counted(), (FILES - left.len(), FILES));
}

/// What a stopped deletion didn't begin is still held: it can be undone, or deleted later.
#[test]
fn a_stopped_deletion_keeps_the_rest_whole() {
    for again in [false, true] {
        let (env, changes) = files();
        let mut engine = env.open();
        // The chunk is longer by it: a set is never split.
        let preview = engine.preview("Test", changes).together(250, 260);
        engine.run(&preview, &mut yes).expect("runs");
        let progress = RunProgress::new();
        stop_at(&env, Op::DeleteTree, 10, &progress);
        let freed = engine.purge_batch_counted(1, &progress).expect("deletes");
        assert_eq!(freed.purged.len(), 260);
        let left: Vec<(u64, u32)> = (261..=300).map(|seq| (1, seq)).collect();
        assert_eq!(freed.not_begun, left);
        assert!(freed.kept.is_empty() && freed.failed.is_empty());
        assert_eq!(progress.counted(), (260, FILES));

        drop(engine);
        let mut engine = env.open();
        if again {
            let freed = engine.purge_batch(1).expect("deletes");
            assert_eq!(freed.purged, left);
            assert!(freed.not_begun.is_empty());
        } else {
            let undo = engine.undo_batch(1, UndoOptions::default());
            assert_eq!(undo.undone.len(), left.len());
            assert!(there(&env, 299));
        }
    }
}

/// Stopped before it began: nothing at all happens.
#[test]
fn work_stopped_before_it_begins_changes_nothing() {
    let (env, changes) = files();
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    engine.run(&preview, &mut yes).expect("runs");
    let progress = RunProgress::new();
    progress.stop();
    let undo = engine.undo_batch_counted(1, UndoOptions::default(), &progress);
    assert_eq!((undo.undone.len(), undo.not_begun.len()), (0, FILES));
    let freed = engine.purge_batch_counted(1, &progress).expect("deletes");
    assert_eq!((freed.purged.len(), freed.not_begun.len()), (0, FILES));
    assert_eq!(progress.counted(), (0, FILES));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone.len(), FILES);
}

/// Stopped among its changes, a clean says how far it came: the bar doesn't jump to its end.
#[test]
fn a_stopped_clean_counts_what_it_dealt_with() {
    let (env, changes) = files();
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let progress = RunProgress::new();
    stop_at(&env, Op::Move, 9, &progress);
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("runs");
    assert_eq!(report.outcome, crate::Outcome::Stopped);
    assert_eq!(report.done.len(), 10);
    assert_eq!(progress.counted(), (10, FILES));
}

/// A file whose deletion had begun can't be undone any more: a stop doesn't say it can.
#[test]
fn a_stopped_deletion_never_promises_what_was_half_deleted() {
    let (env, mut changes) = files();
    changes.truncate(2);
    let mut engine = env.open();
    run(&mut engine, changes);
    // The first one stays: a program has it open.
    let in_use = SysError::new(ErrorKind::InUse, "open in a program");
    env.fake.fail(Op::DeleteTree, 0, in_use);
    let progress = RunProgress::new();
    let freed = engine.purge_batch(1).expect("deletes");
    assert_eq!((freed.purged, freed.failed.len()), (vec![(1, 2)], 1));
    progress.stop();
    let freed = engine.purge_batch_counted(1, &progress).expect("deletes");
    assert!(freed.not_begun.is_empty(), "{:?}", freed.not_begun);
    assert_eq!(freed.failed.len(), 1);
    let undo = engine.undo_change(1, 1, UndoOptions::default());
    assert_eq!(undo, Err(crate::UndoError::Purged));
    let freed = engine.purge_batch(1).expect("deletes");
    assert_eq!(freed.purged, vec![(1, 1)]);
}
