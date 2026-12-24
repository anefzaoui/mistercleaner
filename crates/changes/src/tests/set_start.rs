//! The caller is asked right before the first file of a set moves, and why a batch halted is a value.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::fake::Op;
use crate::journal::{Record, room};
use crate::system::ErrorKind;
use crate::{Ask, Halt, Left, Outcome, RegValue, RunProgress, UndoOptions};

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

/// A file of the set that is left before the first one moves isn't named: the caller sees that it is
/// only a part, whichever of the engine's looks found it.
#[test]
fn a_caller_sees_that_a_part_of_the_set_stays_already() {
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
        assert_eq!(caller.log.borrow()[0], "[3, 4] asked after 1", "{name}");
        assert_eq!(report.done, [1], "{name}");
        assert!([3, 4].iter().all(|n| exists(&env, &file(*n))), "{name}");
    }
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
