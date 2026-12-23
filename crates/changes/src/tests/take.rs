//! A file to clean is taken by one handle, as the preview saw it or not at all.

use super::*;
use crate::fake::{Op, PLAIN_SDDL};
use crate::{Action, Left, Outcome, Refusal, Status, UndoOptions};

const FILE: &str = r"D:\Junk\1.tmp";

fn clean() -> Change {
    Change::Clean {
        path: p(FILE),
        root: p(r"D:\Junk"),
    }
}

fn with_file() -> Env {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    env.fake.put_file(&p(FILE), 5);
    env
}

fn go(engine: &mut Engine<FakeSystem>, preview: &Preview) -> BatchReport {
    engine.run(preview, &mut yes).expect("batch runs")
}

fn held(env: &Env) -> PathBuf {
    env.dir().join(crate::HOLDING).join("b1").join("1")
}

/// A file whose size and write time are the same, but that was changed some other way (its rights,
/// its name, a stream, a time set back), isn't the one the person saw.
#[test]
fn a_file_changed_in_any_way_since_the_preview_stays() {
    type Scene = fn(&FakeSystem);
    let scenes: [(&str, Scene); 2] = [
        ("between the two", |f| f.stir(&p(FILE))),
        ("at the last moment", |f| {
            f.before_op(Op::Move, 0, |f| f.stir(&p(FILE)));
        }),
    ];
    for (name, scene) in scenes {
        let env = with_file();
        let mut engine = env.open();
        let preview = engine.preview("Clean", vec![clean()]);
        scene(&env.fake);
        let report = go(&mut engine, &preview);
        assert_eq!(report.left, vec![(1, Left::Changed)], "{name}");
        assert!(
            exists(&env, &p(FILE)) && !exists(&env, &held(&env)),
            "{name}"
        );
    }
}

/// Its rights are in the journal before it moves: other ones by then aren't the ones an undo would
/// give back.
#[test]
fn a_file_whose_rights_changed_after_the_journal_took_them_stays() {
    let env = with_file();
    let mut engine = env.open();
    env.fake.before_op(Op::Move, 0, |f| {
        f.set_security(&p(FILE), "O:BAD:(A;;FR;;;WD)");
    });
    let report = run(&mut engine, vec![clean()]);
    assert_eq!(report.left, vec![(1, Left::Changed)]);
    assert!(exists(&env, &p(FILE)));
}

#[test]
fn a_file_open_in_a_program_stays() {
    let env = with_file();
    env.fake.open_elsewhere(&p(FILE));
    let mut engine = env.open();
    let report = run(&mut engine, vec![clean()]);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.left, vec![(1, Left::InUse)]);
    assert!(exists(&env, &p(FILE)));
}

/// The preview says it already, so the number on the button is right.
#[test]
fn a_read_only_file_and_one_in_the_cloud_are_never_offered() {
    type Mark = fn(&FakeSystem);
    let marks: [(Mark, Refusal, Left); 2] = [
        (
            |f| f.set_read_only(&p(FILE)),
            Refusal::ReadOnly,
            Left::ReadOnly,
        ),
        (|f| f.keep_in_cloud(&p(FILE)), Refusal::Cloud, Left::Cloud),
    ];
    for (mark, refusal, left) in marks {
        let env = with_file();
        mark(&env.fake);
        let mut engine = env.open();
        let preview = engine.preview("Clean", vec![clean()]);
        assert_eq!(preview.items()[0].action, Action::Refused(refusal));
        assert_eq!(preview.items()[0].left(), Some(left));
        let report = go(&mut engine, &preview);
        assert!(report.done.is_empty() && exists(&env, &p(FILE)));
        // Marked only after the preview: it changed.
        let env = with_file();
        let mut engine = env.open();
        let preview = engine.preview("Clean", vec![clean()]);
        mark(&env.fake);
        let report = go(&mut engine, &preview);
        assert_eq!(report.left, vec![(1, Left::Changed)]);
    }
}

/// A second name made while the file is being locked: the rights are the other name's too, so it
/// gets its own back, and the undo works as ever.
#[test]
fn a_name_made_during_the_lock_keeps_its_rights() {
    let env = with_file();
    let mut engine = env.open();
    let (from, other) = (held(&env), p(r"D:\Junk\other.tmp"));
    let made = other.clone();
    env.fake
        .before_op(Op::SetSecurity, 0, move |f| f.hard_link(&from, &made));
    let report = run(&mut engine, vec![clean()]);
    assert_eq!(report.done, vec![1]);
    assert_eq!(env.fake.security(&other).as_deref(), Some(PLAIN_SDDL));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.security(&p(FILE)).as_deref(), Some(PLAIN_SDDL));
}

/// The same, and the rights can't be given back: the change says that it is half made, and its
/// undo gives both names their rights.
#[test]
fn rights_that_cant_be_given_back_come_with_the_undo() {
    let env = with_file();
    let mut engine = env.open();
    let (from, other) = (held(&env), p(r"D:\Junk\other.tmp"));
    let made = other.clone();
    env.fake
        .before_op(Op::SetSecurity, 0, move |f| f.hard_link(&from, &made));
    let denied = SysError::new(crate::ErrorKind::AccessDenied, "access denied").with_code(5);
    env.fake.fail(Op::SetSecurity, 1, denied);
    let report = run(&mut engine, vec![clean()]);
    assert!(report.done.is_empty(), "{report:?}");
    let status = engine.batch(1).expect("batch").steps[&1].status.clone();
    assert_eq!(status, Status::Failed { partial: true });
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undo");
    for name in [p(FILE), other] {
        assert_eq!(env.fake.security(&name).as_deref(), Some(PLAIN_SDDL));
    }
}

/// Windows reads `1.tmp.` and `1.tmp ` as `1.tmp`: a list that names one of them so would send its
/// twin away. It stays, and so do files in a folder named so; by its `\\?\` path the very file goes.
#[test]
fn a_name_windows_reads_as_another_never_sends_its_twin_away() {
    const TWIN: &str = r"\\?\D:\Junk\1.tmp.";
    let env = with_file();
    env.fake.put_file(&p(TWIN), 7);
    env.fake.put_dir(&p(r"D:\Junk\Cache"));
    env.fake.put_file(&p(r"D:\Junk\Cache\2.tmp"), 5);
    let mut engine = env.open();
    let named = |path: &str| Change::Clean {
        path: p(path),
        root: p(r"D:\Junk"),
    };
    let odd = [
        r"D:\Junk\1.tmp.",
        r"D:\Junk\1.tmp ",
        r"D:\Junk\Cache.\2.tmp",
    ];
    let preview = engine.preview("Test", odd.map(named).to_vec());
    for item in preview.items() {
        assert_eq!(item.action, Action::Refused(Refusal::ReadAsAnother));
    }
    let twin = Change::Clean {
        path: p(TWIN),
        root: p(r"\\?\D:\Junk"),
    };
    let preview = engine.preview("Test", vec![twin]);
    assert_eq!(go(&mut engine, &preview).done, vec![1]);
    assert!(exists(&env, &p(FILE)) && !exists(&env, &p(TWIN)));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert!(exists(&env, &p(FILE)) && exists(&env, &p(TWIN)));
}

/// Recorded before such a path was refused, the file that went was the twin: it still comes back.
#[test]
fn what_was_recorded_under_such_a_name_still_goes_back() {
    let env = with_file();
    let mut engine = env.open();
    let before = env.fake.snapshot();
    let preview = engine.preview("Test", vec![clean()]);
    assert_eq!(go(&mut engine, &preview).done, vec![1]);
    drop(engine);
    super::holding::forge(&env, |lines| {
        for line in lines.iter_mut().filter(|l| l["t"] == "intent") {
            let text = line.to_string().replace("1.tmp\"", "1.tmp.\"");
            assert_ne!(text, line.to_string());
            *line = serde_json::from_str(&text).expect("line");
        }
    });
    let mut engine = env.open();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// Sorted as a file by itself, it may have become a database since, or its size told nothing: what
/// belongs to it would stay behind. How it starts is looked at again as it is moved, in a set too
/// (a browser's file is a set of its own), unless it was handed over as a database.
#[test]
fn a_file_that_starts_like_a_database_stays_unless_it_is_known_for_one() {
    use crate::fake::Head;
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let file = |n: u32| p(&format!(r"D:\Junk\{n}.tmp"));
    let heads = [
        Head::Plain,
        Head::Database,
        Head::Unreadable,
        Head::Database,
        Head::Unreadable,
        Head::Database,
        Head::Plain,
    ];
    let mut changes = Vec::new();
    for (n, head) in (1..).zip(heads) {
        env.fake.put_file(&file(n), 5);
        env.fake.starts(&file(n), head);
        changes.push(Change::Clean {
            path: file(n),
            root: p(r"D:\Junk"),
        });
    }
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    // 4 and 5 are sets of one file; 6 and 7 are a database and its log.
    let preview = preview.together(4, 4).together(5, 5).together(6, 7);
    let report = go(&mut engine, &preview.known_database(6, 7));
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 6, 7]);
    let left = [Left::Changed, Left::Refused, Left::Changed, Left::Refused];
    assert_eq!(report.left, (2..).zip(left).collect::<Vec<_>>());
    for n in 1..=7 {
        assert_eq!(exists(&env, &file(n)), !report.done.contains(&n), "{n}");
    }
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert!((1..=7).all(|n| exists(&env, &file(n))));
}

/// The list says "a file": a folder in its place, by the preview or after it, would go with all that is
/// in it. It stays, and what is in it.
#[test]
fn a_folder_in_a_files_place_stays_with_what_is_in_it() {
    let swap = |f: &FakeSystem| {
        f.take_away(&p(FILE));
        f.put_dir(&p(FILE));
        f.put_file(&p(FILE).join("kept.txt"), 7);
    };
    for (name, when) in [
        ("before the preview", 0),
        ("after it", 1),
        ("last moment", 2),
    ] {
        let env = with_file();
        let mut engine = env.open();
        if when == 0 {
            swap(&env.fake);
        }
        let preview = engine.preview("Clean", vec![clean()]);
        let want = match when {
            0 => Action::Refused(Refusal::NotAFile),
            _ => Action::Apply,
        };
        assert_eq!(preview.items()[0].action, want, "{name}");
        match when {
            1 => swap(&env.fake),
            2 => env.fake.before_op(Op::Move, 0, swap),
            _ => {}
        }
        let report = go(&mut engine, &preview);
        assert!(report.done.is_empty(), "{name}: {report:?}");
        assert!(exists(&env, &p(FILE).join("kept.txt")), "{name}");
    }
}

/// The same where the folder can't be told from the file by its number, nor by what the preview recorded:
/// it comes just as the preview has looked at the file, or it has the file's own number. Only the move of
/// the very file that was seen leaves it.
#[test]
fn a_folder_that_passes_for_the_file_stays_too() {
    for in_the_preview in [true, false] {
        let env = with_file();
        let mut engine = env.open();
        let swap = |f: &FakeSystem| {
            f.take_away(&p(FILE));
            f.put_dir(&p(FILE));
            f.put_file(&p(FILE).join("kept.txt"), 7);
        };
        let turn = |f: &FakeSystem| {
            f.turn_into_folder(&p(FILE));
            f.put_file(&p(FILE).join("kept.txt"), 7);
        };
        if in_the_preview {
            env.fake.after_op(Op::Look, 0, swap);
        }
        let preview = engine.preview("Clean", vec![clean()]);
        let item = &preview.items()[0];
        assert_eq!(item.action, Action::Apply);
        assert_eq!(item.old_path().map(|i| i.dir), Some(in_the_preview));
        if !in_the_preview {
            env.fake.before_op(Op::Move, 0, turn);
        }
        let report = go(&mut engine, &preview);
        assert!(report.done.is_empty(), "{report:?}");
        assert_eq!(report.left, vec![(1, Left::Changed)]);
        assert!(exists(&env, &p(FILE).join("kept.txt")));
        assert!(engine.stray_items().is_empty());
    }
}

/// The item's limit holds on the file as the engine finds it, not only as Analyze did: made, written or
/// changed in any way after it, or without one of the dates, it stays; each change has its own limit.
#[test]
fn a_file_changed_after_its_limit_stays() {
    use std::time::Duration;
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let limit = env.fake.now() - Duration::from_secs(86_400);
    let old = limit - Duration::from_secs(5);
    let new = limit + Duration::from_millis(1);
    let none = std::time::UNIX_EPOCH - Duration::from_secs(11_644_473_600);
    let dates = [
        [old, old, old],
        [limit, limit, limit],
        [new, old, old],
        [old, new, old],
        [old, old, new],
        [none, old, old],
        [old, none, old],
        [old, old, none],
        // Beyond the limit's changes.
        [new, new, new],
    ];
    let file = |n: u32| p(&format!(r"D:\Junk\{n}.tmp"));
    let mut changes = Vec::new();
    for (n, dates) in (1..).zip(dates) {
        env.fake.put_file(&file(n), 5);
        env.fake.dated(&file(n), dates);
        changes.push(Change::Clean {
            path: file(n),
            root: p(r"D:\Junk"),
        });
    }
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).settled_before(1, 8, limit);
    for item in &preview.items()[2..8] {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::Recent),
            "{}",
            item.seq
        );
    }
    assert_eq!(Left::from(&Refusal::Recent), Left::Recent);
    let report = go(&mut engine, &preview);
    assert_eq!(report.done, vec![1, 2, 9], "{report:?}");
}

/// Written after the preview, its dates set back to old ones: the time of any change tells.
#[test]
fn a_file_written_after_the_preview_with_its_dates_set_back_stays() {
    use std::time::Duration;
    let env = with_file();
    let old = env.fake.now() - Duration::from_secs(10 * 86_400);
    env.fake.dated(&p(FILE), [old; 3]);
    let mut engine = env.open();
    let limit = env.fake.now() - Duration::from_secs(86_400);
    let preview = engine
        .preview("Test", vec![clean()])
        .settled_before(1, 1, limit);
    assert_eq!(preview.items()[0].action, Action::Apply);
    let now = env.fake.now();
    env.fake
        .before_op(Op::Move, 0, move |f| f.dated(&p(FILE), [old, old, now]));
    let report = go(&mut engine, &preview);
    assert_eq!(report.left, vec![(1, Left::Changed)]);
    assert!(exists(&env, &p(FILE)));
}
