//! The holding area is purged only when no undo can need it, and the engine never touches its
//! own folders or keys, whatever form their path takes.

use std::time::Duration;

use super::*;
use crate::fake::Op;
use crate::journal::Found;
use crate::{Action, BatchKind, Outcome, Refusal, RegValue, Status, UndoError, UndoOptions};

const DAY: Duration = Duration::from_secs(24 * 3600);

#[test]
fn purge_deletes_only_settled_items_older_than_the_cutoff() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\old.tmp"), 1000);
    env.fake.put_file(&p(r"D:\Junk\new.tmp"), 2000);
    env.fake
        .put_value(&hkcu(r"Software\OldKey"), "v", RegValue::dword(1));
    let mut engine = env.open();
    let old = run(
        &mut engine,
        vec![
            Change::remove(p(r"D:\Junk\old.tmp")),
            Change::DeleteKey {
                key: hkcu(r"Software\OldKey"),
            },
        ],
    )
    .batch
    .expect("batch");
    let export = engine
        .holding_dir()
        .join(format!("b{old}"))
        .join("2.key.json");
    assert!(
        export.is_file(),
        "the key's export is saved before the key goes"
    );
    env.fake.advance(3 * DAY);
    let new = run(&mut engine, vec![Change::remove(p(r"D:\Junk\new.tmp"))])
        .batch
        .expect("batch");
    env.fake.advance(DAY);

    // Keep two days: only the old batch goes.
    let report = engine
        .purge(BatchKind::Other, env.fake.now() - 2 * DAY)
        .expect("purge");
    assert_eq!(report.purged, vec![(old, 1), (old, 2)]);
    assert_eq!(report.bytes, 1000);
    assert!(report.kept.is_empty() && report.failed.is_empty());
    assert!(!export.exists());
    let holding = |b: u64, s: u32| {
        engine
            .holding_dir()
            .join(format!("b{b}"))
            .join(s.to_string())
    };
    assert!(!exists(&env, &holding(old, 1)));
    assert!(exists(&env, &holding(new, 1)));
    assert_eq!(
        engine.undo_change(old, 1, UndoOptions::default()),
        Err(UndoError::Purged)
    );
    assert_eq!(
        engine.undo_change(old, 2, UndoOptions::default()),
        Err(UndoError::Purged)
    );
    // The newer batch still undoes.
    engine
        .undo_change(new, 1, UndoOptions::default())
        .expect("undo");
    assert_eq!(
        env.fake.file(&p(r"D:\Junk\new.tmp")).map(|f| f.size),
        Some(2000)
    );
}

/// A crash cut the emptying of a file, and it was written since: whether it was emptied can't be
/// told, so its copy stays.
#[test]
fn purge_keeps_what_an_undo_may_still_need() {
    let env = Env::new();
    let log = p(r"D:\Junk\a.log");
    env.fake.put_file(&log, 5);
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![Change::Truncate {
            path: log.clone(),
            root: None,
        }],
    );
    // The restore point, the copy, then the emptying: the process dies right after it.
    env.fake.crash_after(2);
    run_crashing(engine, &preview);
    env.fake.touch(&log, 2);
    let (mut engine, recovery) = env.reopen();
    assert!(
        matches!(&recovery.found[..], [(1, 1, Found::Unknown(_))]),
        "{recovery:?}"
    );
    env.fake.advance(30 * DAY);
    let report = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert!(report.purged.is_empty());
    assert_eq!(report.kept, vec![(1, 1)]);
    let held = engine.holding_dir().join("b1").join("1");
    assert!(exists(&env, &held), "the copy is still there to put back");
    assert!(!env.fake.ops().contains(&Op::DeleteTree));
}

#[test]
fn a_purge_cut_by_a_crash_is_finished_and_never_undone() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk\dir"));
    env.fake.put_file(&p(r"D:\Junk\dir\a.tmp"), 3);
    let mut engine = env.open();
    run(&mut engine, vec![Change::remove(p(r"D:\Junk\dir"))]);
    env.fake.advance(DAY);
    env.fake.crash_before(Op::DeleteTree);
    let cutoff = env.fake.now();
    let r = catch_unwind(AssertUnwindSafe(|| engine.purge(BatchKind::Other, cutoff)));
    assert!(r.is_err());
    drop(engine);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, Found::Purged)]);
    assert!(!exists(&env, &engine.holding_dir().join("b1").join("1")));
    assert_eq!(
        engine.batch(1).expect("batch").steps[&1].status,
        Status::Purged
    );
    assert_eq!(
        engine.undo_change(1, 1, UndoOptions::default()),
        Err(UndoError::Purged)
    );
}

#[test]
fn the_engine_never_touches_its_own_folders() {
    let env = Env::new();
    let data = env.tmp.path().to_owned();
    let journal = env.dir().join("journal.jsonl");
    let holding_item = env.dir().join("holding").join("b1").join("1");
    // The same folder by a junction, and by its "short name".
    env.fake.junction(&p(r"D:\Link"), &data);
    env.fake.short_name(&p(r"D:\MISTER~1"), &data);
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut targets = vec![
        data.clone(),
        journal.clone(),
        holding_item,
        env.dir(),
        data.join("logs").join("mcl.log"),
        data.join("updates").join("setup.exe"),
        // A folder that holds the data folder.
        data.parent().expect("parent").to_owned(),
        // Other spellings of the same path.
        p(&text(&journal).to_uppercase()),
        p(&text(&journal).replace('\\', "/")),
        p(&format!(r"\\?\{}", text(&journal))),
        p(&format!(r"{}\..\changes\journal.jsonl", text(&env.dir()))),
        // A trailing dot Windows drops: the same folder, another spelling.
        p(&format!(r"{}.\changes\journal.jsonl", text(&data))),
        p(r"D:\Link\changes\journal.jsonl"),
        p(r"D:\MISTER~1\logs"),
        p(r"C:\Program Files\Mister Cleaner\mistercleaner.exe"),
        p(r"C:\Program Files"),
    ];
    for t in &targets {
        env.fake.put_file(t, 1);
    }
    let mut changes: Vec<Change> = targets.drain(..).map(Change::remove).collect();
    changes.push(Change::SetValue {
        key: hklm(r"SOFTWARE\Mister Cleaner\Settings"),
        name: "x".to_owned(),
        value: RegValue::dword(1),
    });
    changes.push(Change::DeleteKey {
        key: hklm(r"software\mister cleaner"),
    });
    // A hive holding its keys: refused as a hive before anything else.
    changes.push(Change::DeleteKey {
        key: hklm("SOFTWARE"),
    });
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    for item in preview.items() {
        // Through the junction it is refused as a link already, with a `..` as such.
        assert!(
            matches!(
                item.action,
                Action::Refused(
                    Refusal::OwnFiles | Refusal::Link | Refusal::DotPart | Refusal::SystemKey
                )
            ),
            "{:?}: {:?}",
            item.change,
            item.action
        );
    }
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::NothingToDo);
    assert!(env.fake.ops().is_empty());
}

#[test]
fn a_neighbour_of_its_folders_is_not_mistaken_for_them() {
    let env = Env::new();
    let data = env.tmp.path().to_owned();
    // "<data>-other" starts with the data folder's text but isn't inside it.
    let neighbour = p(&format!("{}-other", data.to_string_lossy()));
    env.fake.put_file(&neighbour, 1);
    let mut engine = env.open();
    let report = run(&mut engine, vec![Change::remove(neighbour)]);
    assert_eq!(report.outcome, Outcome::Complete);
}

/// A batch of more changes than a chunk holds: a failure in its second chunk stops it there,
/// the rest of that chunk is recorded as not made, and undoing the batch puts every file back.
#[test]
fn a_batch_longer_than_a_chunk_halts_and_undoes_across_chunks() {
    let env = Env::new();
    let n = crate::CHUNK * 2 + 10;
    let changes: Vec<Change> = (0..n)
        .map(|i| {
            let path = p(&format!(r"D:\Many\f{i}.tmp"));
            env.fake.put_file(&path, 10);
            Change::remove(path)
        })
        .collect();
    let before = env.fake.snapshot();
    let mut engine = env.open();
    // The move of change CHUNK + 6 fails.
    let fails_at = crate::CHUNK + 6;
    env.fake.fail(
        Op::Move,
        fails_at - 1,
        crate::SysError::new(crate::ErrorKind::InUse, "in use").with_code(32),
    );
    let report = run(&mut engine, changes);
    let batch = report.batch.expect("batch");
    assert!(
        matches!(report.outcome, Outcome::Halted { at, .. } if at as usize == fails_at),
        "{:?}",
        report.outcome
    );
    assert_eq!(report.done.len(), fails_at - 1);
    // Not made: the rest of the failing change's chunk (their intents were written with it).
    assert_eq!(report.skipped.len(), crate::CHUNK * 2 - fails_at);
    let view = engine.batch(batch).expect("batch");
    assert_eq!(view.steps.len(), fails_at);
    assert!(view.steps.values().all(|s| s.status != Status::Pending));
    let undo = engine.undo_batch(batch, UndoOptions::default());
    assert_eq!(undo.undone.len(), fails_at - 1);
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// What Custom Clean hands over (#19): files, then their folders deepest first, each folder
/// removed only if empty by then. A folder with something the plan didn't list stays.
#[test]
fn folders_go_only_once_empty_and_come_back_with_their_files() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\1.tmp"), 10);
    env.fake.put_dir(&p(r"D:\Cache\b"));
    env.fake.put_file(&p(r"D:\Cache\b\2.tmp"), 20);
    // Not in the plan: b and the cache folder stay.
    env.fake.put_file(&p(r"D:\Cache\b\keep.dat"), 30);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let preview = engine.preview(
        "Custom Clean",
        vec![
            Change::remove(p(r"D:\Cache\a\1.tmp")),
            Change::remove(p(r"D:\Cache\b\2.tmp")),
            Change::remove_empty_folder(p(r"D:\Cache\a")),
            Change::remove_empty_folder(p(r"D:\Cache\b")),
            Change::remove_empty_folder(p(r"D:\Cache")),
            // Wrong order: a file inside a folder already planned to go.
            Change::remove(p(r"D:\Cache\b\keep.dat")),
            Change::remove_empty_folder(p(r"D:\Cache\b\keep.dat")),
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Apply,
            Action::Apply,
            Action::Apply,
            Action::Apply,
            Action::Apply,
            Action::Refused(Refusal::Overlaps(5)),
            Action::Refused(Refusal::Overlaps(5)),
        ]
    );
    assert_eq!(
        preview.lines()[2],
        r"D:\Cache\a (folder): move to the holding area once empty. It can be undone until the holding area is emptied."
    );
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 2, 3]);
    assert_eq!(
        report.skipped,
        vec![
            (4, "not empty: left as it is".to_owned()),
            (5, "not empty: left as it is".to_owned()),
        ]
    );
    assert!(!exists(&env, &p(r"D:\Cache\a")));
    assert!(exists(&env, &p(r"D:\Cache\b\keep.dat")));

    let undo = engine.undo_batch(report.batch.expect("batch"), UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// Rewrites the journal's lines (a program that could write the data folder).
pub(super) fn forge(env: &Env, edit: impl Fn(&mut Vec<serde_json::Value>)) {
    let path = env.dir().join(crate::journal::FILE);
    let text = std::fs::read_to_string(&path).expect("journal");
    let mut lines: Vec<serde_json::Value> = text
        .lines()
        .map(|l| serde_json::from_str(&l[l.find('{').expect("a record")..]).expect("line"))
        .collect();
    edit(&mut lines);
    let mut out = String::new();
    for (n, l) in (1..).zip(&lines) {
        out.push_str(&crate::journal::line(n, &l.to_string()));
    }
    std::fs::write(&path, out).expect("journal written");
}

/// The holding item's place comes from its batch and number, never from the journal's text: a
/// journal edited to name another folder, then to say a purge of it was cut, deletes nothing
/// outside the holding area when the engine opens.
#[test]
fn a_forged_holding_path_in_the_journal_is_never_deleted() {
    let env = Env::new();
    let important = p(r"D:\Important");
    env.fake.put_dir(&important);
    env.fake.put_file(&important.join("thesis.docx"), 1000);
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    env.fake.put_file(&p(r"D:\Junk\b.tmp"), 1);
    let mut engine = env.open();
    run(
        &mut engine,
        vec![
            Change::remove(p(r"D:\Junk\a.tmp")),
            Change::remove(p(r"D:\Junk\b.tmp")),
        ],
    );
    drop(engine);
    let forged = [
        r"D:\Important".to_owned(),
        "../../../../Important".to_owned(),
    ];
    forge(&env, |lines| {
        let mut n = 0;
        for l in lines.iter_mut() {
            if l["t"] == "intent" {
                l["step"]["holding"] = serde_json::Value::from(forged[n].clone());
                n += 1;
            }
        }
        for seq in [1, 2] {
            lines.push(serde_json::json!({"t": "purge_intent", "batch": 1, "seq": seq, "time": 0}));
        }
    });
    let (engine, _) = env.reopen();
    assert!(exists(&env, &important.join("thesis.docx")));
    assert!(
        !env.fake.ops().contains(&Op::DeleteTree),
        "{:?}",
        env.fake.ops()
    );
    drop(engine);
}

/// The holding area takes only what is on its own volume: a move there is a rename, which
/// keeps everything a file has and can't fill another drive. A file elsewhere is refused, and
/// so is one whose file system gives no identity to check.
#[test]
fn only_what_is_on_the_holding_areas_volume_is_taken() {
    let env = Env::new();
    env.fake.put_file(&p(r"E:\Cache\x.tmp"), 1);
    env.fake.put_file(&p(r"E:\Cache\y.log"), 1);
    env.fake.put_file(&p(r"D:\Cache\z.tmp"), 1);
    env.fake.put_dir(&p(r"D:\Stick"));
    env.fake.put_file(&p(r"D:\Stick\w.tmp"), 1);
    env.fake.without_ids(&p(r"D:\Stick"));
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"E:\Cache\x.tmp")),
            Change::Truncate {
                path: p(r"E:\Cache\y.log"),
                root: None,
            },
            Change::remove(p(r"D:\Cache\z.tmp")),
            Change::remove(p(r"D:\Stick\w.tmp")),
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Refused(Refusal::OtherVolume),
            Action::Refused(Refusal::OtherVolume),
            Action::Apply,
            Action::Refused(Refusal::NoIdentity),
        ]
    );
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![3]);
}

/// An undo that fails partway (a key half put back) is recorded as such, not as "the change
/// stands": the purge keeps the key's export, and an undo with `force` finishes the job.
#[test]
fn a_key_half_put_back_keeps_its_export() {
    let env = Env::new();
    let key = hkcu(r"Software\Half");
    env.fake.put_value(&key.child("A"), "a", RegValue::dword(1));
    env.fake.put_value(&key.child("B"), "b", RegValue::dword(2));
    let before = env.fake.snapshot();
    let mut engine = env.open();
    run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    env.fake.fail_import_partway();
    let failed = engine.undo_change(1, 1, UndoOptions::default());
    assert!(matches!(failed, Err(UndoError::System(_))), "{failed:?}");
    assert!(env.fake.key_exists(&key), "half put back");
    assert!(
        matches!(
            engine.batch(1).expect("batch").steps[&1].status,
            Status::Unknown(_)
        ),
        "{:?}",
        engine.batch(1).expect("batch").steps[&1].status
    );
    env.fake.advance(DAY);
    let purge = engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!(purge.kept, vec![(1, 1)]);
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

/// A key half put back by a failed undo gets every key's own security when the undo is tried
/// again, those the failed try left included (as the Windows side does: `reg_import_key`).
#[test]
fn a_key_half_put_back_gets_its_security_on_the_retry() {
    let env = Env::new();
    let key = hkcu(r"Software\Ruled");
    env.fake.put_value(&key.child("A"), "a", RegValue::dword(1));
    env.fake
        .set_key_security(&key, "O:BAG:SYD:P(A;CI;KA;;;BA)(A;CI;KR;;;SY)");
    env.fake
        .set_key_security(&key.child("A"), "O:BAG:SYD:P(A;;KA;;;BA)");
    let before = env.fake.snapshot();
    let mut engine = env.open();
    run(&mut engine, vec![Change::DeleteKey { key: key.clone() }]);
    env.fake.fail_import_partway();
    assert!(engine.undo_change(1, 1, UndoOptions::default()).is_err());
    assert!(env.fake.key_exists(&key.child("A")), "half put back");
    assert_ne!(env.fake.snapshot(), before);
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

/// Compaction drops the batches nothing is left to do for, and only those: what can still be
/// undone stays undoable, after a restart too, and the numbers go on.
#[test]
fn compaction_keeps_what_can_still_be_undone() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\1.tmp"), 1);
    env.fake.put_file(&p(r"D:\Junk\3.tmp"), 1);
    let key = hkcu(r"Software\App");
    let mut engine = env.open();
    // 1: undone. 2: stands, as its kind isn't purged. 3: purged, but the newest.
    run(&mut engine, vec![Change::remove(p(r"D:\Junk\1.tmp"))]);
    engine.undo_batch(1, UndoOptions::default());
    let set = Change::SetValue {
        key: key.clone(),
        name: "v".to_owned(),
        value: RegValue::dword(1),
    };
    let preview = engine.preview("Test", vec![set]).made_by(BatchKind::Tweak);
    engine.run(&preview, &mut yes).expect("batch runs");
    run(&mut engine, vec![Change::remove(p(r"D:\Junk\3.tmp"))]);
    env.fake.advance(DAY);
    engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    let size = |env: &Env| {
        std::fs::metadata(env.dir().join(crate::journal::FILE))
            .expect("journal")
            .len()
    };
    let before = size(&env);
    assert_eq!(engine.compact().expect("compacts"), 1);
    assert!(size(&env) < before);
    assert!(engine.batch(1).is_none());
    drop(engine);
    let mut engine = env.open();
    let ids: Vec<u64> = engine.batches().map(|b| b.id).collect();
    assert_eq!(ids, vec![2, 3]);
    let undo = engine.undo_batch(2, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.value(&key, "v"), None);
    env.fake.put_file(&p(r"D:\Junk\4.tmp"), 1);
    let report = run(&mut engine, vec![Change::remove(p(r"D:\Junk\4.tmp"))]);
    assert_eq!(report.batch, Some(4));
}

/// A second record starting a batch number already started (a journal edited, or pieced
/// together) would hide the first batch's changes and leave their holding items behind: the
/// journal is damage then, and doesn't open.
#[test]
fn a_batch_started_twice_in_the_journal_is_damage() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let mut engine = env.open();
    run(&mut engine, vec![Change::remove(p(r"D:\Junk\a.tmp"))]);
    drop(engine);
    forge(&env, |lines| {
        let start = lines
            .iter()
            .find(|l| l["t"] == "batch")
            .cloned()
            .expect("a batch record");
        lines.push(start);
    });
    match Engine::open(env.fake.clone(), env.config()) {
        Err(crate::EngineError::Journal(crate::JournalError::Corrupt { .. })) => {}
        Err(e) => panic!("another error: {e}"),
        Ok((engine, _)) => panic!(
            "opened, batch 1 now has {} changes",
            engine.batch(1).map_or(0, |b| b.steps.len())
        ),
    }
}

/// The keys a value's undo takes away are only those its write could have made: the key and
/// the keys above it. A journal edited to list another (empty, but there for a reason) key
/// doesn't make the undo remove it.
#[test]
fn a_forged_created_key_in_the_journal_is_never_removed() {
    let env = Env::new();
    let precious = hklm(r"SOFTWARE\Policies\Precious");
    env.fake.ensure_key(&precious);
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![Change::SetValue {
            key: hklm(r"SOFTWARE\Vendor\App"),
            name: "v".to_owned(),
            value: crate::RegValue::dword(1),
        }],
    );
    assert_eq!(report.done, vec![1]);
    drop(engine);
    forge(&env, |lines| {
        for l in lines.iter_mut() {
            if l["t"] == "intent" {
                let keys = l["step"]["created_keys"]
                    .as_array_mut()
                    .expect("created keys");
                keys.push(
                    serde_json::json!({"root": "HKLM", "path": r"SOFTWARE\Policies\Precious"}),
                );
            }
        }
    });
    let (mut engine, _) = env.reopen();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone, vec![(1, 1)], "{:?}", undo.failed);
    assert!(
        !env.fake.key_exists(&hklm(r"SOFTWARE\Vendor")),
        "what the write made goes"
    );
    assert!(env.fake.key_exists(&precious), "the forged key stays");
}

/// A purge deletes what is in a held folder without following a link: a folder inside swapped
/// for a junction while the purge runs is removed as a link, and what it leads to stays.
#[test]
fn a_junction_swapped_in_during_a_purge_is_never_entered() {
    let env = Env::new();
    let precious = p(r"D:\Precious");
    for f in ["a.txt", "b.txt"] {
        env.fake.put_file(&precious.join(f), 100);
    }
    env.fake.put_dir(&p(r"D:\Cache\dir"));
    env.fake.put_dir(&p(r"D:\Cache\dir\sub"));
    for f in [r"sub\a.txt", r"sub\b.txt", "c.tmp"] {
        env.fake.put_file(&p(r"D:\Cache\dir").join(f), 1);
    }
    let mut engine = env.open();
    let report = run(&mut engine, vec![Change::remove(p(r"D:\Cache\dir"))]);
    assert_eq!(report.done, vec![1]);
    let held = engine.holding_dir().join("b1").join("1");
    let sub = held.join("sub");
    env.fake.during_delete(0, move |f| {
        f.take_away(&sub);
        f.junction(&sub, &p(r"D:\Precious"));
    });
    let purge = engine
        .purge(BatchKind::Other, env.fake.now() + DAY)
        .expect("purge");
    assert_eq!(purge.purged, vec![(1, 1)]);
    for f in ["a.txt", "b.txt"] {
        assert!(exists(&env, &precious.join(f)), "{f}");
    }
    assert!(!exists(&env, &held));
}

/// The item a purge deletes is checked on its handle against the identity it was held with: a
/// folder on its way swapped for a junction since leads nowhere the purge goes.
#[test]
fn a_purge_never_deletes_through_a_junction_on_the_held_items_way() {
    let env = Env::new();
    let precious = p(r"D:\Precious");
    env.fake.put_file(&precious.join("1"), 100);
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let mut engine = env.open();
    run(&mut engine, vec![Change::remove(p(r"D:\Junk\a.tmp"))]);
    let batch_folder = engine.holding_dir().join("b1");
    env.fake.before_op(Op::DeleteTree, 0, move |f| {
        f.junction(&batch_folder, &p(r"D:\Precious"));
    });
    let purge = engine
        .purge(BatchKind::Other, env.fake.now() + DAY)
        .expect("purge");
    assert!(purge.purged.is_empty(), "{purge:?}");
    assert!(exists(&env, &precious.join("1")));
}

/// An empty folder's removal checks that it is empty on the handle it moves: a file made in it
/// between the engine's check and the move comes back with it, and is never purged.
#[test]
fn a_file_made_in_an_empty_folder_as_it_goes_stays() {
    let env = Env::new();
    let folder = p(r"D:\Cache\empty");
    env.fake.put_dir(&folder);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![Change::remove_empty_folder(folder.clone())]);
    assert_eq!(preview.items()[0].action, crate::Action::Apply);
    let made = folder.join("new.txt");
    let file = made.clone();
    env.fake
        .before_op(Op::Move, 0, move |f| f.put_file(&file, 7));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert!(report.done.is_empty(), "{report:?}");
    engine
        .purge(BatchKind::Other, env.fake.now() + DAY)
        .expect("purge");
    assert!(exists(&env, &made), "the new file is where it was made");
}

/// A rename keeps a file's rights: held as it came, an item would stay writable by whoever
/// could write it before, inside the engine's own folder. Held, it is for administrators and
/// SYSTEM only; its own security comes back with it.
#[test]
fn a_held_item_is_for_administrators_only_until_it_goes_back() {
    let env = Env::new();
    let (file, folder) = (p(r"D:\Junk\a.tmp"), p(r"D:\Junk\dir"));
    env.fake.put_file(&file, 1);
    env.fake.put_dir(&folder);
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![Change::remove(file.clone()), Change::remove(folder.clone())],
    );
    assert_eq!(report.done, vec![1, 2]);
    for seq in ["1", "2"] {
        let held = env
            .fake
            .security(&engine.holding_dir().join("b1").join(seq))
            .expect("held");
        assert!(
            !held.contains(crate::fake::SID),
            "the account keeps no right on a held item: {held}"
        );
        assert_eq!(held, crate::HELD_SECURITY);
    }
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone.len(), 2, "{:?}", undo.failed);
    for path in [&file, &folder] {
        assert_eq!(
            env.fake.security(path).as_deref(),
            Some(crate::fake::PLAIN_SDDL)
        );
    }
}

/// What a deletion for good says it freed is what the drive has got back: a file with another name frees
/// nothing until the last one goes, and a folder frees what was in it.
#[test]
fn only_a_files_last_name_frees_its_room() {
    let env = Env::new();
    let (linked, other) = (p(r"D:\Junk\linked.tmp"), p(r"D:\Junk\other.tmp"));
    env.fake.put_dir(&p(r"D:\Junk"));
    env.fake.put_file(&linked, 1000);
    env.fake.hard_link(&linked, &other);
    env.fake.put_file(&p(r"D:\Junk\plain.tmp"), 30);
    env.fake.put_dir(&p(r"D:\Junk\folder"));
    env.fake.put_file(&p(r"D:\Junk\folder\x"), 5);
    env.fake.put_file(&p(r"D:\Junk\folder\y"), 7);
    let mut engine = env.open();
    let first = [&linked, &p(r"D:\Junk\plain.tmp"), &p(r"D:\Junk\folder")];
    run(
        &mut engine,
        first.map(|path| Change::remove(path.clone())).to_vec(),
    );
    let freed = engine.purge_batch(1).expect("deleted");
    assert_eq!((freed.purged.len(), freed.bytes), (3, 42), "{freed:?}");
    run(&mut engine, vec![Change::remove(other)]);
    let freed = engine.purge_batch(2).expect("deleted");
    assert_eq!((freed.purged.len(), freed.bytes), (1, 1000), "{freed:?}");
}
