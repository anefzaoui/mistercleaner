//! One clean deleted for good, by its number: its files, the copies of its keys and the old data of its
//! values go, and every other batch stays whole. Cut anywhere, each change can still be undone or is
//! gone, and the journal says which.

use super::*;
use crate::fake::Op;
use crate::journal::FILE;
use crate::system::ErrorKind;
use crate::{
    BatchKind, HOLDING, PurgeReport, RegValue, StartType, Status, Undo, UndoError, UndoOptions,
};
use std::fs;
use std::time::Duration;

const SECRET: &str = "opened yesterday";

fn file(n: u32) -> PathBuf {
    p(&format!(r"D:\Junk\{n}.tmp"))
}

fn key(n: u32) -> RegKey {
    hkcu(&format!(r"Software\Freed{n}"))
}

/// The four kinds of change that clean `n` makes.
fn changes(n: u32) -> Vec<Change> {
    vec![
        Change::remove(file(n)),
        Change::DeleteKey {
            key: key(n).child("Recent"),
        },
        Change::DeleteValue {
            key: key(n),
            name: "removed".to_owned(),
        },
        Change::SetValue {
            key: key(n),
            name: "set".to_owned(),
            value: RegValue::sz("after"),
        },
    ]
}

/// Cleans 1 to 3, kept, all of them on the disk; and how everything was before each.
fn three_cleans() -> (Env, Engine<FakeSystem>) {
    let env = Env::new();
    for n in 1..=3 {
        env.fake.put_file(&file(n), u64::from(n) * 100);
        let recent = key(n).child("Recent");
        env.fake
            .put_value(&recent, "1", RegValue::sz(&format!("{SECRET} {n}")));
        for name in ["removed", "set"] {
            let text = format!("{SECRET} {n}");
            env.fake.put_value(&key(n), name, RegValue::sz(&text));
        }
    }
    env.fake.registry_written();
    let mut engine = env.open();
    for n in 1..=3 {
        assert_eq!(run(&mut engine, changes(n)).done, vec![1, 2, 3, 4]);
    }
    (env, engine)
}

fn all_of(report: &PurgeReport, batch: u64) -> bool {
    report.purged == (1..=4).map(|seq| (batch, seq)).collect::<Vec<_>>()
        && report.kept.is_empty()
        && report.failed.is_empty()
}

/// Whether everything clean `n` changed is as it was before.
fn is_back(env: &Env, n: u32) -> bool {
    let text = Some(RegValue::sz(&format!("{SECRET} {n}")));
    exists(env, &file(n))
        && env.fake.value(&key(n).child("Recent"), "1") == text
        && env.fake.value(&key(n), "removed") == text
        && env.fake.value(&key(n), "set") == text
}

/// Whether change `seq` of clean `n` stands as made.
fn gone(env: &Env, n: u32, seq: u32) -> bool {
    match seq {
        1 => !exists(env, &file(n)),
        2 => !env.fake.key_exists(&key(n).child("Recent")),
        3 => env.fake.value(&key(n), "removed").is_none(),
        _ => env.fake.value(&key(n), "set") == Some(RegValue::sz("after")),
    }
}

fn is_gone(env: &Env, n: u32) -> bool {
    (1..=4).all(|seq| gone(env, n, seq))
}

fn undo(engine: &mut Engine<FakeSystem>, batch: u64) {
    let undo = engine.undo_batch(batch, UndoOptions::default());
    assert_eq!((undo.undone.len(), undo.failed), (4, vec![]));
}

/// How often the journal's file holds what clean `n` took out of the registry's values.
fn told(env: &Env, n: u32) -> usize {
    let secret: String = format!("{SECRET} {n}")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .map(|b| format!("{b:02x}"))
        .collect();
    let text = fs::read_to_string(env.dir().join(FILE)).expect("journal");
    text.matches(&secret).count()
}

#[test]
fn one_clean_is_deleted_for_good_and_the_others_stay() {
    let (env, mut engine) = three_cleans();
    let report = engine.purge_batch(2).expect("freed");
    assert!(all_of(&report, 2), "{report:?}");
    assert_eq!(report.bytes, 200);
    assert!(!env.dir().join(HOLDING).join("b2").exists());
    // Not even the journal knows it any more: what its values held was only there.
    assert!(engine.batch(2).is_none() && !report.still_told);
    for seq in 1..=4 {
        let undone = engine.undo_change(2, seq, UndoOptions { force: true });
        assert_eq!(undone, Err(UndoError::NoSuchChange), "{seq}");
    }
    assert!(is_gone(&env, 2));
    // Freed twice: nothing more to do.
    assert!(engine.purge_batch(2).expect("freed").purged.is_empty());
    for n in [1, 3] {
        undo(&mut engine, u64::from(n));
        assert!(is_back(&env, n), "{n}");
    }
}

#[test]
fn a_clean_the_journal_doesnt_know_frees_nothing() {
    let (env, mut engine) = three_cleans();
    let before = fs::read(env.dir().join(FILE)).expect("journal");
    let report = engine.purge_batch(9).expect("nothing");
    assert!(report.purged.is_empty() && report.kept.is_empty() && report.failed.is_empty());
    assert_eq!(fs::read(env.dir().join(FILE)).expect("journal"), before);
}

/// What a value held is only in the journal: it is rewritten without it, of the newest clean too.
#[test]
fn the_old_data_of_freed_values_leaves_the_journal() {
    for freed in [2, 3] {
        let (env, mut engine) = three_cleans();
        assert!(told(&env, freed) >= 2);
        let report = engine.purge_batch(u64::from(freed)).expect("freed");
        assert!(!report.still_told);
        assert_eq!(told(&env, freed), 0, "clean {freed}");
        drop(engine);
        let mut engine = env.open();
        for n in (1..=3).filter(|n| *n != freed) {
            assert!(told(&env, n) >= 2, "clean {n}");
            undo(&mut engine, u64::from(n));
            assert!(is_back(&env, n), "{n}");
        }
    }
}

/// The time that ends all kept cleans ends their values too.
#[test]
fn values_go_with_their_clean_when_its_days_are_over() {
    let (env, mut engine) = three_cleans();
    env.fake.advance(Duration::from_secs(1));
    let report = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purged");
    assert_eq!(report.purged.len(), 12, "{report:?}");
    for n in 1..=3 {
        assert_eq!(told(&env, n), 0, "clean {n}");
    }
}

/// Windows may still have the removal only in memory: it is put on the disk before what could bring
/// it back goes. Else a power cut brings back what was "deleted for good".
/// (Values alone: a clean with a key in it puts all of its changes on the disk itself.)
#[test]
fn what_is_freed_doesnt_come_back_after_a_power_cut() {
    let env = Env::new();
    for name in ["removed", "set"] {
        env.fake.put_value(&key(1), name, RegValue::sz(SECRET));
    }
    env.fake.registry_written();
    let mut engine = env.open();
    assert_eq!(run(&mut engine, changes(1).split_off(2)).done, vec![1, 2]);
    let report = engine.purge_batch(1).expect("freed");
    assert_eq!(report.purged, vec![(1, 1), (1, 2)]);
    drop(engine);
    env.fake.power_cut();
    env.open();
    assert_eq!(env.fake.value(&key(1), "removed"), None);
    assert_eq!(env.fake.value(&key(1), "set"), Some(RegValue::sz("after")));
}

/// Of what can't be deleted for good (a service has nothing held), the report says so: its clean stays
/// in the journal, and with it what the values beside it held.
#[test]
fn what_cant_be_freed_is_said_and_can_still_be_undone() {
    let env = Env::new();
    env.fake.put_service("Svc", StartType::Automatic);
    env.fake
        .put_value(&key(1), "set", RegValue::sz(&format!("{SECRET} 1")));
    let mut engine = env.open();
    let service = Change::ServiceStart {
        service: "Svc".to_owned(),
        start: StartType::Disabled,
    };
    run(&mut engine, vec![service, changes(1).remove(3)]);
    let report = engine.purge_batch(1).expect("freed");
    assert_eq!((report.purged, report.kept), (vec![(1, 2)], vec![(1, 1)]));
    assert!(report.still_told);
    assert_eq!(engine.undo_change(1, 1, UndoOptions::default()), Ok(()));
    // The last thing left is settled: a rewrite takes all of it.
    assert!(told(&env, 1) > 0);
    engine.compact().expect("rewritten");
    assert_eq!(told(&env, 1), 0);
}

/// The undo of a clean's entries ends with that of its files, and the preview says so.
#[test]
fn the_preview_of_a_clean_promises_no_undo_for_ever() {
    let (_env, engine) = three_cleans();
    let set = changes(4).split_off(3);
    let undo = |kind| {
        let preview = engine.preview("Test", set.clone()).made_by(kind);
        preview.items()[0].undo.clone()
    };
    assert_eq!(undo(BatchKind::Clean), Undo::UntilPurged);
    assert_eq!(undo(BatchKind::Tweak), Undo::Exact);
}

/// The files of one database, held as one set; `status` of each after its deletion was cut.
fn a_set() -> (Env, Engine<FakeSystem>) {
    let env = Env::new();
    // A clean asks for its item's folder too.
    env.fake.put_dir(&p(r"D:\Junk"));
    let mut files = Vec::new();
    for n in 1..=4 {
        env.fake.put_file(&file(n), 1);
        // A set is of files to clean.
        files.push(Change::Clean {
            path: file(n),
            root: file(n).parent().expect("a folder").to_owned(),
        });
    }
    let mut engine = env.open();
    let preview = engine.preview("Test", files).together(2, 4);
    engine.run(&preview, &mut yes).expect("batch runs");
    (env, engine)
}

/// Half a database is worth nothing: once a part of it is to go, all of it goes at the next start.
#[test]
fn a_set_is_freed_whole_or_not_at_all_wherever_it_is_cut() {
    let written = |lines: usize| {
        let (env, mut engine) = a_set();
        let before = fs::read(env.dir().join(FILE)).expect("journal").len();
        env.fake.crash_before(Op::DeleteTree);
        assert!(catch_unwind(AssertUnwindSafe(|| engine.purge_batch(1))).is_err());
        drop(engine);
        let journal = fs::read(env.dir().join(FILE)).expect("journal");
        let ends = (before..=journal.len()).filter(|i| journal[*i - 1] == b'\n');
        let ends: Vec<usize> = ends.collect();
        assert_eq!(ends.len(), 5, "four lines");
        fs::write(env.dir().join(FILE), &journal[..ends[lines]]).expect("cut");
        env
    };
    for lines in 0..=4 {
        let env = written(lines);
        let (mut engine, _) = env.reopen();
        let undone: Vec<bool> = (1..=4)
            .map(|seq| engine.undo_change(1, seq, UndoOptions::default()).is_ok())
            .collect();
        let set = lines < 2;
        assert_eq!(undone, [lines < 1, set, set, set], "{lines} lines");
        for (n, back) in (1..).zip(undone) {
            assert_eq!(exists(&env, &file(n)), back, "{n}, {lines} lines");
        }
    }
}

/// After damage nothing is deleted, whichever line it hit: what is left of a set that was being deleted
/// stays held, at that start and at the next.
#[test]
fn damage_in_the_middle_of_a_sets_deletion_deletes_no_more() {
    let half = || {
        let (env, mut engine) = a_set();
        env.fake.crash_after(1);
        assert!(catch_unwind(AssertUnwindSafe(|| engine.purge_batch(1))).is_err());
        drop(engine);
        let held = [2, 3, 4].map(|n| env.dir().join(HOLDING).join("b1").join(format!("{n}")));
        assert_eq!(held.clone().map(|f| exists(&env, &f)), [false, true, true]);
        (env, held)
    };
    let count = {
        let (env, _) = half();
        let journal = fs::read(env.dir().join(FILE)).expect("journal");
        journal.iter().filter(|b| **b == b'\n').count()
    };
    for hurt in 0..count {
        let (env, held) = half();
        let path = env.dir().join(FILE);
        let journal = fs::read(&path).expect("journal");
        let mut lines: Vec<Vec<u8>> = journal
            .split_inclusive(|b| *b == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        let middle = lines[hurt].len() / 2;
        lines[hurt][middle] ^= 1;
        fs::write(&path, lines.concat()).expect("damaged");
        drop(Engine::open_damaged(env.fake.clone(), env.config()).expect("opens"));
        let left = || held.clone().map(|f| exists(&env, &f));
        assert_eq!(left(), [false, true, true], "line {hurt}, at once");
        drop(env.reopen());
        assert_eq!(
            left(),
            [false, true, true],
            "line {hurt}, at the next start"
        );
    }
}

/// One of a set that isn't settled keeps the others.
#[test]
fn a_set_with_something_unsettled_is_kept_whole() {
    let (env, mut engine) = a_set();
    let place = file(3);
    env.fake.put_file(&place, 7);
    let undone = engine.undo_change(1, 3, UndoOptions::default());
    assert!(undone.is_err());
    env.fake.crash_before(Op::Move);
    env.fake.take_away(&place);
    let died = catch_unwind(AssertUnwindSafe(|| {
        engine.undo_change(1, 3, UndoOptions::default())
    }));
    assert!(died.is_err());
    let report = engine.purge_batch(1).expect("freed");
    assert_eq!(report.purged, vec![(1, 1)]);
    let mut kept = report.kept;
    kept.sort_unstable();
    assert_eq!(kept, vec![(1, 2), (1, 3), (1, 4)]);
}

#[test]
fn what_cant_reach_the_disk_isnt_freed_and_can_be_undone() {
    let (env, mut engine) = three_cleans();
    // Once for the removed key, once for the key of both values.
    for _ in 0..2 {
        let no = SysError::new(ErrorKind::Other, "the disk said no");
        env.fake.fail(Op::FlushKey, 0, no);
    }
    let report = engine.purge_batch(2).expect("freed");
    assert_eq!(report.purged, vec![(2, 1)]);
    let failed: Vec<u32> = report.failed.iter().map(|(_, seq, _)| *seq).collect();
    assert_eq!(failed, vec![2, 3, 4]);
    for seq in 2..=4 {
        let undone = engine.undo_change(2, seq, UndoOptions::default());
        assert_eq!(undone, Ok(()), "{seq}");
    }
    // The next try takes the rest.
    let report = engine.purge_batch(3).expect("freed");
    assert!(all_of(&report, 3), "{report:?}");
}

/// After a cut: what can be undone is whole, what can't is gone from everywhere, the journal tells
/// which, and the cleans beside it are untouched.
fn check(env: &Env, what: &str) -> usize {
    let (mut engine, recovery) = env.reopen();
    assert!(recovery.interrupted.is_empty(), "{what}");
    // Rewritten without it: all of it was deleted.
    let told = engine
        .batch(2)
        .map(|b| b.steps.values().map(|s| s.status.clone()));
    let status = told.map_or(vec![Status::Purged; 4], |s| s.collect::<Vec<_>>());
    assert_eq!(status.len(), 4, "{what}");
    let mut freed = 0;
    for (i, status) in status.iter().enumerate() {
        let seq = i as u32 + 1;
        let undone = engine.undo_change(2, seq, UndoOptions::default());
        match status {
            Status::Done => assert_eq!(undone, Ok(()), "{what}, {seq}"),
            Status::Purged => {
                assert!(
                    matches!(undone, Err(UndoError::Purged | UndoError::NoSuchChange)),
                    "{what}, {seq}: {undone:?}"
                );
                assert!(gone(env, 2, seq), "{what}, {seq}");
                freed += 1;
            }
            other => panic!("{what}, {seq}: {other:?}"),
        }
    }
    match freed {
        0 => assert!(is_back(env, 2), "{what}"),
        4 => {
            let held = env.dir().join(HOLDING).join("b2");
            assert!(!exists(env, &held.join("1")), "{what}");
            assert!(!held.join("2.key.json").exists(), "{what}");
        }
        _ => {}
    }
    for n in [1, 3] {
        undo(&mut engine, u64::from(n));
        assert!(is_back(env, n), "{what}, clean {n}");
    }
    freed
}

#[test]
fn every_cut_of_a_deletion_for_good_is_told_right() {
    for power in [false, true] {
        // After each call to the system, and before the first.
        let mut cuts = 0;
        for calls in 0.. {
            let (env, mut engine) = three_cleans();
            env.fake.crash_after(calls);
            let died = catch_unwind(AssertUnwindSafe(|| {
                engine.purge_batch(2).expect("freed");
            }))
            .is_err();
            drop(engine);
            if !died {
                break;
            }
            if power {
                env.fake.power_cut();
            }
            check(&env, &format!("call {calls}, power {power}"));
            cuts += 1;
        }
        assert!(cuts >= 3, "{cuts}");

        // In the one write that says what will be deleted: nothing is yet, and what a line of it that
        // arrived says is done at the next start.
        let (env, mut engine) = three_cleans();
        let before = fs::read(env.dir().join(FILE)).expect("journal").len();
        env.fake.crash_before(Op::DeleteTree);
        let died = catch_unwind(AssertUnwindSafe(|| engine.purge_batch(2))).is_err();
        assert!(died);
        drop(engine);
        let written = fs::read(env.dir().join(FILE)).expect("journal");
        let ends: Vec<usize> = (before..=written.len())
            .filter(|i| *i == before || written[*i - 1] == b'\n')
            .collect();
        assert_eq!(ends.len(), 5, "four lines");
        for (lines, end) in ends.iter().enumerate() {
            for half in [0, 20] {
                let (env, mut engine) = three_cleans();
                env.fake.crash_before(Op::DeleteTree);
                let died = catch_unwind(AssertUnwindSafe(|| engine.purge_batch(2))).is_err();
                assert!(died);
                drop(engine);
                let cut = (end + half).min(written.len());
                let journal = fs::read(env.dir().join(FILE)).expect("journal");
                fs::write(env.dir().join(FILE), &journal[..cut]).expect("cut");
                if power {
                    env.fake.power_cut();
                }
                let what = format!("{lines} lines and {half} bytes, power {power}");
                assert_eq!(check(&env, &what), lines, "{what}");
            }
        }
    }
}
