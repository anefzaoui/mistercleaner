//! The folders kept open while a group of changes is checked and made ([`System::keep_folders`]):
//! when they are, when they aren't any more, and that nobody takes one away meanwhile.

use std::sync::{Arc, Mutex};

use super::*;
use crate::CHUNK;
use crate::fake::Op;
use crate::{Outcome, RunProgress, UndoOptions};

const JUNK: &str = r"D:\Junk";

/// A folder with this many files, on a system that keeps folders open.
fn with_files(n: usize) -> (Env, Vec<Change>) {
    let env = Env::new();
    env.fake.keep_open();
    env.fake.put_dir(&p(JUNK));
    let changes = (0..n)
        .map(|i| {
            let path = p(JUNK).join(format!("{i}.tmp"));
            env.fake.put_file(&path, 5);
            Change::Clean {
                path,
                root: p(JUNK),
            }
        })
        .collect();
    (env, changes)
}

/// How many whole paths `f` walked.
fn walks<T>(env: &Env, f: impl FnOnce() -> T) -> (T, usize) {
    let before = env.fake.kept().1;
    let r = f();
    (r, env.fake.kept().1 - before)
}

/// Each group walks to a folder once, however many files are in it, and starts anew: what a group
/// knew isn't used by the next.
#[test]
fn a_path_is_walked_once_for_a_group_of_files() {
    let (env, changes) = with_files(2 * CHUNK + 1);
    let mut engine = env.open();
    let (preview, n) = walks(&env, || engine.preview("Test", changes));
    assert_eq!((n, env.fake.kept().0), (3, 0), "the preview");
    let (report, n) = walks(&env, || engine.run(&preview, &mut yes).expect("runs"));
    assert_eq!(report.done.len(), 2 * CHUNK + 1);
    assert_eq!(n, 3, "the clean");
    assert_eq!(env.fake.kept().0, 0);
    let (undo, n) = walks(&env, || engine.undo_batch(1, UndoOptions::default()));
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(n, 3, "the undo");
    assert_eq!(env.fake.kept().0, 0);
}

/// Another program can't take the folder away between two files, in a clean or in an undo; before
/// and after it can.
#[test]
fn nobody_takes_the_folder_away_between_two_files() {
    let (env, changes) = with_files(2);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let taken = Arc::new(Mutex::new(Vec::new()));
    let try_it = |env: &Env| {
        let taken = taken.clone();
        env.fake.before_op(Op::Move, 1, move |f| {
            taken.lock().unwrap().push(f.take_away(&p(JUNK)));
        });
    };
    try_it(&env);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    try_it(&env);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(*taken.lock().unwrap(), vec![false, false]);
    assert!(env.fake.take_away(&p(JUNK)), "free afterwards");
}

/// The folders are closed before the registry is put on the disk and before anything is deleted
/// for good.
#[test]
fn nothing_is_kept_when_the_group_is_written_down_or_deleted() {
    let (env, mut changes) = with_files(2);
    let key = hkcu(r"Software\Gone");
    env.fake.ensure_key(&key);
    changes.push(Change::DeleteKey { key });
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).deleting_at_once();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for op in [Op::Move, Op::FlushKey, Op::DeleteTree] {
        let seen = seen.clone();
        env.fake.before_op(op, 0, move |f| {
            seen.lock().unwrap().push((op, f.kept().0 > 0));
        });
    }
    engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            (Op::Move, true),
            (Op::FlushKey, false),
            (Op::DeleteTree, false)
        ]
    );
    // The undo of a key's removal, the same.
    let (env, mut changes) = with_files(1);
    let key = hkcu(r"Software\Gone");
    env.fake.ensure_key(&key);
    changes.push(Change::DeleteKey { key });
    let mut engine = env.open();
    run(&mut engine, changes);
    let open = Arc::new(Mutex::new(None));
    let seen = open.clone();
    env.fake.before_op(Op::FlushKey, 0, move |f| {
        *seen.lock().unwrap() = Some(f.kept().0);
    });
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(*open.lock().unwrap(), Some(0));
}

/// Stopped, failed, or cut by a crash: nothing stays open.
#[test]
fn however_a_group_ends_nothing_stays_open() {
    let (env, changes) = with_files(3);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes.clone());
    let progress = RunProgress::new();
    let stop = progress.clone();
    env.fake.after_op(Op::Move, 0, move |_| stop.stop());
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("runs");
    assert_eq!((report.outcome, report.done), (Outcome::Stopped, vec![1]));
    assert_eq!(env.fake.kept().0, 0, "stopped");
    let (env, changes) = with_files(3);
    let engine = env.open();
    let preview = engine.preview("Test", changes);
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    assert_eq!(env.fake.kept().0, 0, "crashed");
}
