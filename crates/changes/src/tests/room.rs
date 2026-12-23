//! How many files the journal may tell of at once: a clean takes what fits, in the order given,
//! and says how many are left for the next one.

use super::*;
use crate::{Action, BatchKind, EngineError, Refusal, UndoOptions};
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 3600);

fn file(n: u32) -> PathBuf {
    p(&format!(r"D:\Junk\{n}.tmp"))
}

fn clean(n: u32) -> Change {
    Change::Clean {
        path: file(n),
        root: p(r"D:\Junk"),
    }
}

/// `n` files to clean, and an engine that has room for three.
fn three_fit(n: u32) -> (Env, Engine<FakeSystem>) {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    (1..=n).for_each(|n| env.fake.put_file(&file(n), 5));
    let mut engine = env.open();
    engine.most_files = 3;
    (env, engine)
}

fn applied(preview: &Preview) -> Vec<u32> {
    preview.to_apply().map(|i| i.seq).collect()
}

#[test]
fn what_doesnt_fit_waits_for_the_next_clean() {
    let (env, mut engine) = three_fit(5);
    let key = hkcu(r"Software\App");
    env.fake.put_value(&key, "v", crate::RegValue::dword(1));
    let mut changes: Vec<Change> = (1..=5).map(clean).collect();
    changes.push(Change::DeleteValue {
        key,
        name: "v".to_owned(),
    });
    let preview = engine.preview("Test", changes);
    // The first three files, and the entry, which isn't a file.
    assert_eq!(applied(&preview), vec![1, 2, 3, 6]);
    assert_eq!(preview.rest(), 2);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1, 2, 3, 6]);
    assert!(exists(&env, &file(4)) && exists(&env, &file(5)));
    // Full: nothing more until something was put back or freed.
    assert_eq!((engine.room(), engine.held_files()), (0, 3));
    let next = engine.preview("Test", vec![clean(4), clean(5)]);
    assert!(next.is_empty());
    assert_eq!(next.rest(), 2);
}

/// What was put back or freed makes room, of the newest batch too, and after a restart.
#[test]
fn what_is_put_back_or_freed_makes_room() {
    for freed in [false, true] {
        let (env, mut engine) = three_fit(3);
        run(&mut engine, (1..=3).map(clean).collect());
        assert_eq!(engine.room(), 0);
        if freed {
            env.fake.advance(DAY);
            let purged = engine.purge(BatchKind::Other, env.fake.now());
            assert_eq!(purged.expect("purge").purged.len(), 3);
        } else {
            let undo = engine.undo_batch(1, UndoOptions::default());
            assert!(undo.failed.is_empty(), "{:?}", undo.failed);
        }
        assert_eq!(engine.held_files(), 0);
        engine.compact().expect("compacts");
        assert_eq!(engine.room(), 3, "freed: {freed}");
        drop(engine);
        let mut engine = env.open();
        engine.most_files = 3;
        assert_eq!(engine.room(), 3, "freed: {freed}");
        // Its number isn't given again.
        env.fake.put_file(&file(9), 5);
        assert_eq!(run(&mut engine, vec![clean(9)]).batch, Some(2));
    }
}

/// A set goes whole or waits whole.
#[test]
fn a_set_that_doesnt_fit_whole_waits_whole() {
    let (_env, engine) = three_fit(5);
    let preview = engine
        .preview("Test", (1..=5).map(clean).collect())
        .together(1, 2)
        .together(3, 4);
    assert_eq!(applied(&preview), vec![1, 2]);
    assert_eq!(preview.rest(), 3);
    assert_eq!(preview.items()[2].action, Action::Refused(Refusal::NoRoom));
}

/// Another clean took the room since the preview: nothing starts, nothing is written.
#[test]
fn a_preview_made_when_there_was_more_room_isnt_run() {
    let (env, mut engine) = three_fit(4);
    let old = engine.preview("Test", vec![clean(3), clean(4)]);
    run(&mut engine, vec![clean(1), clean(2)]);
    let before = env.journal();
    let refused = engine.run(&old, &mut yes);
    assert!(matches!(refused, Err(EngineError::NoRoom)), "{refused:?}");
    assert_eq!(env.journal(), before);
    assert!(exists(&env, &file(3)) && exists(&env, &file(4)));
}

/// A clean put back leaves the journal at the next rewrite, without waiting for the end of the days
/// its files would have been kept: its empty folder in the holding area doesn't hold it.
#[test]
fn a_clean_put_back_leaves_the_journal_at_once() {
    let (env, mut engine) = three_fit(2);
    for n in [1, 2] {
        let batch = run(&mut engine, vec![clean(n)]).batch.expect("a batch");
        let undo = engine.undo_batch(batch, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    }
    let before = env.journal().len();
    assert!(engine.compact().expect("compacts") > 0);
    assert!(env.journal().len() < before);
    assert!(engine.batch(1).is_none());
}
