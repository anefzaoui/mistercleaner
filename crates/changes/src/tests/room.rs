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
