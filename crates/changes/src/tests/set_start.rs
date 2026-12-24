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
