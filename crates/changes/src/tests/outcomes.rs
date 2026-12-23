//! What becomes of a change that can't be made as asked: a file left where it is and why, a held
//! item that couldn't be locked down, one a crash cut; and whose batch it was.

use super::*;
use crate::engine::CHUNK;
use crate::fake::{Op, PLAIN_SDDL, SID};
use crate::journal::{Found, JournalError, Record};
use crate::{
    BatchKind, EngineError, ErrorKind, Exclusions, HELD_SECURITY, Left, Outcome, RegValue,
    RunProgress, Status, UndoError, UndoOptions,
};
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 3600);
/// Another administrator of the same computer.
const OTHER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";

fn clean(path: &str) -> Change {
    Change::Clean {
        path: p(path),
        root: p(r"D:\Junk"),
    }
}

/// `n` files in `D:\Junk`: `1.tmp`, `2.tmp`, …
fn junk(env: &Env, n: u64) -> Vec<Change> {
    env.fake.put_dir(&p(r"D:\Junk"));
    (1..=n)
        .map(|i| {
            env.fake.put_file(&p(&format!(r"D:\Junk\{i}.tmp")), i);
            clean(&format!(r"D:\Junk\{i}.tmp"))
        })
        .collect()
}

fn delete_v(key: &RegKey) -> Change {
    Change::DeleteValue {
        key: key.clone(),
        name: "v".to_owned(),
    }
}

fn held(env: &Env, seq: u32) -> PathBuf {
    let holding = env.dir().join(crate::HOLDING);
    holding.join("b1").join(seq.to_string())
}

fn denied() -> SysError {
    SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5)
}

fn status(engine: &Engine<FakeSystem>, seq: u32) -> Status {
    engine.batch(1).expect("batch").steps[&seq].status.clone()
}

// ---- Left, and why ----

/// One file in use doesn't end a clean: it stays, the others go, and an undo brings those back.
#[test]
fn a_file_that_cant_go_is_left_and_the_batch_goes_on() {
    let env = Env::new();
    let files = junk(&env, 3);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let in_use = SysError::new(ErrorKind::InUse, "in use").with_code(32);
    env.fake.fail(Op::Move, 1, in_use);
    let report = run(&mut engine, files);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 3]);
    assert_eq!(report.left, vec![(2, Left::InUse)]);
    assert_eq!(report.skipped.len(), 1);
    assert!(exists(&env, &p(r"D:\Junk\2.tmp")) && !exists(&env, &held(&env, 2)));
    drop(engine);
    // The journal alone says it after a restart.
    let mut engine = env.open();
    assert_eq!(engine.batch(1).expect("batch").left, vec![(2, Left::InUse)]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// Each reason a page counts, from what really happens between the preview and the removal.
#[test]
fn every_file_left_says_why() {
    type Scene = fn(&FakeSystem);
    let scenes: [(&str, Scene, Left); 5] = [
        (
            "Windows says no",
            |f| f.fail(Op::Move, 0, denied()),
            Left::Denied,
        ),
        (
            "written since the preview",
            |f| f.touch(&p(r"D:\Junk\1.tmp"), 99),
            Left::Changed,
        ),
        (
            "gone since the preview",
            |f| assert!(f.take_away(&p(r"D:\Junk\1.tmp"))),
            Left::Gone,
        ),
        (
            "gone at the last moment",
            |f| f.before_op(Op::Move, 0, |f| assert!(f.take_away(&p(r"D:\Junk\1.tmp")))),
            Left::Gone,
        ),
        (
            "another file at the last moment",
            |f| {
                f.before_op(Op::Move, 0, |f| {
                    f.take_away(&p(r"D:\Junk\1.tmp"));
                    f.put_file(&p(r"D:\Junk\1.tmp"), 1);
                })
            },
            Left::Changed,
        ),
    ];
    for (what, scene, why) in scenes {
        let env = Env::new();
        let mut files = junk(&env, 1);
        env.fake.put_dir(&p(r"D:\Junk2"));
        env.fake.put_file(&p(r"D:\Junk2\last.tmp"), 7);
        files.push(Change::Clean {
            path: p(r"D:\Junk2\last.tmp"),
            root: p(r"D:\Junk2"),
        });
        let mut engine = env.open();
        let preview = engine.preview("Test", files);
        scene(&env.fake);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.outcome, Outcome::Complete, "{what}");
        assert_eq!(report.left, [(1, why)], "{what}");
        assert_eq!(report.done, vec![2], "{what}: the next one goes");
        assert!(!exists(&env, &held(&env, 1)), "{what}: nothing held");
    }
}

/// What the preview already knows won't go is counted by the same reasons as what is left later.
#[test]
fn what_the_preview_refuses_is_counted_by_the_same_reasons() {
    let env = Env::new();
    let mut files = junk(&env, 2);
    env.fake.put_file(&p(r"E:\Far\3.tmp"), 3);
    files.push(Change::Clean {
        path: p(r"E:\Far\3.tmp"),
        root: p(r"E:\Far"),
    });
    // Reached through a junction, then a file that isn't there.
    env.fake.put_file(&p(r"D:\Other\4.tmp"), 4);
    env.fake.junction(&p(r"D:\Junk\link"), &p(r"D:\Other"));
    files.extend([clean(r"D:\Junk\link\4.tmp"), clean(r"D:\Junk\5.tmp")]);
    let engine = env.open();
    let preview = engine.preview_excluding(
        "Test",
        files,
        Exclusions {
            paths: vec![p(r"D:\Junk\1.tmp")],
            keys: Vec::new(),
        },
    );
    let why: Vec<Option<Left>> = preview.items().iter().map(|i| i.left()).collect();
    assert_eq!(
        why,
        [
            Some(Left::Excluded),
            None,
            Some(Left::OtherDrive),
            Some(Left::Refused),
            Some(Left::Gone)
        ]
    );
}

/// Something in the way in the holding area itself: the next file would fail the same way.
#[test]
fn a_holding_area_that_takes_nothing_stops_the_clean() {
    for (error, what) in [
        (
            SysError::new(ErrorKind::AlreadyExists, "exists").with_code(183),
            "a name taken",
        ),
        (
            SysError::new(ErrorKind::Other, "disk full").with_code(112),
            "a full drive",
        ),
        (
            SysError::new(ErrorKind::Other, "disk full").with_code(39),
            "a full drive, said the other way",
        ),
        (
            SysError::new(ErrorKind::Other, "quota").with_code(1295),
            "the account's share of the drive used up",
        ),
    ] {
        let env = Env::new();
        let files = junk(&env, 3);
        let mut engine = env.open();
        env.fake.fail(Op::Move, 1, error);
        let report = run(&mut engine, files);
        assert!(
            matches!(report.outcome, Outcome::Halted { at: 2, .. }),
            "{what}: {:?}",
            report.outcome
        );
        assert_eq!(report.done, vec![1], "{what}");
        assert!(exists(&env, &p(r"D:\Junk\3.tmp")), "{what}");
    }
}

/// A folder to remove once empty that can't go, or isn't empty, is left the same way.
#[test]
fn a_folder_that_cant_go_is_left() {
    let env = Env::new();
    for d in ["full", "held", "free"] {
        env.fake.put_dir(&p(&format!(r"D:\Junk\{d}")));
    }
    env.fake.put_file(&p(r"D:\Junk\full\new.txt"), 1);
    let mut engine = env.open();
    env.fake
        .fail(Op::Move, 0, SysError::new(ErrorKind::InUse, "in use"));
    let report = run(
        &mut engine,
        ["full", "held", "free"]
            .map(|d| Change::remove_empty_folder(p(&format!(r"D:\Junk\{d}"))))
            .to_vec(),
    );
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.left, vec![(1, Left::NotEmpty), (2, Left::InUse)]);
    assert_eq!(report.done, vec![3]);
}

// ---- Whose batch ----

#[test]
fn a_batch_says_what_made_it_and_for_whom() {
    let env = Env::new();
    let files = junk(&env, 1);
    let mut engine = env.open();
    let preview = engine.preview("Test", files).made_by(BatchKind::Clean);
    engine.run(&preview, &mut yes).expect("batch runs");
    drop(engine);
    let engine = env.open();
    let batch = engine.batch(1).expect("batch");
    assert_eq!(batch.kind, BatchKind::Clean);
    assert_eq!(batch.account.as_deref(), Some(SID));
}

/// Freeing the space of a clean never ends the undo of a tweak, however old.
#[test]
fn a_purge_takes_only_the_batches_of_its_kind() {
    let env = Env::new();
    let key = hklm(r"SOFTWARE\Tweaked");
    env.fake.put_value(&key, "v", RegValue::dword(1));
    let before = env.fake.export(&key);
    let mut engine = env.open();
    let tweak = engine
        .preview("Tweak", vec![Change::DeleteKey { key: key.clone() }])
        .made_by(BatchKind::Tweak);
    engine.run(&tweak, &mut yes).expect("batch runs");
    let files = junk(&env, 1);
    let cleaned = engine.preview("Clean", files).made_by(BatchKind::Clean);
    engine.run(&cleaned, &mut yes).expect("batch runs");
    env.fake.advance(30 * DAY);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!(purge.purged, vec![(2, 1)]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.export(&key), before);
}

/// One administrator changes an entry of their own, another opens Mister Cleaner and undoes: `HKCU`
/// would be the wrong one now, so nothing is written, and nothing is said undone.
#[test]
fn an_undo_by_another_account_leaves_both_registries_alone() {
    let env = Env::new();
    let key = hkcu(r"Software\Recent");
    env.fake.put_value(&key, "v", RegValue::sz("mine"));
    let mut engine = env.open();
    run(&mut engine, vec![delete_v(&key)]);
    drop(engine);

    env.fake.run_as(OTHER);
    let mut engine = env.open();
    for force in [false, true] {
        let undo = engine.undo_batch(1, UndoOptions { force });
        assert_eq!(undo.failed, vec![(1, 1, UndoError::OtherAccount)]);
    }
    assert_eq!(status(&engine, 1), Status::Done);
    let theirs = RegKey::new(RegRoot::Users, &format!(r"{OTHER}\Software\Recent"));
    assert!(!env.fake.key_exists(&theirs));
    drop(engine);
    env.fake.run_as(SID);
    let undo = env.open().undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.value(&key, "v"), Some(RegValue::sz("mine")));
}

/// A crash cut a change of one account's entry, and another account starts next: looking there
/// would say what became of the wrong one. It is settled when its own account starts.
#[test]
fn a_cut_change_waits_for_its_own_account() {
    let env = Env::new();
    let key = hkcu(r"Software\Recent");
    env.fake.put_value(&key, "v", RegValue::sz("mine"));
    let engine = env.open();
    let preview = engine.preview("Test", vec![delete_v(&key)]);
    env.fake.crash_before(Op::DeleteValue);
    run_crashing(engine, &preview);
    env.fake.run_as(OTHER);
    let (engine, recovery) = env.reopen();
    assert!(recovery.found.is_empty(), "{recovery:?}");
    drop(engine);
    env.fake.run_as(SID);
    let (_engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::NotApplied)]);
}

// ---- Deleted at once, when the person chose that ----

/// Its files are gone for good when the batch ends, and no undo is offered for them. A registry
/// key's backup stays, so that key can come back.
#[test]
fn what_is_deleted_at_once_is_gone_when_the_batch_ends() {
    let env = Env::new();
    let mut changes = junk(&env, 2);
    let key = hklm(r"SOFTWARE\Traces");
    env.fake.put_value(&key, "v", RegValue::dword(1));
    let before = env.fake.export(&key);
    changes.push(Change::DeleteKey { key: key.clone() });
    let mut engine = env.open();
    env.fake.fail(Op::Move, 1, denied());
    let preview = engine.preview("Test", changes).deleting_at_once();
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!((report.done, report.deleted), (vec![1, 3], vec![1]));
    assert_eq!(report.left, vec![(2, Left::Denied)]);
    assert!(!exists(&env, &held(&env, 1)) && !exists(&env, &p(r"D:\Junk\1.tmp")));
    drop(engine);
    let mut engine = env.open();
    assert!(engine.batch(1).expect("batch").at_once);
    assert_eq!(status(&engine, 1), Status::Purged);
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert_eq!(undo.failed, vec![(1, 1, UndoError::Purged)]);
    assert_eq!(undo.undone, vec![(1, 3)]);
    assert_eq!(env.fake.export(&key), before);
}

/// A program that still has an emptied folder open makes a file in it once it is held: nobody was
/// shown that file, so neither a deletion at once, nor a purge, nor a start takes it along. The
/// folder is one for a person to look at, and comes back with the file.
#[test]
fn a_file_made_in_a_held_folder_is_never_deleted_with_it() {
    let folder = p(r"D:\Junk\empty");
    let new = p(r"D:\Junk\empty\new.txt");
    for way in ["at once", "purge", "start"] {
        let env = Env::new();
        env.fake.put_dir(&folder);
        let made = held(&env, 1).join("new.txt");
        let (at, inside) = (made.clone(), made.clone());
        let mut engine = env.open();
        let mut preview = engine
            .preview("Test", vec![Change::remove_empty_folder(folder.clone())])
            .made_by(BatchKind::Clean);
        if way != "purge" {
            preview = preview.deleting_at_once();
        }
        match way {
            "at once" => {
                // Whichever call the deletion is.
                env.fake
                    .before_op(Op::DeleteFolder, 0, move |f| f.put_file(&at, 1));
                env.fake
                    .before_op(Op::DeleteTree, 0, move |f| f.put_file(&inside, 1));
                let report = engine.run(&preview, &mut yes).expect("batch runs");
                assert_eq!((report.done, report.deleted), (vec![1], vec![]));
            }
            "purge" => {
                engine.run(&preview, &mut yes).expect("batch runs");
                env.fake.put_file(&made, 1);
                env.fake.advance(DAY);
                let purge = engine
                    .purge(BatchKind::Clean, env.fake.now())
                    .expect("purge");
                assert_eq!((purge.purged, purge.kept), (vec![], vec![(1, 1)]));
            }
            _ => {
                env.fake.before_op(Op::DeleteFolder, 0, |_| panic!("crash"));
                env.fake.before_op(Op::DeleteTree, 0, |_| panic!("crash"));
                run_crashing(engine, &preview);
                env.fake.put_file(&made, 1);
                let (reopened, recovery) = env.reopen();
                assert!(matches!(recovery.found[..], [(1, 1, Found::Unknown(_))]));
                engine = reopened;
            }
        }
        assert!(exists(&env, &made), "{way}");
        assert!(matches!(status(&engine, 1), Status::Unknown(_)), "{way}");
        let undo = engine.undo_batch(1, UndoOptions { force: true });
        assert!(undo.failed.is_empty(), "{way}: {:?}", undo.failed);
        assert!(exists(&env, &new), "{way}");
    }
}

/// A crash never leaves it unclear. Before the deletion was written down, the file is held and can
/// still come back: a start doesn't delete it. After, the deletion is finished.
#[test]
fn a_crash_while_deleting_at_once_leaves_a_file_held_or_gone() {
    // The move made, its outcome not written.
    let env = Env::new();
    let files = junk(&env, 1);
    let before = env.fake.snapshot();
    let engine = env.open();
    let preview = engine.preview("Test", files).deleting_at_once();
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
    assert!(exists(&env, &held(&env, 1)));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);

    // The deletion written down, not made.
    let env = Env::new();
    let files = junk(&env, 1);
    let engine = env.open();
    let preview = engine.preview("Test", files).deleting_at_once();
    env.fake.crash_before(Op::DeleteTree);
    run_crashing(engine, &preview);
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Purged)]);
    assert_eq!(status(&engine, 1), Status::Purged);
    assert!(!exists(&env, &held(&env, 1)));
}

/// Whether the system "crashed" as this preview ran.
fn crashes(mut engine: Engine<FakeSystem>, preview: &Preview) -> bool {
    catch_unwind(AssertUnwindSafe(|| engine.run(preview, &mut yes))).is_err()
}

/// Cut before or after any of its calls, so between any two of its journal's writes: each file is
/// at its place, held, or deleted, and deleted only when that was written down before the crash.
/// The next start finishes those and begins no other; what is held comes back.
#[test]
fn a_crash_between_any_two_steps_is_settled() {
    type Cut = Box<dyn Fn(&FakeSystem, usize)>;
    let before =
        |op: Op| -> Cut { Box::new(move |fake, n| fake.before_op(op, n, |_| panic!("crash"))) };
    let cuts: [(Cut, usize); 4] = [
        (Box::new(|fake, n| fake.crash_after(n)), 10),
        (before(Op::Move), 3),
        (before(Op::SetSecurity), 3),
        (before(Op::DeleteTree), 3),
    ];
    for (i, (cut, wanted)) in cuts.iter().enumerate() {
        let mut seen = 0;
        loop {
            let env = Env::new();
            let files = junk(&env, 3);
            let engine = env.open();
            let preview = engine.preview("Test", files).deleting_at_once();
            cut(&env.fake, seen);
            if !crashes(engine, &preview) {
                break;
            }
            let records = crate::journal::read(&env.dir().join(crate::journal::FILE));
            let confirmed: Vec<u32> = records
                .expect("journal")
                .iter()
                .filter_map(|r| match r {
                    Record::PurgeIntent { seq, .. } => Some(*seq),
                    _ => None,
                })
                .collect();
            let (mut engine, _) = env.reopen();
            for seq in 1..=3 {
                let here = exists(&env, &p(&format!(r"D:\Junk\{seq}.tmp")));
                let kept = exists(&env, &held(&env, seq));
                let gone = confirmed.contains(&seq);
                assert_eq!(
                    (here && kept, !here && !kept),
                    (false, gone),
                    "{i} {seen} {seq}"
                );
                if gone {
                    assert_eq!(status(&engine, seq), Status::Purged);
                }
            }
            engine.undo_batch(1, UndoOptions::default());
            for seq in 1..=3 {
                let here = exists(&env, &p(&format!(r"D:\Junk\{seq}.tmp")));
                assert_eq!(here, !confirmed.contains(&seq), "{i} {seen} {seq}");
            }
            seen += 1;
        }
        assert_eq!(seen, *wanted, "{i}");
    }
}

/// What a crash leaves for the start to finish is the chunk that was written down, nothing after.
#[test]
fn a_start_deletes_nothing_of_a_later_chunk() {
    let env = Env::new();
    let last = CHUNK as u32 + 1;
    let files = junk(&env, u64::from(last));
    let engine = env.open();
    let preview = engine.preview("Test", files).deleting_at_once();
    // The restore point, then a move, a lock and a deletion for each file of the first chunk.
    env.fake.crash_after(1 + 3 * CHUNK);
    run_crashing(engine, &preview);
    let (engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, last, Found::Applied)]);
    assert_eq!(status(&engine, CHUNK as u32), Status::Purged);
    assert!(exists(&env, &held(&env, last)));
}

/// A database and its journal, across the place where a chunk would end: nothing of it is deleted
/// before all of it is held, and nothing at all when one of it couldn't go.
#[test]
fn a_set_is_deleted_whole_or_not_at_all() {
    let (first, last) = (CHUNK as u32, CHUNK as u32 + 2);
    for fails in [false, true] {
        let env = Env::new();
        let files = junk(&env, u64::from(last));
        let mut engine = env.open();
        let preview = engine
            .preview("Test", files)
            .together(first, last)
            .deleting_at_once();
        if fails {
            env.fake.fail(Op::Move, CHUNK + 1, denied());
        } else {
            let set = [held(&env, first), held(&env, last)];
            env.fake.before_op(Op::DeleteTree, 0, move |fake| {
                for item in &set {
                    assert!(fake.path_info(item).expect("read").is_some());
                }
            });
        }
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.outcome, Outcome::Complete);
        if fails {
            // Nothing of it is held either: those that had moved are back at their places.
            let mut left = report.left;
            left.sort_unstable();
            assert_eq!(
                left,
                (first..=last)
                    .map(|seq| (seq, Left::Denied))
                    .collect::<Vec<_>>()
            );
            assert_eq!(report.done, (1..first).collect::<Vec<_>>());
            assert_eq!(report.deleted, (1..first).collect::<Vec<_>>());
            for seq in first..=last {
                assert!(!exists(&env, &held(&env, seq)));
                assert!(exists(&env, &p(&format!(r"D:\Junk\{seq}.tmp"))));
            }
        } else {
            assert_eq!(report.deleted, (1..=last).collect::<Vec<_>>());
        }
    }
}

/// Stopped while deleting at once: the chunks that were finished are gone, the one it was at is
/// held and can come back, the rest never moved.
#[test]
fn a_stop_keeps_the_chunk_it_came_in() {
    let env = Env::new();
    let (at, last) = (CHUNK as u32 + 2, CHUNK as u32 + 3);
    let files = junk(&env, u64::from(last));
    let mut engine = env.open();
    let preview = engine.preview("Test", files).deleting_at_once();
    let progress = RunProgress::new();
    let stop = progress.clone();
    env.fake
        .before_op(Op::Move, CHUNK + 1, move |_| stop.stop());
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Stopped);
    assert_eq!(report.done, (1..=at).collect::<Vec<_>>());
    assert_eq!(report.deleted, (1..=CHUNK as u32).collect::<Vec<_>>());
    assert!(exists(&env, &held(&env, at)) && !exists(&env, &held(&env, last)));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone, vec![(1, at), (1, at - 1)]);
    // Reopened, it is a batch that ended.
    drop(engine);
    let (_engine, recovery) = env.reopen();
    assert!(recovery.found.is_empty() && recovery.interrupted.is_empty());
}

/// A stop never leaves half a set.
#[test]
fn a_stop_waits_for_the_end_of_a_set() {
    let env = Env::new();
    let files = junk(&env, 4);
    let mut engine = env.open();
    let preview = engine.preview("Test", files).together(1, 3);
    let progress = RunProgress::new();
    let stop = progress.clone();
    env.fake.before_op(Op::Move, 0, move |_| stop.stop());
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Stopped);
    assert_eq!(report.done, vec![1, 2, 3]);
    assert!(exists(&env, &p(r"D:\Junk\4.tmp")));
}

/// Another file where the confirmed one was held isn't deleted for it: it is shown.
#[test]
fn a_start_deletes_only_the_very_file_that_was_confirmed() {
    let env = Env::new();
    let files = junk(&env, 1);
    let engine = env.open();
    let preview = engine.preview("Test", files).deleting_at_once();
    env.fake.crash_before(Op::DeleteTree);
    run_crashing(engine, &preview);
    assert!(env.fake.take_away(&held(&env, 1)));
    env.fake.put_file(&held(&env, 1), 9);
    let (mut engine, recovery) = env.reopen();
    assert!(matches!(recovery.found[..], [(1, 1, Found::Unknown(_))]));
    assert!(exists(&env, &held(&env, 1)));
    env.fake.advance(DAY);
    let purge = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!((purge.purged, purge.kept), (vec![], vec![(1, 1)]));
}

/// One that can't be deleted from the holding area isn't said to be, and a purge tries again.
#[test]
fn what_couldnt_be_deleted_at_once_is_said() {
    let env = Env::new();
    let files = junk(&env, 2);
    let mut engine = env.open();
    env.fake.fail(Op::DeleteTree, 0, denied());
    let preview = engine
        .preview("Test", files)
        .made_by(BatchKind::Clean)
        .deleting_at_once();
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!((report.done, report.deleted), (vec![1, 2], vec![2]));
    env.fake.advance(DAY);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!(purge.purged, vec![(1, 1)]);
}

/// Another account's later change of its own entry of that name is no reason to wait for it.
#[test]
fn another_accounts_change_doesnt_block_an_undo() {
    let env = Env::new();
    let key = hkcu(r"Software\Recent");
    let of = |sid: &str| RegKey::new(RegRoot::Users, &format!(r"{sid}\Software\Recent"));
    for account in [SID, OTHER] {
        env.fake.run_as(account);
        env.fake.put_value(&of(account), "v", RegValue::sz(account));
        let mut engine = env.open();
        let report = run(&mut engine, vec![delete_v(&key)]);
        assert_eq!(report.done, vec![1]);
    }
    env.fake.run_as(SID);
    let undo = env.open().undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.value(&of(SID), "v"), Some(RegValue::sz(SID)));
    assert_eq!(env.fake.value(&of(OTHER), "v"), None);
}

// ---- After a crash ----

/// A program makes its cache file again at once. After a crash the held one is still known by
/// its id: it was cleaned, it is locked down, and it goes with the purge as any other.
#[test]
fn a_held_file_is_known_again_whatever_took_its_place() {
    let env = Env::new();
    let file = p(r"D:\Junk\1.tmp");
    let files = junk(&env, 1);
    let engine = env.open();
    let preview = engine.preview("Test", files).made_by(BatchKind::Clean);
    // The restore point, then the move: the process dies right after it.
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    env.fake.put_file(&file, 2);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
    assert_eq!(
        env.fake.security(&held(&env, 1)).as_deref(),
        Some(HELD_SECURITY)
    );
    // The new file is nobody's to replace: the undo says so and the old one stays held.
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(
        matches!(&undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "{:?}",
        undo.failed
    );
    env.fake.advance(8 * DAY);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!(purge.purged, vec![(1, 1)]);
    assert_eq!(env.fake.file(&file).map(|f| f.size), Some(2));
}

/// Another file in the holding area under the step's number isn't taken for the held one.
#[test]
fn another_file_in_the_holding_area_isnt_taken_for_the_held_one() {
    let env = Env::new();
    let files = junk(&env, 1);
    let engine = env.open();
    let preview = engine.preview("Test", files);
    env.fake.crash_after(1);
    run_crashing(engine, &preview);
    assert!(env.fake.take_away(&held(&env, 1)));
    env.fake.put_file(&held(&env, 1), 1);
    env.fake.put_file(&p(r"D:\Junk\1.tmp"), 2);
    let (_engine, recovery) = env.reopen();
    assert!(
        matches!(&recovery.found[..], [(1, 1, Found::Unknown(_))]),
        "{recovery:?}"
    );
}

// ---- Held, and for administrators only ----

/// The file moved but can't be locked down: it goes back. A clean goes on; any other change
/// stops its batch, with nothing changed.
#[test]
fn a_file_that_cant_be_locked_down_goes_back() {
    let env = Env::new();
    let files = junk(&env, 2);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    env.fake.fail(Op::SetSecurity, 0, denied());
    let report = run(&mut engine, files);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.left, vec![(1, Left::Denied)]);
    assert_eq!(report.done, vec![2]);
    assert!(exists(&env, &p(r"D:\Junk\1.tmp")) && !exists(&env, &held(&env, 1)));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);

    env.fake.fail(Op::SetSecurity, 0, denied());
    let report = run(&mut engine, vec![Change::remove(p(r"D:\Junk\1.tmp"))]);
    assert!(matches!(report.outcome, Outcome::Halted { at: 1, .. }));
    assert_eq!(
        engine.batch(2).expect("batch").steps[&1].status,
        Status::Failed { partial: false }
    );
    assert_eq!(env.fake.snapshot(), before);
}

/// Neither locked down nor back: it is held all the same, said not to be locked, and every start
/// tries again.
#[test]
fn a_held_file_left_open_is_locked_down_at_a_later_start() {
    let env = Env::new();
    let files = junk(&env, 2);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    env.fake.fail(Op::SetSecurity, 0, denied());
    env.fake.fail(Op::Move, 1, denied());
    let report = run(&mut engine, files);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 2]);
    let open = |e: &Engine<FakeSystem>| e.batch(1).expect("batch").steps[&1].unlocked;
    let rights = || env.fake.security(&held(&env, 1));
    assert!(open(&engine) && !engine.batch(1).expect("batch").steps[&2].unlocked);
    drop(engine);
    // Still refused at this start.
    env.fake.fail(Op::SetSecurity, 0, denied());
    let engine = env.open();
    assert!(open(&engine));
    assert_eq!(rights().as_deref(), Some(PLAIN_SDDL));
    drop(engine);
    let mut engine = env.open();
    assert!(!open(&engine));
    assert_eq!(rights().as_deref(), Some(HELD_SECURITY));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// An undo gives a held file its own rights, then moves it. When it can't go back it is locked
/// down again, still stands, and a purge can still take it.
#[test]
fn an_undo_that_fails_leaves_the_held_file_locked_down() {
    let env = Env::new();
    let files = junk(&env, 1);
    let mut engine = env.open();
    let preview = engine.preview("Test", files).made_by(BatchKind::Clean);
    engine.run(&preview, &mut yes).expect("batch runs");
    let locked = || env.fake.security(&held(&env, 1)).as_deref() == Some(HELD_SECURITY);
    // Windows refuses the move back.
    env.fake.fail(Op::Move, 0, denied());
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.failed.len(), 1);
    assert!(locked());
    assert_eq!(status(&engine, 1), Status::Done);
    // A new file is in its place, and the person says to undo all the same: nothing is replaced.
    env.fake.put_file(&p(r"D:\Junk\1.tmp"), 9);
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert_eq!(undo.failed.len(), 1);
    assert!(locked());
    assert_eq!(status(&engine, 1), Status::Done);
    assert_eq!(env.fake.file(&p(r"D:\Junk\1.tmp")).map(|f| f.size), Some(9));
    // It can't be locked again either: said so, and done at the next start.
    env.fake.fail(Op::SetSecurity, 1, denied());
    engine.undo_batch(1, UndoOptions { force: true });
    assert!(!locked() && engine.batch(1).expect("batch").steps[&1].unlocked);
    drop(engine);
    let mut engine = env.open();
    assert!(locked());
    env.fake.advance(8 * DAY);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!(purge.purged, vec![(1, 1)]);
}

/// The same when the process dies between giving it its rights and moving it.
#[test]
fn an_undo_cut_by_a_crash_leaves_the_held_file_locked_down() {
    let env = Env::new();
    let files = junk(&env, 1);
    let mut engine = env.open();
    run(&mut engine, files);
    env.fake.crash_before(Op::Move);
    let cut = catch_unwind(AssertUnwindSafe(|| {
        engine.undo_batch(1, UndoOptions::default())
    }));
    assert!(cut.is_err());
    drop(engine);
    // Something is at its place again before the next start.
    env.fake.put_file(&p(r"D:\Junk\1.tmp"), 9);
    let (_engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::NotUndone)]);
    assert_eq!(
        env.fake.security(&held(&env, 1)).as_deref(),
        Some(HELD_SECURITY)
    );
}

/// A second crash, as the start settles the first: the lock comes before the line that says the
/// change was made, so no start in between can leave a held file open and unsaid.
#[test]
fn a_crash_while_settling_a_crash_still_locks_the_held_file() {
    type Cut = fn(&FakeSystem);
    let cuts: [(&str, Cut); 2] = [
        ("before the lock", |f| f.crash_before(Op::SetSecurity)),
        ("after the lock", |f| f.crash_after(0)),
    ];
    for undoing in [false, true] {
        for (what, cut) in cuts {
            let env = Env::new();
            let files = junk(&env, 1);
            let mut engine = env.open();
            let preview = engine.preview("Test", files);
            if undoing {
                engine.run(&preview, &mut yes).expect("batch runs");
                env.fake.crash_before(Op::Move);
                let undo = AssertUnwindSafe(|| engine.undo_batch(1, UndoOptions::default()));
                assert!(catch_unwind(undo).is_err());
                drop(engine);
            } else {
                env.fake.crash_after(1);
                run_crashing(engine, &preview);
            }
            cut(&env.fake);
            let start = AssertUnwindSafe(|| drop(env.reopen()));
            assert!(catch_unwind(start).is_err(), "{what} {undoing}");
            let (_engine, recovery) = env.reopen();
            assert_eq!(recovery.found.len(), 1, "{what} {undoing}: still to settle");
            assert_eq!(
                env.fake.security(&held(&env, 1)).as_deref(),
                Some(HELD_SECURITY),
                "{what} {undoing}"
            );
        }
    }
}

/// A file locked with one name can get another through a handle opened before: its own rights
/// come back with it all the same.
#[test]
fn a_held_file_that_got_another_name_gets_its_rights_back() {
    let env = Env::new();
    let files = junk(&env, 1);
    let mut engine = env.open();
    run(&mut engine, files);
    let other = p(r"D:\Mine\same.txt");
    env.fake.put_dir(&p(r"D:\Mine"));
    env.fake.hard_link(&held(&env, 1), &other);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    for name in [p(r"D:\Junk\1.tmp"), other] {
        assert_eq!(env.fake.security(&name).as_deref(), Some(PLAIN_SDDL));
    }
}

/// The PC stops after the lock, with another name made meanwhile and its rights not given back:
/// the next start does it, and deleting the held name for good leaves the other one usable. When
/// it can't, the start after that tries again.
#[test]
fn a_start_gives_the_rights_back_when_a_name_was_made_during_the_lock() {
    for refused in [false, true] {
        let env = Env::new();
        let files = junk(&env, 1);
        let engine = env.open();
        let preview = engine.preview("Test", files);
        let (from, other) = (held(&env, 1), p(r"D:\Junk\other.tmp"));
        let made = other.clone();
        env.fake
            .before_op(Op::SetSecurity, 0, move |f| f.hard_link(&from, &made));
        // The restore point and the move, then the lock takes effect and the process dies.
        env.fake.crash_after(2);
        run_crashing(engine, &preview);
        let rights = || env.fake.security(&other);
        assert_eq!(rights().as_deref(), Some(HELD_SECURITY));
        if refused {
            let denied = SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5);
            // As it is settled, and as the same start tries again at its end.
            env.fake.fail(Op::SetSecurity, 0, denied.clone());
            env.fake.fail(Op::SetSecurity, 0, denied);
            let (_engine, recovery) = env.reopen();
            assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
            assert_eq!(rights().as_deref(), Some(HELD_SECURITY));
        }
        let (mut engine, _) = env.reopen();
        assert_eq!(rights().as_deref(), Some(PLAIN_SDDL), "refused: {refused}");
        // Settled: another start changes nothing any more.
        drop(engine);
        env.fake.set_security(&other, "O:BAG:BAD:P(A;;FA;;;WD)");
        engine = env.open();
        assert_eq!(rights().as_deref(), Some("O:BAG:BAD:P(A;;FA;;;WD)"));
        drop(engine);
    }
}

/// The PC stops between the move and the lock, and another name is made as the next start locks
/// the file: its names are counted after the lock too.
#[test]
fn a_name_made_while_a_start_locks_the_file_keeps_its_rights() {
    let env = Env::new();
    let files = junk(&env, 1);
    let engine = env.open();
    let preview = engine.preview("Test", files);
    env.fake.crash_before(Op::SetSecurity);
    run_crashing(engine, &preview);
    let (from, other) = (held(&env, 1), p(r"D:\Junk\other.tmp"));
    let made = other.clone();
    env.fake
        .before_op(Op::SetSecurity, 0, move |f| f.hard_link(&from, &made));
    let (_engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Applied)]);
    assert_eq!(env.fake.security(&other).as_deref(), Some(PLAIN_SDDL));
}

/// Two names of one file share its rights: locking the held name would keep the owner from the
/// other one, in a folder nobody asked to clean.
#[test]
fn a_file_with_another_name_keeps_its_rights() {
    let env = Env::new();
    let files = junk(&env, 1);
    let other = p(r"D:\Mine\same.txt");
    env.fake.put_dir(&p(r"D:\Mine"));
    env.fake.hard_link(&p(r"D:\Junk\1.tmp"), &other);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let report = run(&mut engine, files);
    assert_eq!(report.done, vec![1]);
    let rights = || env.fake.security(&other);
    assert_eq!(rights().as_deref(), Some(PLAIN_SDDL));
    drop(engine);
    // Nor at the next start, nor by the undo: they may have been changed since.
    let mut engine = env.open();
    assert_eq!(rights().as_deref(), Some(PLAIN_SDDL));
    let calls = |env: &Env| {
        let ops = env.fake.ops();
        ops.iter().filter(|o| **o == Op::SetSecurity).count()
    };
    assert_eq!(calls(&env), 0);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(calls(&env), 0);
    assert_eq!(env.fake.snapshot(), before);
}

// ---- The journal's format ----

/// No released Mister Cleaner wrote an older format: it isn't read, and stays as it is.
#[test]
fn a_journal_of_an_unreleased_format_isnt_read() {
    let env = Env::new();
    let dir = env.dir();
    std::fs::create_dir_all(&dir).expect("folder");
    for format in [1, 2, 3] {
        let old = format!("{{\"t\":\"header\",\"format\":{format}}}\n");
        let path = dir.join(crate::journal::FILE);
        std::fs::write(&path, &old).expect("journal");
        for damaged in [false, true] {
            let opened = match damaged {
                false => Engine::open(env.fake.clone(), env.config()),
                true => Engine::open_damaged(env.fake.clone(), env.config()),
            };
            match opened {
                Err(EngineError::Journal(JournalError::OldFormat(n))) => assert_eq!(n, format),
                Err(e) => panic!("{e}"),
                Ok(_) => panic!("format {format} opened"),
            }
            assert_eq!(std::fs::read_to_string(&path).expect("journal"), old);
        }
    }
}

/// A clean of three files that the power cut before their moves, and what became of them by the next start.
fn cut_before_the_moves(since: fn(&Env)) -> (Env, Engine<FakeSystem>, crate::Recovery) {
    let env = Env::new();
    let files = junk(&env, 3);
    let engine = env.open();
    let preview = engine
        .preview("Test", files)
        .made_by(BatchKind::Clean)
        .together(1, 3);
    env.fake.before_op(Op::Move, 2, |_| panic!("crash"));
    run_crashing(engine, &preview);
    since(&env);
    let (engine, recovery) = env.reopen();
    (env, engine, recovery)
}

/// The program wrote its file, or made it anew, before the next start: with nothing held it never
/// went. The two that did are held, and don't come back beside a file that isn't their own any more.
#[test]
fn a_file_never_moved_and_written_since_the_crash_is_not_applied() {
    let ways: [fn(&Env); 2] = [
        |env| env.fake.touch(&p(r"D:\Junk\3.tmp"), 99),
        |env| {
            env.fake.take_away(&p(r"D:\Junk\3.tmp"));
            env.fake.put_file(&p(r"D:\Junk\3.tmp"), 99);
        },
    ];
    for since in ways {
        let (env, mut engine, recovery) = cut_before_the_moves(since);
        assert!(
            recovery.found.contains(&(1, 3, Found::NotApplied)),
            "{recovery:?}"
        );
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert!(undo.undone.is_empty(), "{:?}", undo.undone);
        for (.., why) in &undo.failed {
            assert!(matches!(why, UndoError::InTheWay(_)), "{why:?}");
        }
        let new = env.fake.file(&p(r"D:\Junk\3.tmp")).map(|f| f.size);
        assert_eq!(new, Some(99));
    }
}

/// Gone from its place and not held either: nobody can tell how, but nothing can bring it back, so it
/// doesn't keep the rest of its set, or its batch, for ever.
#[test]
fn an_unknown_change_with_nothing_held_doesnt_keep_the_rest() {
    let (env, mut engine, recovery) = cut_before_the_moves(|env| {
        env.fake.take_away(&p(r"D:\Junk\3.tmp"));
    });
    assert!(
        matches!(recovery.found[2], (1, 3, Found::Unknown(_))),
        "{recovery:?}"
    );
    env.fake.advance(DAY);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!(purge.kept, vec![], "{purge:?}");
    assert_eq!(purge.purged.len(), 3);
    engine.compact().expect("compact");
    assert!(engine.batch(1).expect("batch").steps.is_empty());
    assert!(!exists(&env, &held(&env, 1)));
}
