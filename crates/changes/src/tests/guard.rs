//! The checks made right before each change (#19's review): no link on the path, inside the
//! declared root and outside protected or excluded folders by file identity, no truncation of
//! a hard-linked file, no key removed with an exclusion under it.

use std::time::Duration;

use super::*;
use crate::fake::Op;
use crate::{Action, BatchKind, Exclusions, Outcome, Refusal, RegValue, Status, UndoOptions};

fn in_root(path: &str, root: &str) -> Change {
    Change::Remove {
        path: p(path),
        root: Some(p(root)),
    }
}

fn truncate(path: &str) -> Change {
    Change::Truncate {
        path: p(path),
        root: None,
    }
}

/// A folder swapped for a junction between the preview and the batch: the change is skipped,
/// and nothing behind the junction is touched.
#[test]
fn a_folder_swapped_for_a_junction_after_the_preview_is_left_alone() {
    let env = Env::new();
    // Somewhere the person keeps things.
    let precious = p(r"D:\Documents");
    env.fake.put_dir(&precious);
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\1.tmp"), 10);
    env.fake.put_file(&p(r"D:\Cache\keep.tmp"), 5);
    let mut engine = env.open();
    let preview = engine.preview(
        "Custom Clean",
        vec![
            in_root(r"D:\Cache\a\1.tmp", r"D:\Cache"),
            in_root(r"D:\Cache\keep.tmp", r"D:\Cache"),
        ],
    );
    assert!(preview.items().iter().all(|i| i.action == Action::Apply));

    // Another program swaps D:\Cache\a for a junction to the person's documents, where a file of
    // the same name, size and time waits.
    env.fake.take_away(&p(r"D:\Cache\a"));
    env.fake.junction(&p(r"D:\Cache\a"), &precious);
    env.fake.put_file(&precious.join("1.tmp"), 10);
    assert_eq!(
        env.fake.file(&p(r"D:\Cache\a\1.tmp")),
        preview.items()[0].old_path(),
        "the swap is invisible to the path's own state"
    );

    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![2]);
    assert_eq!(
        report.skipped,
        vec![(
            1,
            "a link (junction or symbolic link) is on its path: left untouched".to_owned()
        )]
    );
    assert!(
        exists(&env, &precious.join("1.tmp")),
        "nothing behind the junction moved"
    );
    assert_eq!(env.fake.ops().iter().filter(|o| **o == Op::Move).count(), 1);
}

#[test]
fn a_link_as_the_target_or_on_its_path_is_refused_in_the_preview() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Real"));
    env.fake.put_file(&p(r"D:\Real\x.tmp"), 1);
    env.fake.junction(&p(r"D:\Link"), &p(r"D:\Real"));
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\Link")),
            Change::remove(p(r"D:\Link\x.tmp")),
            Change::remove_empty_folder(p(r"D:\Link")),
        ],
    );
    for item in preview.items() {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::Link),
            "{:?}",
            item.change
        );
    }
}

#[test]
fn the_declared_root_is_checked_by_identity() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Root"));
    env.fake.put_dir(&p(r"D:\Other"));
    for f in ["a", "b", "c", "d"] {
        env.fake.put_file(&p(&format!(r"D:\Root\{f}.tmp")), 1);
    }
    env.fake.short_name(&p(r"D:\ROOT~1"), &p(r"D:\Root"));
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            in_root(r"D:\Root\a.tmp", r"D:\Root"),
            in_root(r"D:\Root\b.tmp", r"D:\Other"),
            // Other spellings of the same root: a short name, a trailing dot.
            in_root(r"D:\Root\c.tmp", r"D:\ROOT~1"),
            in_root(r"D:\Root\d.tmp", r"D:\Root."),
        ],
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Apply,
            Action::Refused(Refusal::NotInRoot),
            Action::Apply,
            Action::Apply,
        ]
    );
}

#[test]
fn a_truncation_keeps_a_copy_and_its_undo_writes_it_back() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Logs\app.log"), 4096);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![truncate(r"D:\Logs\app.log")]);
    assert_eq!(
        preview.lines()[0],
        r"D:\Logs\app.log (file, 4.0 KB): empty it, a copy kept in the holding area. It can be undone until the holding area is emptied."
    );
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1]);
    assert_eq!(
        env.fake.file(&p(r"D:\Logs\app.log")).map(|f| f.size),
        Some(0)
    );
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        env.fake.snapshot(),
        before,
        "same file, same id, content back, copy gone"
    );
}

#[test]
fn a_file_with_other_hard_links_is_never_emptied() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Logs\a.log"), 100);
    env.fake.put_file(&p(r"D:\Logs\b.log"), 100);
    env.fake
        .hard_link(&p(r"D:\Logs\a.log"), &p(r"D:\Other\a-too.log"));
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![truncate(r"D:\Logs\a.log"), truncate(r"D:\Logs\b.log")],
    );
    assert_eq!(
        preview.items()[0].action,
        Action::Refused(Refusal::HardLinks)
    );
    assert_eq!(preview.items()[1].action, Action::Apply);
    // A hard link made after the preview is caught when the change is made.
    env.fake
        .hard_link(&p(r"D:\Logs\b.log"), &p(r"D:\Other\b-too.log"));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(
        report.skipped,
        vec![(
            2,
            "the file has other hard links: left untouched".to_owned()
        )]
    );
    assert_eq!(
        env.fake.file(&p(r"D:\Other\b-too.log")).map(|f| f.size),
        Some(100)
    );
    assert!(!env.fake.ops().contains(&Op::Truncate));
}

#[test]
fn a_crash_between_the_copy_and_the_emptying_is_found_not_applied() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Logs\app.log"), 50);
    let engine = env.open();
    let preview = engine.preview("Test", vec![truncate(r"D:\Logs\app.log")]);
    env.fake.crash_before(Op::Truncate);
    run_crashing(engine, &preview);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(recovery.found, vec![(1, 1, crate::Found::NotApplied)]);
    assert_eq!(
        env.fake.file(&p(r"D:\Logs\app.log")).map(|f| f.size),
        Some(50)
    );
    // The copy nobody needs goes with the next purge.
    let copy = engine.holding_dir().join("b1").join("1");
    assert!(exists(&env, &copy));
    env.fake.advance(Duration::from_secs(3600));
    engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert!(!exists(&env, &copy));
    assert_eq!(
        engine.batch(1).expect("batch").steps[&1].status,
        Status::Failed { partial: false }
    );
}

#[test]
fn exclusions_are_left_alone_and_never_removed_with_what_holds_them() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Keep"));
    env.fake.put_dir(&p(r"D:\Keep\inner"));
    env.fake.put_file(&p(r"D:\Keep\inner\x.dat"), 1);
    env.fake.put_file(&p(r"D:\Keep\other.tmp"), 1);
    env.fake.short_name(&p(r"D:\INNER~1"), &p(r"D:\Keep\inner"));
    let app = hkcu(r"Software\App");
    env.fake
        .put_value(&app.child("Keep"), "k", RegValue::dword(1));
    env.fake
        .put_value(&app.child("Junk"), "j", RegValue::dword(1));
    let mut engine = env.open();
    let exclusions = Exclusions {
        // Given by its short name: matched by identity.
        paths: vec![p(r"D:\INNER~1")],
        keys: vec![app.child("Keep")],
    };
    let preview = engine.preview_excluding(
        "Test",
        vec![
            Change::remove(p(r"D:\Keep")),
            Change::remove(p(r"D:\Keep\inner\x.dat")),
            Change::remove(p(r"D:\Keep\other.tmp")),
            Change::DeleteKey { key: app.clone() },
            Change::DeleteValue {
                key: app.child("Keep"),
                name: "k".to_owned(),
            },
            Change::DeleteKey {
                key: app.child("Junk"),
            },
        ],
        exclusions,
    );
    let actions: Vec<Action> = preview.items().iter().map(|i| i.action.clone()).collect();
    assert_eq!(
        actions,
        vec![
            Action::Refused(Refusal::Excluded),
            Action::Refused(Refusal::Excluded),
            Action::Apply,
            Action::Refused(Refusal::Excluded),
            Action::Refused(Refusal::Excluded),
            Action::Apply,
        ]
    );
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![3, 6]);
    assert!(exists(&env, &p(r"D:\Keep\inner\x.dat")));
    assert_eq!(
        env.fake.value(&app.child("Keep"), "k"),
        Some(RegValue::dword(1))
    );
}

/// A `..` in a path is never resolved by its text against the declared root:
/// `D:\Cache\..\Documents\thesis.docx` has `D:\Cache` among its text's ancestors, but it is the
/// person's document.
#[test]
fn a_dot_dot_part_cannot_leave_the_declared_root() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Documents"));
    env.fake.put_file(&p(r"D:\Documents\thesis.docx"), 1000);
    env.fake.put_file(&p(r"D:\Cache\x.tmp"), 1);
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            in_root(r"D:\Cache\..\Documents\thesis.docx", r"D:\Cache"),
            in_root(r"D:\Cache\.\x.tmp", r"D:\Cache"),
            in_root(r"D:\Cache\x.tmp", r"D:\Cache\sub\.."),
        ],
    );
    for item in preview.items() {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::DotPart),
            "{:?}",
            item.change
        );
    }
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::NothingToDo);
    assert!(exists(&env, &p(r"D:\Documents\thesis.docx")));
}

/// An undo puts things back only where they were: a folder on the way swapped for a junction
/// since (here into the system's own folder) stops the undo, for a moved file and for a
/// truncated file's content alike.
#[test]
fn an_undo_never_goes_through_a_junction_made_since() {
    let env = Env::new();
    let system32 = p(r"D:\Windows\System32");
    env.fake.put_dir(&system32);
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\version.dll"), 100);
    env.fake.put_dir(&p(r"D:\Cache\b"));
    env.fake.put_file(&p(r"D:\Cache\b\app.log"), 100);
    env.fake.put_file(&system32.join("app.log"), 7);
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![
            in_root(r"D:\Cache\a\version.dll", r"D:\Cache"),
            Change::Truncate {
                path: p(r"D:\Cache\b\app.log"),
                root: Some(p(r"D:\Cache")),
            },
        ],
    );
    assert_eq!(report.done, vec![1, 2]);
    // Another program swaps both folders for junctions into the system's folder.
    for f in [r"D:\Cache\a", r"D:\Cache\b"] {
        env.fake.take_away(&p(f));
        env.fake.junction(&p(f), &system32);
    }
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert!(undo.undone.is_empty(), "{:?}", undo.undone);
    for (_, _, e) in &undo.failed {
        assert_eq!(*e, crate::UndoError::Refused(Refusal::Link));
    }
    assert!(!exists(&env, &system32.join("version.dll")));
    assert_eq!(
        env.fake.file(&system32.join("app.log")).map(|f| f.size),
        Some(7)
    );
    // Nothing is lost: both stay undoable once the junctions are gone.
    assert_eq!(
        engine.batch(1).expect("batch").steps[&1].status,
        Status::Done
    );
}

/// A cleaner's root folder removed once empty comes back: it is its own root, though neither it
/// nor its root is there to compare identities when the undo comes.
#[test]
fn a_root_removed_as_an_empty_folder_comes_back() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_file(&p(r"D:\Cache\x.tmp"), 1);
    let mut engine = env.open();
    let before = env.fake.snapshot();
    let report = run(
        &mut engine,
        vec![
            in_root(r"D:\Cache\x.tmp", r"D:\Cache"),
            Change::RemoveEmptyFolder {
                path: p(r"D:\Cache"),
                root: Some(p(r"D:\Cache")),
            },
        ],
    );
    assert_eq!(report.done, vec![1, 2]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// What a batch left alone is in its journal record, so its undos, after a restart too, are
/// checked against the same exclusions.
#[test]
fn a_batch_keeps_its_exclusions_across_a_restart() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Junk\a.tmp"), 1);
    let exclusions = Exclusions {
        paths: vec![p(r"D:\Keep")],
        keys: vec![hkcu(r"Software\Keep")],
    };
    {
        let mut engine = env.open();
        let preview = engine.preview_excluding(
            "Test",
            vec![Change::remove(p(r"D:\Junk\a.tmp"))],
            exclusions.clone(),
        );
        engine.run(&preview, &mut yes).expect("runs");
    }
    let engine = env.open();
    assert_eq!(engine.batch(1).expect("batch").exclusions, exclusions);
}

/// The checks run right before each change, not once for its chunk: a folder swapped for a
/// junction after the batch's first move leaves the second change untouched.
#[test]
fn a_junction_made_in_the_middle_of_a_chunk_is_caught() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Documents"));
    env.fake.put_file(&p(r"D:\Documents\2.tmp"), 10);
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\1.tmp"), 10);
    env.fake.put_dir(&p(r"D:\Cache\b"));
    env.fake.put_file(&p(r"D:\Cache\b\2.tmp"), 10);
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            in_root(r"D:\Cache\a\1.tmp", r"D:\Cache"),
            in_root(r"D:\Cache\b\2.tmp", r"D:\Cache"),
        ],
    );
    env.fake.after_op(Op::Move, 0, |fake| {
        fake.take_away(&p(r"D:\Cache\b"));
        fake.junction(&p(r"D:\Cache\b"), &p(r"D:\Documents"));
    });
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1]);
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert_eq!(report.skipped[0].0, 2);
    assert!(exists(&env, &p(r"D:\Documents\2.tmp")));
}

/// The same for a hard link made after the batch's first truncation.
#[test]
fn a_hard_link_made_in_the_middle_of_a_chunk_is_caught() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Logs\a.log"), 100);
    env.fake.put_file(&p(r"D:\Logs\b.log"), 100);
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![truncate(r"D:\Logs\a.log"), truncate(r"D:\Logs\b.log")],
    );
    env.fake.after_op(Op::Truncate, 0, |fake| {
        fake.hard_link(&p(r"D:\Logs\b.log"), &p(r"D:\Other\b-too.log"));
    });
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1]);
    assert_eq!(
        env.fake.file(&p(r"D:\Other\b-too.log")).map(|f| f.size),
        Some(100)
    );
}

/// Between the engine's last check and the system's call, another program swaps the folder for
/// a junction: the call, made on a handle checked against the file id the engine read, does
/// nothing, and the change is skipped. The same for a truncation, whose copy goes too.
#[test]
fn a_swap_between_the_check_and_the_call_changes_nothing() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Documents"));
    env.fake.put_file(&p(r"D:\Documents\1.tmp"), 10);
    env.fake.put_file(&p(r"D:\Documents\2.log"), 10);
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\1.tmp"), 10);
    env.fake.put_dir(&p(r"D:\Cache\b"));
    env.fake.put_file(&p(r"D:\Cache\b\2.log"), 10);
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            in_root(r"D:\Cache\a\1.tmp", r"D:\Cache"),
            Change::Truncate {
                path: p(r"D:\Cache\b\2.log"),
                root: Some(p(r"D:\Cache")),
            },
        ],
    );
    let swap = |folder: &'static str| {
        move |fake: &crate::fake::FakeSystem| {
            fake.take_away(&p(folder));
            fake.junction(&p(folder), &p(r"D:\Documents"));
        }
    };
    env.fake.before_op(Op::Move, 0, swap(r"D:\Cache\a"));
    env.fake.before_op(Op::Truncate, 0, swap(r"D:\Cache\b"));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert!(report.done.is_empty(), "{:?}", report.done);
    assert_eq!(report.skipped.len(), 2, "{:?}", report.skipped);
    assert!(exists(&env, &p(r"D:\Documents\1.tmp")));
    assert_eq!(
        env.fake.file(&p(r"D:\Documents\2.log")).map(|f| f.size),
        Some(10)
    );
    assert!(!exists(&env, &engine.holding_dir().join("b1").join("2")));
}

/// A path spelled like its root is in it only when neither is there (an undo of the root's own
/// removal): `\\?\D:\Cache.` is another folder than `D:\Cache`, and isn't inside it.
#[test]
fn a_folder_spelled_like_its_root_is_compared_by_identity() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"\\?\D:\Cache."));
    let engine = env.open();
    let preview = engine.preview("Test", vec![in_root(r"\\?\D:\Cache.", r"D:\Cache")]);
    assert_eq!(
        preview.items()[0].action,
        Action::Refused(Refusal::NotInRoot)
    );
}

/// A `:` after the drive's names a stream: `file:name`, `file::$DATA` (the file's own content),
/// `folder::$INDEX_ALLOCATION` (the folder itself). Never a change's path or its root.
#[test]
fn a_path_that_names_a_stream_is_refused() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Cache"));
    let paths = [
        r"D:\Cache\file.txt:hidden",
        r"D:\Cache\file.txt::$DATA",
        r"D:\Cache\sub::$INDEX_ALLOCATION",
        r"\\?\D:\Cache\file.txt:hidden",
    ];
    for path in paths {
        env.fake.put_file(&p(path), 1);
    }
    let engine = env.open();
    let mut changes: Vec<Change> = paths.iter().map(|path| Change::remove(p(path))).collect();
    env.fake.put_file(&p(r"D:\Cache\a.tmp"), 1);
    changes.push(in_root(r"D:\Cache\a.tmp", r"D:\Cache::$INDEX_ALLOCATION"));
    let preview = engine.preview("Test", changes);
    for item in preview.items() {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::Stream),
            "{:?}",
            item.change
        );
    }
}

/// What the preview showed is pinned by identity: a file swapped for another of the same size
/// and time, or a folder for another folder, between the preview and the batch, is left alone.
#[test]
fn a_target_swapped_for_its_look_alike_after_the_preview_is_left_alone() {
    let env = Env::new();
    env.fake.put_file(&p(r"D:\Cache\a.tmp"), 10);
    env.fake.put_dir(&p(r"D:\Cache\old"));
    env.fake.put_dir(&p(r"D:\Cache\empty"));
    let mut engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::remove(p(r"D:\Cache\a.tmp")),
            Change::remove(p(r"D:\Cache\old")),
            Change::remove_empty_folder(p(r"D:\Cache\empty")),
        ],
    );
    assert!(preview.items().iter().all(|i| i.action == Action::Apply));
    // Another program puts others in their places: same size, same time.
    for (path, dir) in [
        (r"D:\Cache\a.tmp", false),
        (r"D:\Cache\old", true),
        (r"D:\Cache\empty", true),
    ] {
        env.fake.take_away(&p(path));
        if dir {
            env.fake.put_dir(&p(path));
        } else {
            env.fake.put_file(&p(path), 10);
        }
    }
    assert_eq!(
        env.fake.file(&p(r"D:\Cache\a.tmp")),
        preview.items()[0].old_path()
    );
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert!(report.done.is_empty(), "{report:?}");
    for (_, why) in &report.skipped {
        assert_eq!(why, "replaced since the preview: left untouched");
    }
    for path in [r"D:\Cache\a.tmp", r"D:\Cache\old", r"D:\Cache\empty"] {
        assert!(exists(&env, &p(path)), "{path}");
    }
}

/// The reviewer's probe: a file removed from `D:\Cache\a`, then, between the undo's last check
/// and its move, `D:\Cache\a` swapped for a junction to System32. The move back checks its
/// destination on the handles it opens: the file stays in the holding area, nothing lands in
/// System32, and the undo says it failed.
#[test]
fn an_undo_never_moves_through_a_junction_swapped_onto_its_destination() {
    let env = Env::new();
    let system32 = p(r"C:\Windows\System32");
    env.fake.put_dir(&system32);
    env.fake.put_dir(&p(r"D:\Cache"));
    env.fake.put_dir(&p(r"D:\Cache\a"));
    env.fake.put_file(&p(r"D:\Cache\a\version.dll"), 100);
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![in_root(r"D:\Cache\a\version.dll", r"D:\Cache")],
    );
    assert_eq!(report.done, vec![1]);
    let held = engine.holding_dir().join("b1").join("1");
    env.fake.before_op(Op::Move, 0, move |f| {
        f.take_away(&p(r"D:\Cache\a"));
        f.junction(&p(r"D:\Cache\a"), &p(r"C:\Windows\System32"));
    });
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert!(undo.undone.is_empty(), "{undo:?}");
    assert!(
        !exists(&env, &system32.join("version.dll")),
        "nothing in System32"
    );
    assert!(exists(&env, &held), "the file is still held");
    assert!(matches!(
        engine.batch(1).map(|b| &b.steps[&1].status),
        Some(Status::Done)
    ));
}

/// The program, or the person, removed the cleaned folder itself since: its files still come back, with the
/// folders they need, and nothing else is taken to be in a folder that is gone.
#[test]
fn files_come_back_into_a_cleaned_folder_that_is_gone() {
    let env = Env::new();
    let files = [r"D:\App\Cache\1.tmp", r"D:\App\Cache\sub\2.tmp"];
    env.fake.put_dir(&p(r"D:\App"));
    env.fake.put_dir(&p(r"D:\App\Cache"));
    env.fake.put_dir(&p(r"D:\App\Cache\sub"));
    for file in files {
        env.fake.put_file(&p(file), 5);
    }
    let clean = |file: &str| Change::Clean {
        path: p(file),
        root: p(r"D:\App\Cache"),
    };
    let mut engine = env.open();
    let preview = engine.preview("Test", files.map(clean).to_vec());
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2]);
    assert!(env.fake.take_away(&p(r"D:\App\Cache")));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    for file in files {
        assert_eq!(env.fake.file(&p(file)).map(|f| f.size), Some(5), "{file}");
    }
}

#[test]
fn a_missing_root_holds_only_what_is_written_below_it() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\App"));
    let engine = env.open();
    let action = |path: &str| {
        let preview = engine.preview("Test", vec![in_root(path, r"D:\App\Cache")]);
        preview.items()[0].action.clone()
    };
    for path in [r"D:\App\Cache\1.tmp", r"d:\app\CACHE\sub\1.tmp"] {
        assert_eq!(action(path), Action::Missing, "{path}");
    }
    let outside = [
        r"D:\App\Cache2\1.tmp",
        r"D:\App\1.tmp",
        r"D:\Other\Cache\1.tmp",
        r"\\?\D:\App\Cache.\1.tmp",
    ];
    for path in outside {
        assert_eq!(action(path), Action::Refused(Refusal::NotInRoot), "{path}");
    }
}
