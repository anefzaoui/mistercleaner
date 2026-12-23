//! What the Registry page took out (#20) can be put back until the person deletes it: no purge of
//! cleans takes it, however old it is, nor does a damaged journal.

use std::fs;
use std::time::Duration;

use super::*;
use crate::fake::Op;
use crate::journal::FILE;
use crate::{BatchKind, HOLDING, Outcome, RegTree, RegValue, UndoError, UndoOptions};

const PLACE: &str = r"D:\Users\me\AppData\Local\Temp";
const DAY: Duration = Duration::from_secs(24 * 3600);

fn config(env: &Env) -> Config {
    Config {
        side: Side::Person {
            places: vec![p(PLACE)],
            personal: Vec::new(),
        },
        ..env.config()
    }
}

fn open(env: &Env) -> Engine<FakeSystem> {
    Engine::open(env.fake.clone(), config(env))
        .expect("engine opens")
        .0
}

fn repaired(env: &Env) -> Engine<FakeSystem> {
    Engine::open_damaged(env.fake.clone(), config(env))
        .expect("engine opens")
        .0
}

/// All that is in the account's registry.
fn account(env: &Env) -> Option<RegTree> {
    env.fake.export(&hkcu("Software"))
}

fn run_key() -> RegKey {
    hkcu(r"Software\Microsoft\Windows\CurrentVersion\Run")
}

fn program() -> RegKey {
    hkcu(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PaperBoat")
}

/// A clean of one file (batch 1), then a value and a key the Registry page took out (batch 2). The
/// account's registry as it was before the second.
fn both(env: &Env) -> Option<RegTree> {
    env.fake.put_dir(&p(PLACE));
    let file = p(PLACE).join("a.tmp");
    env.fake.put_file(&file, 5);
    env.fake
        .put_value(&run_key(), "Paper Boat", RegValue::sz(r"C:\Boat\tray.exe"));
    env.fake
        .put_value(&program(), "DisplayName", RegValue::sz("Paper Boat"));
    let mut engine = open(env);
    let clean = Change::Clean {
        path: file,
        root: p(PLACE),
    };
    let clean = engine
        .preview("Clean", vec![clean])
        .made_by(BatchKind::Clean);
    assert_eq!(engine.run(&clean, &mut yes).expect("clean").batch, Some(1));
    let before = account(env);
    let changes = vec![
        Change::DeleteValue {
            key: run_key(),
            name: "Paper Boat".to_owned(),
        },
        Change::DeleteKey { key: program() },
    ];
    let fix = engine
        .preview("Registry", changes)
        .made_by(BatchKind::Registry);
    let report = engine.run(&fix, &mut yes).expect("fix");
    assert_eq!((report.batch, report.done), (Some(2), vec![1, 2]));
    before
}

/// Every clean's undo ended, as the app ends it after some days, and the journal rewritten.
fn cleans_end(engine: &mut Engine<FakeSystem>) -> Vec<(u64, u32)> {
    let now = engine.system().now();
    let purged = engine.purge(BatchKind::Clean, now).expect("purge").purged;
    engine.compact().expect("compact");
    purged
}

/// The saved copies of keys in the holding area of batch 2.
fn copies(env: &Env) -> usize {
    fs::read_dir(env.dir().join(HOLDING).join("b2")).map_or(0, Iterator::count)
}

/// Spoils the line at `at`, its end left.
fn spoil(env: &Env, at: impl Fn(&str) -> bool) {
    let path = env.dir().join(FILE);
    let all = fs::read(&path).expect("journal");
    let mut lines: Vec<Vec<u8>> = all
        .split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect();
    let line = lines
        .iter_mut()
        .find(|l| at(&String::from_utf8_lossy(l)))
        .expect("the line");
    let middle = line.len() / 2;
    line[middle] ^= 1;
    fs::write(&path, lines.concat()).expect("journal written");
}

#[test]
fn the_end_of_every_cleans_undo_leaves_the_registrys() {
    let env = Env::new();
    let before = both(&env);
    env.fake.advance(400 * DAY);
    let mut engine = open(&env);
    assert_eq!(cleans_end(&mut engine), vec![(1, 1)]);
    drop(engine);
    let mut engine = open(&env);
    let undo = engine.undo_batch(2, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(account(&env), before);
}

/// Damage in another batch's lines: the registry's undo goes on as before, also after the
/// cleans' undo ended.
#[test]
fn damage_beside_it_leaves_the_registrys_undo() {
    let env = Env::new();
    let before = both(&env);
    spoil(&env, |l| {
        l.contains("\"batch\":1") && l.contains("\"done\"")
    });
    env.fake.advance(400 * DAY);
    let mut engine = repaired(&env);
    cleans_end(&mut engine);
    let undo = engine.undo_batch(2, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(account(&env), before);
}

/// Its own first line lost, with what made it and whose it was: no purge of cleans takes it for
/// one, its saved copy stays, and it is still told of. (Whose it was isn't known, so it isn't put
/// back.)
#[test]
fn a_registry_batch_without_its_first_line_is_never_purged_as_a_clean() {
    let env = Env::new();
    both(&env);
    let copy = copies(&env);
    assert_eq!(copy, 1);
    spoil(&env, |l| {
        l.contains("\"t\":\"batch\"") && l.contains("\"batch\":2")
    });
    env.fake.advance(400 * DAY);
    let mut engine = repaired(&env);
    let purged = cleans_end(&mut engine);
    assert!(purged.iter().all(|(batch, _)| *batch != 2), "{purged:?}");
    assert_eq!(copies(&env), copy);
    assert_eq!(engine.batch(2).expect("told of").steps.len(), 2);
    assert_eq!(
        engine.undo_change(2, 1, UndoOptions::default()),
        Err(UndoError::OtherAccount)
    );
}

/// Two values of the account's to take out, and their batch's number once they are.
fn two_values(env: &Env) -> (Engine<FakeSystem>, Preview) {
    let names = ["First", "Second"];
    for name in names {
        env.fake.put_value(&run_key(), name, RegValue::sz("old"));
    }
    let engine = open(env);
    let changes = names.map(|name| Change::DeleteValue {
        key: run_key(),
        name: name.to_owned(),
    });
    let fix = engine
        .preview("Registry", changes.to_vec())
        .made_by(BatchKind::Registry);
    (engine, fix)
}

/// Another program writes the second value when the batch is under way: what it wrote is in no
/// undo, so it stays.
#[test]
#[ignore = "the engine doesn't look again right before it (#20)"]
fn a_value_written_while_its_batch_runs_stays() {
    let env = Env::new();
    let (mut engine, fix) = two_values(&env);
    env.fake.after_op(Op::DeleteValue, 0, |f| {
        f.put_value(&run_key(), "Second", RegValue::sz("new"));
    });
    let report = engine.run(&fix, &mut yes).expect("batch");
    assert_eq!(
        env.fake.value(&run_key(), "Second"),
        Some(RegValue::sz("new"))
    );
    assert_eq!((report.done, report.outcome), (vec![1], Outcome::Complete));
}

/// Another program takes the second value out itself: it isn't the batch's, so its undo doesn't
/// bring it back, and the batch isn't stopped by it.
#[test]
#[ignore = "the engine doesn't look again right before it (#20)"]
fn a_value_that_goes_while_its_batch_runs_isnt_put_back() {
    let env = Env::new();
    let (mut engine, fix) = two_values(&env);
    let other = env.fake.clone();
    env.fake.after_op(Op::DeleteValue, 0, move |_| {
        let mut other = other;
        other
            .reg_delete_value(&run_key(), "Second")
            .expect("removed by another program");
    });
    let report = engine.run(&fix, &mut yes).expect("batch");
    assert_eq!((report.done, report.outcome), (vec![1], Outcome::Complete));
    engine.undo_batch(1, UndoOptions::default());
    assert_eq!(env.fake.value(&run_key(), "Second"), None);
}

/// Another program writes the first value while the undo is at the second: it is never written
/// over.
#[test]
#[ignore = "the engine doesn't look again right before it (#20)"]
fn a_value_written_while_an_undo_runs_is_never_written_over() {
    let env = Env::new();
    let (mut engine, fix) = two_values(&env);
    engine.run(&fix, &mut yes).expect("batch");
    env.fake.after_op(Op::SetValue, 0, |f| {
        f.put_value(&run_key(), "First", RegValue::sz("new"));
    });
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(
        env.fake.value(&run_key(), "First"),
        Some(RegValue::sz("new"))
    );
    assert_eq!(undo.undone, vec![(1, 2)]);
    assert!(matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]));
}
