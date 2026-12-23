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
