//! The caller is asked right before the first file of a set moves, and why a batch halted is a value.

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::*;
use crate::fake::Op;
use crate::journal::{Record, room};
use crate::system::ErrorKind;
use crate::{
    Action, Ask, EngineError, Halt, Left, MenuHide, Outcome, Refusal, RegValue, RunProgress,
    StartType, UndoOptions,
};

fn key() -> RegKey {
    hkcu(r"Software\Test")
}

fn text(s: &str) -> Option<RegValue> {
    Some(RegValue::sz(s))
}

fn file(n: u32) -> PathBuf {
    p(&format!(r"D:\Junk\{n}.tmp"))
}

/// Files 1 to `n`, to clean.
fn files(n: u32) -> (Env, Vec<Change>) {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let clean = |n| {
        env.fake.put_file(&file(n), 5);
        Change::Clean {
            path: file(n),
            root: p(r"D:\Junk"),
        }
    };
    let changes = (1..=n).map(clean).collect();
    (env, changes)
}

/// What happened, in its order.
type Log = Rc<RefCell<Vec<String>>>;

/// Says that it was let go, and after how many moves.
struct Lock(FakeSystem, Log, u32);

impl Drop for Lock {
    fn drop(&mut self) {
        let line = format!("{} let go after {}", self.2, moves(&self.0));
        self.1.borrow_mut().push(line);
    }
}

fn moves(fake: &FakeSystem) -> usize {
    fake.ops().iter().filter(|op| **op == Op::Move).count()
}

/// Notes each question; the sets that begin with one of `refused` stay.
struct Caller {
    fake: FakeSystem,
    log: Log,
    refused: Vec<u32>,
}

impl Caller {
    fn new(env: &Env, refused: &[u32]) -> Caller {
        Caller {
            fake: env.fake.clone(),
            log: Log::default(),
            refused: refused.to_vec(),
        }
    }
}

impl Ask for Caller {
    fn continue_without_restore_point(&mut self, _: &SysError) -> bool {
        true
    }

    fn before_set(&mut self, set: &[u32]) -> Result<Box<dyn Any>, (Left, String)> {
        let line = format!("{set:?} asked after {}", moves(&self.fake));
        self.log.borrow_mut().push(line);
        if self.refused.contains(&set[0]) {
            return Err((Left::InUse, "its program runs".to_owned()));
        }
        Ok(Box::new(Lock(self.fake.clone(), self.log.clone(), set[0])))
    }
}

/// Once for each set, with nothing between the answer and its first move, and what the caller holds
/// is let go before the next set is asked about.
#[test]
fn a_set_is_asked_about_right_before_its_first_move_and_held_to_its_last() {
    let (env, changes) = files(7);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let preview = preview.together(2, 3).together(4, 4).together(6, 7);
    let mut caller = Caller::new(&env, &[]);
    let report = engine.run(&preview, &mut caller).expect("batch runs");
    assert_eq!(report.done, (1..=7).collect::<Vec<u32>>());
    assert_eq!(
        *caller.log.borrow(),
        [
            "[2, 3] asked after 1",
            "2 let go after 3",
            "[4] asked after 3",
            "4 let go after 4",
            "[6, 7] asked after 5",
            "6 let go after 7",
        ]
    );
}

/// All of it stays, with the caller's reason, and everything else goes on.
#[test]
fn a_set_the_caller_refuses_stays_whole() {
    for at_once in [false, true] {
        let (env, changes) = files(5);
        let mut engine = env.open();
        let mut preview = engine.preview("Test", changes).together(2, 3);
        preview = preview.together(4, 4);
        if at_once {
            preview = preview.deleting_at_once();
        }
        let mut caller = Caller::new(&env, &[2]);
        let report = engine.run(&preview, &mut caller).expect("batch runs");
        assert_eq!(report.outcome, Outcome::Complete);
        assert_eq!(report.done, [1, 4, 5]);
        assert_eq!(report.left, [(2, Left::InUse), (3, Left::InUse)]);
        assert!(
            report
                .skipped
                .iter()
                .all(|(_, why)| why == "its program runs")
        );
        assert!([2, 3].iter().all(|n| exists(&env, &file(*n))));
        // It was asked once, not for each file, and nothing is held for it.
        assert_eq!(caller.log.borrow()[0], "[2, 3] asked after 1");
        assert_eq!(caller.log.borrow()[1], "[4] asked after 1");

        // The journal has it too: nothing is open, and an undo has nothing of it to do.
        let left = |r: &Record| {
            matches!(
                r,
                Record::Skipped {
                    seq: 2 | 3,
                    left: Some(Left::InUse),
                    ..
                }
            )
        };
        assert_eq!(env.journal().iter().filter(|r| left(r)).count(), 2);
        drop(engine);
        let mut engine = env.open();
        if !at_once {
            let undo = engine.undo_batch(1, UndoOptions::default());
            assert_eq!(undo.undone, [(1, 5), (1, 4), (1, 1)]);
            assert!((1..=5).all(|n| exists(&env, &file(n))));
        }
    }
}

/// A file of the set that is left before the first one moves keeps the others, whichever of the
/// engine's looks found it, and the caller isn't asked.
#[test]
fn a_part_of_the_set_that_stays_keeps_the_others_and_nobody_is_asked() {
    type Scene = fn(&FakeSystem);
    let scenes: [(&str, Scene); 2] = [
        ("between the two", |f| f.touch(&file(2), 9)),
        ("as the first of the batch moves", |f| {
            f.before_op(Op::Move, 0, |f| {
                f.take_away(&file(2));
            });
        }),
    ];
    for (name, scene) in scenes {
        let (env, changes) = files(4);
        let mut engine = env.open();
        let preview = engine.preview("Test", changes).together(2, 4);
        scene(&env.fake);
        let mut caller = Caller::new(&env, &[3]);
        let report = engine.run(&preview, &mut caller).expect("batch runs");
        assert!(caller.log.borrow().is_empty(), "{name}");
        assert_eq!(report.done, [1], "{name}");
        assert!([3, 4].iter().all(|n| exists(&env, &file(*n))), "{name}");
        // The journal says it of each, and for which of them the others stay.
        let reasons = reasons(&env);
        for n in [3, 4] {
            let why = &reasons[&n];
            assert!(
                why.starts_with("its set stays, for change 2: "),
                "{name}: {why}"
            );
        }
        assert!(!reasons[&2].starts_with("its set"), "{name}: {reasons:?}");
    }
}

/// Why each change was left, as the journal has it.
fn reasons(env: &Env) -> BTreeMap<u32, String> {
    let left = env.journal().into_iter().filter_map(|r| match r {
        Record::Skipped { seq, reason, .. } => Some((seq, reason)),
        _ => None,
    });
    left.collect()
}

/// The last of a set is found changed while the intents of the chunk are made up: the others have
/// none, and a key's copy saved for its undo isn't kept.
#[test]
fn a_set_that_stays_has_no_intents_and_leaves_no_copy() {
    let (env, mut changes) = files(2);
    env.fake.put_value(&key(), "x", RegValue::sz("old"));
    changes.insert(0, Change::DeleteKey { key: key() });
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(1, 3);
    assert_eq!(preview.to_apply().count(), 3);
    env.fake.touch(&file(2), 9);
    let mut caller = Caller::new(&env, &[]);
    let report = engine.run(&preview, &mut caller).expect("batch runs");
    assert_eq!((report.outcome, report.done), (Outcome::Complete, vec![]));
    assert!(caller.log.borrow().is_empty());
    let intent = |r: &Record| matches!(r, Record::Intent { .. });
    assert!(!env.journal().iter().any(intent));
    assert_eq!(reasons(&env).len(), 3);
    assert_eq!(env.fake.value(&key(), "x"), text("old"));
    let kept = std::fs::read_dir(env.dir().join("holding").join("b1"));
    assert_eq!(kept.expect("the batch's folder").count(), 0);
}

/// A key and a file, one set, and the file written to since the preview.
fn key_and_changed_file() -> (Env, Engine<FakeSystem>, Preview, PathBuf) {
    let (env, mut changes) = files(1);
    env.fake.put_value(&key(), "x", RegValue::sz("old"));
    changes.insert(0, Change::DeleteKey { key: key() });
    let engine = env.open();
    let preview = engine.preview("Test", changes).together(1, 2);
    env.fake.touch(&file(1), 9);
    let copy = env.dir().join("holding").join("b1").join("1.key.json");
    (env, engine, preview, copy)
}

/// The copy goes before the journal says that its key stays: cut off there, or when that can't be
/// written, no copy is left that no line tells of.
#[test]
fn a_copy_that_nothing_needs_goes_before_its_line() {
    let (env, mut engine, preview, copy) = key_and_changed_file();
    let seen = copy.clone();
    env.fake.before_op(Op::RestorePoint, 0, move |_| {
        assert!(seen.parent().expect("folder").is_dir());
        // The point's own line and the key's copy are written, the chunk's lines aren't.
        room::fail_after(2);
    });
    let ran = engine.run(&preview, &mut Caller::new(&env, &[]));
    assert!(matches!(ran, Err(EngineError::Poisoned)), "{ran:?}");
    assert!(reasons(&env).is_empty());
    assert!(!copy.exists());
}

/// Such a copy that couldn't be deleted is no sign of a lost line, also when something else removes the
/// key later and a power cut leaves zeros behind the journal's last line.
#[test]
fn a_copy_left_over_from_a_set_that_stayed_doesnt_close_the_engine() {
    let (env, mut engine, preview, copy) = key_and_changed_file();
    let kept = copy.clone();
    // What the engine saves of this key, as a removal of it alone has it.
    let (other, _) = files(0);
    other.fake.put_value(&key(), "x", RegValue::sz("old"));
    let mut saves = other.open();
    let alone = saves.preview("Test", vec![Change::DeleteKey { key: key() }]);
    let done = saves.run(&alone, &mut |_: &SysError| true).expect("runs");
    assert_eq!(done.done, [1]);
    let saved = other.dir().join("holding").join("b1").join("1.key.json");
    let saved = std::fs::read(saved).expect("the key's copy");

    engine
        .run(&preview, &mut Caller::new(&env, &[]))
        .expect("batch runs");
    assert_eq!(reasons(&env).len(), 2);
    drop(engine);
    std::fs::write(&kept, saved).expect("left over");
    env.fake.take_key(&key());
    let journal = env.dir().join(crate::journal::FILE);
    let mut all = std::fs::read(&journal).expect("journal");
    all.extend([0; 700]);
    std::fs::write(&journal, all).expect("zeros");
    let (_engine, recovery) = env.reopen();
    assert!(recovery.damage.is_empty(), "{:?}", recovery.damage);
}

/// The preview says it too, so that no page counts what will stay: in whatever order the caller
/// tells it what belongs together and what is too new.
#[test]
fn a_preview_of_a_set_with_one_that_cant_be_made_has_nothing_of_it_to_do() {
    let (env, changes) = files(6);
    env.fake.set_read_only(&file(3));
    env.fake.take_away(&file(5));
    let engine = env.open();
    let preview = engine.preview("Test", changes.clone()).together(2, 3);
    // 5 isn't there: that keeps nobody.
    let preview = preview.together(4, 6);
    let to_make = |p: &Preview| p.to_apply().map(|i| i.seq).collect::<Vec<_>>();
    assert_eq!(to_make(&preview), [1, 4, 6]);
    let its_set = Action::Refused(Refusal::ItsSet(3));
    assert_eq!(preview.items()[1].action, its_set);
    assert_eq!(preview.items()[1].left(), Some(Left::ItsSet));
    assert_eq!(preview.items()[2].left(), Some(Left::ReadOnly));

    // 6 was written to after the limit.
    let limit = std::time::UNIX_EPOCH;
    for set_first in [false, true] {
        let preview = engine.preview("Test", changes.clone());
        let preview = match set_first {
            true => preview.together(4, 6).settled_before(6, 6, limit),
            false => preview.settled_before(6, 6, limit).together(4, 6),
        };
        assert_eq!(to_make(&preview), [1, 2], "{set_first}");
        assert_eq!(preview.items()[3].left(), Some(Left::ItsSet), "{set_first}");
        assert_eq!(preview.items()[5].left(), Some(Left::Recent), "{set_first}");
    }
}

/// In use is seen only as a file is to move. The first of a set: nothing of it has moved, so all of it
/// stays, and what the caller holds is let go. A later one stays alone, and that is said.
#[test]
fn a_file_in_use_keeps_its_set_while_nothing_of_it_has_moved() {
    for (open, done, left) in [
        (2, vec![1, 5], vec![2, 3, 4]),
        (4, vec![1, 2, 3, 5], vec![4]),
    ] {
        let (env, changes) = files(5);
        let mut engine = env.open();
        let preview = engine.preview("Test", changes).together(2, 4);
        env.fake.open_elsewhere(&file(open));
        let mut caller = Caller::new(&env, &[]);
        let report = engine.run(&preview, &mut caller).expect("batch runs");
        assert_eq!(report.outcome, Outcome::Complete, "{open}");
        assert_eq!(report.done, done, "{open}");
        // Only the one that is in use says so: the others stay for it.
        let why = |n: &u32| match *n == open {
            true => (*n, Left::InUse),
            false => (*n, Left::ItsSet),
        };
        let whys: Vec<_> = left.iter().map(why).collect();
        assert_eq!(report.left, whys, "{open}");
        assert_eq!(
            reasons(&env).into_keys().collect::<Vec<_>>(),
            left,
            "{open}"
        );
        assert!(left.iter().all(|n| exists(&env, &file(*n))), "{open}");
        assert_eq!(caller.log.borrow().len(), 2, "{open}");
    }
}

/// The batch ends at a key whose copy can't be saved: what is of its set and was looked at before it stays.
#[test]
fn a_halt_before_the_first_move_leaves_nothing_of_the_set_made() {
    let (env, mut changes) = files(2);
    env.fake.put_value(&key(), "x", RegValue::sz("old"));
    changes.push(Change::DeleteKey { key: key() });
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(2, 3);
    // A folder is where the copy would be written.
    let copy = env.dir().join("holding").join("b1").join("3.key.json");
    env.fake.before_op(Op::RestorePoint, 0, move |_| {
        std::fs::create_dir_all(copy.join("full")).expect("folder");
    });
    let report = engine
        .run(&preview, &mut Caller::new(&env, &[]))
        .expect("batch runs");
    assert!(
        matches!(report.outcome, Outcome::Halted { at: 3, .. }),
        "{report:?}"
    );
    assert_eq!(report.done, [1]);
    assert!(exists(&env, &file(2)));
    assert!(reasons(&env)[&2].starts_with("its set stays, for change 3: "));
}

/// Nothing is asked, and so nothing held, for a set that isn't begun any more.
#[test]
fn after_a_stop_or_a_failure_no_set_is_asked_about() {
    let (env, changes) = files(3);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(2, 3);
    let progress = RunProgress::new();
    let stop = progress.clone();
    env.fake.before_op(Op::Move, 0, move |_| stop.stop());
    let mut caller = Caller::new(&env, &[]);
    let report = engine
        .run_with_progress(&preview, &mut caller, &progress)
        .expect("batch runs");
    assert_eq!((report.outcome, report.halt), (Outcome::Stopped, None));
    assert!(caller.log.borrow().is_empty());

    let (env, changes) = files(3);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(2, 3);
    env.fake.fail(Op::Move, 0, full());
    let mut caller = Caller::new(&env, &[]);
    let report = engine.run(&preview, &mut caller).expect("batch runs");
    assert!(matches!(report.outcome, Outcome::Halted { at: 1, .. }));
    assert!(caller.log.borrow().is_empty());
}

fn full() -> SysError {
    SysError::new(ErrorKind::Other, "there is no room").with_code(112)
}

/// Whichever write finds no room: the holding area's, the journal's, or a key's saved copy.
#[test]
fn a_full_drive_is_told_apart_from_any_other_failure() {
    let denied = SysError::new(ErrorKind::AccessDenied, "no").with_code(5);
    for (error, why) in [(full(), Halt::Full), (denied, Halt::Broke)] {
        let env = Env::new();
        let key = hkcu(r"Software\Test");
        env.fake.put_value(&key, "x", RegValue::dword(1));
        let mut engine = env.open();
        env.fake.fail(Op::DeleteValue, 0, error);
        let name = "x".to_owned();
        let report = run(&mut engine, vec![Change::DeleteValue { key, name }]);
        assert_eq!(report.halt, Some(why));
    }

    let (env, changes) = files(crate::CHUNK as u32 + 1);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    env.fake
        .before_op(Op::Move, crate::CHUNK - 1, |_| room::set(Some(0)));
    let report = engine.run(&preview, &mut yes);
    room::set(None);
    let report = report.expect("a report");
    assert_eq!(
        (report.done.len(), report.halt),
        (crate::CHUNK, Some(Halt::Full))
    );

    let env = Env::new();
    let key = hkcu(r"Software\Large");
    let large = RegValue::sz(&"x".repeat(200_000));
    env.fake.put_value(&key, "large", large);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    room::set(Some(50_000));
    let report = engine.run(&preview, &mut yes);
    room::set(None);
    let report = report.expect("a report");
    assert!(env.fake.key_exists(&key));
    assert_eq!(report.halt, Some(Halt::Full));

    // One that comes to its end has none.
    let (env, changes) = files(1);
    assert_eq!(run(&mut env.open(), changes).halt, None);
}

/// A caller that does something, and gives something, when it is asked.
struct Meanwhile<F>(F);

impl<F: FnMut(&[u32]) -> Box<dyn Any>> Ask for Meanwhile<F> {
    fn continue_without_restore_point(&mut self, _: &SysError) -> bool {
        true
    }

    fn before_set(&mut self, set: &[u32]) -> Result<Box<dyn Any>, (Left, String)> {
        Ok((self.0)(set))
    }
}

/// What another program writes while the caller takes its time is never written over, of any kind of
/// change, and the rest of the set stays with it.
#[test]
fn what_is_written_while_the_caller_answers_stays_and_the_set_with_it() {
    type Write = fn(&FakeSystem);
    let hide = MenuHide::LegacyDisable { verb: key() };
    let cases: [(Change, Write); 9] = [
        (
            Change::SetValue {
                key: key(),
                name: "x".into(),
                value: RegValue::sz("ours"),
            },
            |f| f.put_value(&hkcu(r"Software\Test"), "x", RegValue::sz("theirs")),
        ),
        (
            Change::DeleteValue {
                key: key(),
                name: "x".into(),
            },
            |f| f.put_value(&hkcu(r"Software\Test"), "x", RegValue::sz("theirs")),
        ),
        (
            Change::HideMenuEntry {
                label: "Entry".into(),
                hide,
            },
            |f| {
                f.put_value(
                    &hkcu(r"Software\Test"),
                    "LegacyDisable",
                    RegValue::sz("theirs"),
                )
            },
        ),
        (
            Change::ServiceStart {
                service: "Svc".into(),
                start: StartType::Disabled,
            },
            |f| f.put_service("Svc", StartType::Automatic),
        ),
        (
            Change::Task {
                task: r"\Test".into(),
                enabled: false,
            },
            |f| f.put_task(r"\Test", false),
        ),
        (
            Change::Clean {
                path: file(9),
                root: p(r"D:\Junk"),
            },
            |f| f.touch(&file(9), 77),
        ),
        (
            Change::Clean {
                path: file(9),
                root: p(r"D:\Junk"),
            },
            |f| {
                f.take_away(&file(9));
                f.put_file(&file(9), 77);
            },
        ),
        (Change::remove(file(9)), |f| f.touch(&file(9), 77)),
        (Change::DeleteKey { key: key() }, |f| {
            f.put_value(&hkcu(r"Software\Test"), "x", RegValue::sz("theirs"))
        }),
    ];
    // Whether it is the first of its set or the last.
    for ((change, write), at) in cases.into_iter().flat_map(|c| [(c.clone(), 0), (c, 1)]) {
        let name = format!("{change:?} at {at}");
        let (env, mut changes) = files(1);
        env.fake.put_file(&file(9), 5);
        env.fake.put_value(&key(), "x", RegValue::sz("old"));
        env.fake.put_service("Svc", StartType::Manual);
        env.fake.put_task(r"\Test", true);
        changes.insert(at, change);
        let mut engine = env.open();
        let preview = engine.preview("Test", changes).together(1, 2);
        assert_eq!(preview.to_apply().count(), 2, "{name}");
        let fake = env.fake.clone();
        let mut caller = Meanwhile(|set: &[u32]| {
            assert_eq!(set, [1, 2]);
            write(&fake);
            Box::new(()) as Box<dyn Any>
        });
        let before = env.fake.ops().len();
        let report = engine.run(&preview, &mut caller).expect("batch runs");
        assert_eq!(report.outcome, Outcome::Complete, "{name}");
        assert!(report.done.is_empty(), "{name}: {report:?}");
        let mut left = [(1, Left::ItsSet), (2, Left::ItsSet)];
        left[at].1 = Left::Changed;
        assert_eq!(report.left, left, "{name}");
        assert!(exists(&env, &file(1)), "{name}");
        let moved = |op: &Op| *op == Op::Move;
        assert!(!env.fake.ops()[before..].iter().any(moved), "{name}");
        // The journal says why, of the one that changed and of the one that stays for it.
        let reasons = env.journal().into_iter().filter_map(|r| match r {
            Record::Skipped { reason, .. } => Some(reason),
            _ => None,
        });
        let reasons: Vec<String> = reasons.collect();
        assert_eq!(reasons.len(), 2, "{name}: {reasons:?}");
        assert!(
            reasons[1 - at].starts_with(&format!("its set stays, for change {}: ", at + 1)),
            "{name}: {reasons:?}"
        );
        assert!(!reasons[at].starts_with("its set"), "{name}: {reasons:?}");
        // Exactly what the other program wrote is there.
        let is = |value: &str| env.fake.value(&key(), value);
        match name.split([' ', '{']).next() {
            Some("SetValue" | "DeleteValue" | "DeleteKey") => assert_eq!(is("x"), text("theirs")),
            Some("HideMenuEntry") => assert_eq!(is("LegacyDisable"), text("theirs")),
            Some("ServiceStart") => {
                assert_eq!(env.fake.service("Svc"), Some(StartType::Automatic));
            }
            Some("Task") => assert_eq!(env.fake.task(r"\Test"), Some(false)),
            _ => assert_eq!(env.fake.file(&file(9)).map(|f| f.size), Some(77)),
        }
    }
}

/// After the first move there is no question any more: a file that is written to then stays alone.
#[test]
fn a_file_written_to_after_the_first_move_stays_alone() {
    let (env, changes) = files(3);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(1, 3);
    env.fake.after_op(Op::Move, 0, |f| f.touch(&file(2), 88));
    let report = engine
        .run(&preview, &mut Caller::new(&env, &[]))
        .expect("batch runs");
    assert_eq!(report.done, [1, 3]);
    assert_eq!(report.left, [(2, Left::Changed)]);
    assert!(exists(&env, &file(2)));
}

/// Panics when it is let go.
struct Trap;

impl Drop for Trap {
    fn drop(&mut self) {
        panic!("let go");
    }
}

/// The engine does nothing more after a panic in the caller's code, and the next opening finds what
/// was made: nothing of the set, or all of it.
#[test]
fn a_panic_of_the_caller_closes_the_engine() {
    for (as_it_is_let_go, last) in [(false, false), (true, false), (true, true)] {
        let (env, changes) = files(if last { 3 } else { 4 });
        let mut engine = env.open();
        let preview = engine.preview("Test", changes).together(2, 3);
        let mut caller = Meanwhile(|_: &[u32]| -> Box<dyn Any> {
            assert!(as_it_is_let_go, "asked");
            Box::new(Trap)
        });
        let ran = catch_unwind(AssertUnwindSafe(|| engine.run(&preview, &mut caller)));
        assert!(ran.is_err());

        let journal = env.journal().len();
        let ops = env.fake.ops().len();
        let again = engine.preview("Again", vec![]);
        assert!(matches!(
            engine.run(&again, &mut yes),
            Err(EngineError::Poisoned)
        ));
        assert!(
            engine
                .undo_batch(1, UndoOptions::default())
                .undone
                .is_empty()
        );
        assert!(engine.purge_batch(1).is_err());
        assert_eq!((env.journal().len(), env.fake.ops().len()), (journal, ops));
        drop(engine);

        let (mut engine, _) = env.reopen();
        let there = |n: u32| exists(&env, &file(n));
        assert_eq!((there(2), there(3)), (!as_it_is_let_go, !as_it_is_let_go));
        assert!(!there(1) && (last || there(4)));
        engine.undo_batch(1, UndoOptions::default());
        assert!((1..=3).all(there));
    }
}

/// A stop while the caller works comes after the set, never inside it.
#[test]
fn a_stop_while_the_caller_answers_is_heard_after_the_set() {
    let (env, changes) = files(6);
    let mut engine = env.open();
    let preview = engine.preview("Test", changes);
    let preview = preview.together(2, 3).together(4, 5);
    let progress = RunProgress::new();
    let stop = progress.clone();
    let mut asked = Vec::new();
    let mut caller = Meanwhile(|set: &[u32]| {
        asked.push(set.to_vec());
        stop.stop();
        Box::new(()) as Box<dyn Any>
    });
    let report = engine
        .run_with_progress(&preview, &mut caller, &progress)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Stopped);
    assert_eq!(report.done, [1, 2, 3]);
    assert_eq!(asked, [[2, 3]]);
    assert!([4, 5, 6].iter().all(|n| exists(&env, &file(*n))));
}

/// Registry entries are asked about like files, and refused like them. The journal has the intents of
/// the whole chunk at that moment, and no outcome yet, not even of what was made before.
#[test]
fn a_set_of_registry_entries_is_asked_about_with_its_intents_on_the_disk() {
    let key = hkcu(r"Software\Test");
    for refuse in [false, true] {
        let env = Env::new();
        let mut changes = Vec::new();
        for name in ["a", "b", "c"] {
            env.fake.put_value(&key, name, RegValue::sz(name));
            changes.push(Change::DeleteValue {
                key: key.clone(),
                name: name.into(),
            });
        }
        let mut engine = env.open();
        let preview = engine.preview("Test", changes).together(2, 3);
        if refuse {
            let mut caller = Caller::new(&env, &[2]);
            let report = engine.run(&preview, &mut caller).expect("batch runs");
            assert_eq!(report.done, [1]);
            assert_eq!(report.left, [(2, Left::InUse), (3, Left::InUse)]);
        } else {
            let mut seen = Vec::new();
            let mut caller = Meanwhile(|_: &[u32]| {
                seen = env.journal();
                Box::new(()) as Box<dyn Any>
            });
            let report = engine.run(&preview, &mut caller).expect("batch runs");
            assert_eq!(report.done, [1, 2, 3]);
            let intents = seen.iter().filter_map(|r| match r {
                Record::Intent { seq, .. } => Some(*seq),
                _ => None,
            });
            assert_eq!(intents.collect::<Vec<u32>>(), [1, 2, 3]);
            assert!(matches!(seen.last(), Some(Record::Intent { seq: 3, .. })));
        }
        let there = |name: &str| env.fake.value(&key, name).is_some();
        assert_eq!(
            (there("a"), there("b"), there("c")),
            (false, refuse, refuse)
        );
        engine.undo_batch(1, UndoOptions::default());
        assert!(["a", "b", "c"].into_iter().all(there));
    }
}
