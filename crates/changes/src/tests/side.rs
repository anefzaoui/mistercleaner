//! The person's own engine: their files and registry, with their own rights, from a journal their
//! other programs can change.

use super::holding::forge;
use super::*;
use crate::fake::{Op, PLAIN_SDDL, SID};
use crate::{
    Action, BatchKind, EngineError, Outcome, PackageId, PackageKind, Refusal, RegValue, StartType,
    Status, UndoError, UndoOptions,
};
use std::time::Duration;

const OTHER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";

/// The account's cache folder, the one place the tests' engine may change.
const PLACE: &str = r"D:\Users\me\AppData\Local\Temp";

fn open(env: &Env) -> Result<Engine<FakeSystem>, EngineError> {
    let config = Config {
        side: Side::Person {
            places: vec![p(PLACE)],
        },
        ..env.config()
    };
    Engine::open(env.fake.clone(), config).map(|(engine, _)| engine)
}

fn theirs(env: &Env) -> Engine<FakeSystem> {
    open(env).unwrap_or_else(|e| panic!("{e}"))
}

/// A file in the account's cache folder, and its removal.
fn file(env: &Env, name: &str) -> (PathBuf, Change) {
    if !exists(env, &p(PLACE)) {
        env.fake.put_dir(&p(PLACE));
    }
    let path = p(PLACE).join(name);
    env.fake.put_file(&path, 5);
    let clean = Change::Clean {
        path: path.clone(),
        root: p(PLACE),
    };
    (path, clean)
}

fn value(key: RegKey) -> Change {
    Change::SetValue {
        key,
        name: "v".to_owned(),
        value: RegValue::dword(1),
    }
}

/// A journal any program of the account can write, read by a process with more rights than those
/// programs, would lend them its rights: it isn't opened, not even made.
#[test]
fn a_raised_process_never_opens_the_persons_journal() {
    let env = Env::new();
    env.fake.raise();
    assert!(matches!(open(&env), Err(EngineError::Raised)));
    assert!(!env.dir().join(crate::journal::FILE).exists());
    // The administrators' own is another matter.
    env.open();
}

#[test]
fn a_folder_other_people_can_write_isnt_used() {
    let env = Env::new();
    env.fake.make_insecure(&env.dir());
    assert!(matches!(open(&env), Err(EngineError::Insecure(_))));
}

/// Held, a file keeps its rights: nothing is set, so nothing has to be given back. And no restore
/// point is asked for: that needs an administrator.
#[test]
fn held_files_keep_their_rights_and_come_back_whole() {
    let env = Env::new();
    let (_, one) = file(&env, "1.tmp");
    let (path, two) = file(&env, "2.tmp");
    let before = env.fake.snapshot();
    let mut engine = theirs(&env);
    let report = run(&mut engine, vec![one, two]);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 2]);
    assert_eq!(report.restore_point, None);
    assert!(!exists(&env, &path));
    let held = engine.holding_dir().join("b1").join("2");
    assert_eq!(env.fake.security(&held).as_deref(), Some(PLAIN_SDDL));
    let batch = engine.batch(1).expect("batch");
    assert_eq!(batch.steps[&2].step.security, None);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
    let ops = env.fake.ops();
    assert!(!ops.contains(&Op::SetSecurity) && !ops.contains(&Op::RestorePoint));
}

/// Settled after a crash too, by its id, without touching its rights.
#[test]
fn a_crash_leaves_the_rights_alone() {
    let env = Env::new();
    let (path, clean) = file(&env, "1.tmp");
    let engine = theirs(&env);
    let preview = engine.preview("Test", vec![clean]);
    env.fake.crash_after(0);
    run_crashing(engine, &preview);
    env.fake.put_file(&path, 9);
    let engine = theirs(&env);
    let step = &engine.batch(1).expect("batch").steps[&1];
    assert_eq!((&step.status, step.unlocked), (&Status::Done, false));
    assert!(!env.fake.ops().contains(&Op::SetSecurity));
}
