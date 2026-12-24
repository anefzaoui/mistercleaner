//! Every point between two steps where a program can be cut: a loop cleans, undoes, clears and
//! rewrites; it is cut after each call to the system, with each part of what it wrote before the next
//! one (saved copies, journal lines, half a line). What every start must find then is checked as the
//! test machines check it after a real cut (`crates/app/src/win32/changes/tests/vm/power.rs`).

use super::*;
use crate::journal::FILE;
use crate::{BatchKind, HOLDING, RegTree, RegValue, StartType, Status, UndoError, UndoOptions};
use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, SystemTime};

const ITEMS: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Files,
    Emptied,
    Keys,
    /// Services and scheduled tasks.
    Switches,
}

fn file(i: u32) -> PathBuf {
    p(&format!(r"D:\Junk\{i}.tmp"))
}

fn key(i: u32) -> RegKey {
    hkcu(&format!(r"Software\Cuts\k{i}"))
}

fn world(kind: Kind) -> (Env, Vec<Change>) {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    env.fake.put_service("Boat", StartType::Automatic);
    env.fake.alter_service("Boat", |s| s.running = true);
    env.fake.put_service("Oar", StartType::Manual);
    env.fake.put_service("Sail", StartType::AutomaticDelayed);
    for (task, on) in TASKS {
        env.fake.put_task(task, on);
    }
    let mut changes = Vec::new();
    if kind == Kind::Switches {
        let start = |service: &str, start| Change::ServiceStart {
            service: service.to_owned(),
            start,
        };
        changes.extend([
            Change::ServiceRun {
                service: "Boat".to_owned(),
                run: false,
            },
            start("Boat", StartType::Disabled),
            start("Oar", StartType::AutomaticDelayed),
            start("Sail", StartType::Manual),
        ]);
        changes.extend(TASKS[..2].iter().map(|&(task, on)| Change::Task {
            task: task.to_owned(),
            enabled: !on,
        }));
        changes.push(Change::DeleteTask {
            task: TASKS[2].0.to_owned(),
        });
        env.fake.registry_written();
        return (env, changes);
    }
    for i in 1..=ITEMS {
        env.fake.put_file(&file(i), u64::from(i));
        let text = RegValue::sz(&i.to_string());
        env.fake.put_value(&key(i), "number", text.clone());
        env.fake.put_value(&key(i).child("Sub"), "text", text);
        changes.push(match kind {
            Kind::Files => Change::Clean {
                path: file(i),
                root: p(r"D:\Junk"),
            },
            Kind::Emptied => Change::Truncate {
                path: file(i),
                root: None,
            },
            Kind::Keys => Change::DeleteKey { key: key(i) },
            Kind::Switches => unreachable!("made above"),
        });
    }
    if kind == Kind::Keys {
        env.fake.put_value(&key(9), "set", RegValue::sz("before"));
        env.fake
            .put_value(&key(9), "removed", RegValue::sz("before"));
        changes.push(Change::SetValue {
            key: key(9),
            name: "set".to_owned(),
            value: RegValue::sz("after"),
        });
        changes.push(Change::DeleteValue {
            key: key(9),
            name: "removed".to_owned(),
        });
    }
    env.fake.registry_written();
    (env, changes)
}

const TASKS: [(&str, bool); 3] = [
    (r"\Paper\On", true),
    (r"\Paper\Off", false),
    (r"\Gone", true),
];

/// The files, the keys, and the services and tasks as they are now.
type Now = (Vec<Option<u64>>, Vec<Option<RegTree>>, Vec<String>);

fn now(env: &Env) -> Now {
    let size = |i| {
        let info = env.fake.path_info(&file(i)).expect("path reads");
        info.map(|f| f.size)
    };
    let tree = |i| env.fake.reg_export_key(&key(i)).expect("key reads");
    (
        (1..=ITEMS).map(size).collect(),
        (1..=ITEMS).chain([9]).map(tree).collect(),
        switches(env),
    )
}

fn switches(env: &Env) -> Vec<String> {
    let starts = ["Boat", "Oar", "Sail"].map(|s| format!("{s}: {:?}", env.fake.service(s)));
    let tasks =
        TASKS.map(|(t, _)| format!("{:?}", System::task(&env.fake, t).expect("task reads")));
    // What else runs is Windows' to say when it starts again.
    let runs = format!("{:?}", env.fake.runs("Boat"));
    starts.into_iter().chain(tasks).chain([runs]).collect()
}

/// The steps of the loop, twice around: the second time a rewrite has a batch to drop.
const STEPS: usize = 8;

fn step(engine: &mut Engine<FakeSystem>, changes: &[Change], step: usize) {
    match step % 4 {
        0 => {
            let report = run(engine, changes.to_vec());
            assert_eq!(report.done.len(), changes.len(), "{report:?}");
        }
        1 => {
            let batch = engine.batches().last().expect("a batch").id;
            let undo = engine.undo_batch(batch, UndoOptions::default());
            assert!(undo.failed.is_empty(), "{undo:?}");
        }
        2 => {
            let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 36);
            let cleared = engine.purge(BatchKind::Other, later).expect("clears");
            assert!(cleared.purged.is_empty(), "{cleared:?}");
        }
        _ => {
            engine.compact().expect("rewrites");
        }
    }
}

/// The world after the loop was cut in `at` after `calls` more calls took effect; whether it was.
fn cut(kind: Kind, at: usize, calls: usize) -> (Env, bool) {
    let (env, changes) = world(kind);
    let mut engine = env.open();
    for before in 0..at {
        step(&mut engine, &changes, before);
    }
    if calls == 0 {
        return (env, true);
    }
    env.fake.crash_after(calls - 1);
    let died = catch_unwind(AssertUnwindSafe(|| step(&mut engine, &changes, at))).is_err();
    (env, died)
}

/// What the engine wrote itself: the journal, and the saved copies of keys by batch and number.
#[derive(Clone, Default)]
struct Written {
    journal: Vec<u8>,
    copies: BTreeMap<(u64, u32), Vec<u8>>,
}

fn copy_path(env: &Env, (batch, seq): (u64, u32), ending: &str) -> PathBuf {
    let folder = env.dir().join(HOLDING).join(format!("b{batch}"));
    folder.join(format!("{seq}.key.{ending}"))
}

fn written(env: &Env) -> Written {
    let mut found = Written {
        journal: fs::read(env.dir().join(FILE)).expect("journal"),
        ..Written::default()
    };
    for batch in 1..=9 {
        for seq in 1..=5 {
            if let Ok(bytes) = fs::read(copy_path(env, (batch, seq), "json")) {
                found.copies.insert((batch, seq), bytes);
            }
        }
    }
    found
}

/// What the start after the cut must find, as the test machines look at it.
fn check(env: &Env, before: &Now, what: &str) {
    let places = now(env);
    for (i, (is, was)) in places.0.iter().zip(&before.0).enumerate() {
        let held = (1..=9).any(|b| {
            let folder = env.dir().join(HOLDING).join(format!("b{b}"));
            exists(env, &folder.join((i + 1).to_string()))
        });
        assert!(is == was || held, "{what}: file {} is lost", i + 1);
    }
    let copies = written(env).copies;
    for (i, (is, was)) in places.1.iter().zip(&before.1).enumerate().take(3) {
        let saved = copies
            .values()
            .any(|c| serde_json::from_slice::<RegTree>(c).ok() == *was);
        assert!(is == was || saved, "{what}: key {} is lost", i + 1);
    }
    let (mut engine, recovery) =
        Engine::open(env.fake.clone(), env.config()).unwrap_or_else(|e| panic!("{what}: {e}"));
    let open: Vec<(u64, u32)> = engine
        .batches()
        .flat_map(|b| b.steps.values().map(move |s| (b.id, s)))
        .filter(|(_, s)| !matches!(s.status, Status::Undone | Status::Failed { partial: false }))
        .map(|(batch, s)| (batch, s.seq))
        .collect();
    for (batch, seq) in open.into_iter().rev() {
        let cut = recovery.found.iter().any(|f| (f.0, f.1) == (batch, seq));
        let undone = match engine.undo_change(batch, seq, UndoOptions::default()) {
            Err(UndoError::Drifted(_)) if cut => {
                engine.undo_change(batch, seq, UndoOptions { force: true })
            }
            r => r,
        };
        undone.unwrap_or_else(|e| panic!("{what}: change {seq} of batch {batch}: {e}"));
    }
    assert_eq!(now(env), *before, "{what}");
    // Copies saved before their lines are gone again, and nothing else may be left.
    assert_eq!(engine.stray_items(), vec![], "{what}");
    assert_eq!(engine.orphaned(), Vec::<u64>::new(), "{what}");
}

/// The ends of the lines from `from` on, and the middle of each.
fn ends(journal: &[u8], from: usize) -> Vec<usize> {
    let mut at = from;
    let mut found = Vec::new();
    for line in journal[from..].split_inclusive(|b| *b == b'\n') {
        found.extend([at + line.len() / 2, at + line.len()]);
        at += line.len();
    }
    found
}

/// Every cut of one kind of loop; the power too when `power`: the registry is then as Windows last put
/// it on the disk. How many cuts.
fn walk(kind: Kind, power: bool) -> usize {
    let before = now(&world(kind).0);
    let mut cuts = 0;
    let mut look = |env: &Env, what: String| {
        if power {
            env.fake.power_cut();
        }
        check(env, &before, &what);
        // The loop goes on, and the next look finds the same.
        let (mut engine, _) = env.reopen();
        let (_, changes) = world(kind);
        step(&mut engine, &changes, 0);
        step(&mut engine, &changes, 1);
        drop(engine);
        check(env, &before, &format!("{what}: the next look"));
        cuts += 1;
    };
    for at in 0..STEPS {
        for calls in 0.. {
            let what = format!("{kind:?}, power {power}, step {at}, call {calls}");
            let (env, cut_here) = cut(kind, at, calls);
            if !cut_here {
                break;
            }
            let this = written(&env);
            // What it writes by itself until its next call, or until the step is done.
            let next = written(&cut(kind, at, calls + 1).0);
            look(&env, what.clone());
            let new: Vec<_> = next
                .copies
                .iter()
                .filter(|(at, _)| !this.copies.contains_key(*at))
                .collect();
            if at % 4 == 0 && calls == 0 {
                // The folder of the batch is made before its first line.
                let env = cut(kind, at, calls).0;
                let folder = env.dir().join(HOLDING).join(format!("b{}", at / 4 + 1));
                fs::create_dir(folder).expect("a new folder");
                look(&env, format!("{what}, the folder only"));
            }
            // Copies first: some of them, and the next one half written.
            for whole in 0..new.len() {
                for half in [false, true] {
                    let env = cut(kind, at, calls).0;
                    for (at, bytes) in &new[..=whole] {
                        let path = copy_path(&env, **at, "json");
                        fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
                        fs::write(path, bytes).expect("copy");
                    }
                    if half && let Some((at, bytes)) = new.get(whole + 1) {
                        fs::write(copy_path(&env, **at, "tmp"), &bytes[..9]).expect("half");
                    }
                    look(&env, format!("{what}, {} copies, half {half}", whole + 1));
                }
            }
            // Copies that went again, one after the other.
            let gone: Vec<_> = this
                .copies
                .keys()
                .filter(|at| !next.copies.contains_key(*at))
                .collect();
            for n in 1..=gone.len() {
                let env = cut(kind, at, calls).0;
                for at in &gone[..n] {
                    fs::remove_file(copy_path(&env, **at, "json")).expect("goes");
                }
                look(&env, format!("{what}, {n} copies gone"));
            }
            if !next.journal.starts_with(&this.journal) {
                // A rewrite: the new journal lies beside the old one until it takes its name.
                let env = cut(kind, at, calls).0;
                let half = &next.journal[..next.journal.len() / 2];
                fs::write(env.dir().join("journal.jsonl.new"), half).expect("new one");
                look(&env, format!("{what}, half a new journal"));
                continue;
            }
            // The disk had room made for its last lines, but not yet what is in them: zeros, from the
            // end of any whole line on.
            let grown = next.journal.len();
            let whole = ends(&next.journal, this.journal.len());
            let whole = whole.chunks(2).map(|two| two[1]).filter(|e| *e < grown);
            for from in std::iter::once(this.journal.len()).chain(whole) {
                if from == grown {
                    continue;
                }
                let env = cut(kind, at, calls).0;
                for (at, bytes) in &new {
                    let path = copy_path(&env, **at, "json");
                    fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
                    fs::write(path, bytes).expect("copy");
                }
                let mut journal = next.journal[..from].to_vec();
                journal.resize(grown, 0);
                fs::write(env.dir().join(FILE), journal).expect("journal");
                let what = format!("{what}, zeros from {from}");
                look(&env, what);
            }
            // Then its lines, all copies saved.
            for end in ends(&next.journal, this.journal.len()) {
                let env = cut(kind, at, calls).0;
                for (at, bytes) in &new {
                    let path = copy_path(&env, **at, "json");
                    fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
                    fs::write(path, bytes).expect("copy");
                }
                fs::write(env.dir().join(FILE), &next.journal[..end]).expect("journal");
                look(&env, format!("{what}, journal to {end}"));
            }
        }
    }
    cuts
}

#[test]
fn every_cut_of_a_loop_over_files_is_told_right() {
    let cuts = walk(Kind::Files, false);
    println!("files: {cuts} cuts");
    assert!(cuts > 50, "{cuts}");
}

#[test]
fn every_cut_of_a_loop_that_empties_files_is_told_right() {
    let cuts = walk(Kind::Emptied, false);
    println!("emptied: {cuts} cuts");
    assert!(cuts > 50, "{cuts}");
}

#[test]
fn every_cut_of_a_loop_over_keys_is_told_right() {
    for power in [false, true] {
        let cuts = walk(Kind::Keys, power);
        println!("keys, power {power}: {cuts} cuts");
        assert!(cuts > 50, "{cuts}");
    }
}

#[test]
fn every_cut_of_a_loop_over_services_and_tasks_is_told_right() {
    for power in [false, true] {
        let cuts = walk(Kind::Switches, power);
        println!("services and tasks, power {power}: {cuts} cuts");
        assert!(cuts > 50, "{cuts}");
    }
}

/// A key half removed when it was cut comes back whole.
#[test]
fn a_cut_inside_a_removal_is_told_right() {
    for power in [false, true] {
        let (env, changes) = world(Kind::Keys);
        let before = now(&env);
        let mut engine = env.open();
        env.fake.crash_key_delete_partway();
        let died = catch_unwind(AssertUnwindSafe(|| step(&mut engine, &changes, 0))).is_err();
        assert!(died);
        drop(engine);
        if power {
            env.fake.power_cut();
        }
        check(&env, &before, "half removed");
    }
}

/// The look itself: what no cut explains stops it.
#[test]
fn a_leftover_no_cut_explains_is_noticed() {
    let looked = |damage: &dyn Fn(&Env)| {
        let (env, changes) = world(Kind::Keys);
        let before = now(&env);
        let mut engine = env.open();
        step(&mut engine, &changes, 0);
        step(&mut engine, &changes, 1);
        drop(engine);
        damage(&env);
        catch_unwind(AssertUnwindSafe(|| check(&env, &before, "damage"))).is_ok()
    };
    assert!(looked(&|_| {}));
    let bytes = |env: &Env| fs::read(copy_path(env, (1, 1), "json")).expect("a copy");
    // A copy no line tells of, in a batch that came to its end.
    assert!(!looked(&|env| fs::write(
        copy_path(env, (1, 9), "json"),
        bytes(env)
    )
    .expect("copy")));
    // A folder of a batch no line tells of.
    assert!(!looked(&|env| {
        let copy = copy_path(env, (7, 1), "json");
        fs::create_dir_all(copy.parent().expect("a folder")).expect("folder");
        fs::write(copy, bytes(env)).expect("copy");
    }));
    // A key that is gone behind its "undone".
    assert!(!looked(&|env| {
        env.fake.clone().reg_delete_key(&key(1)).expect("goes");
    }));
}
