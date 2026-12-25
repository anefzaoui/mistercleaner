//! The whole way on a made-up PC, with a stand-in for Windows: no program is ever started.

use std::cell::{Cell, RefCell};
use std::path::Path;

use super::super::super::Hive;
use super::super::super::fake::FakePc;
use super::super::start::start;
use super::super::{UNINSTALL, programs};
use super::*;

const COMMAND: &str = r#""C:\Example\un.exe" /x"#;

fn empty() -> FakePc {
    FakePc::new().file(r"C:\Example\un.exe")
}

fn installed(command: &str) -> FakePc {
    let path = format!(r"{UNINSTALL}\x");
    empty()
        .text(Hive::Machine, &path, "DisplayName", "Example")
        .text(Hive::Machine, &path, "UninstallString", command)
}

fn unread() -> FakePc {
    installed(COMMAND).refuse(Hive::Machine, &format!(r"{UNINSTALL}\x"))
}

fn here() -> Here<'static> {
    Here {
        windows: Path::new(r"C:\Windows"),
        raised: None,
    }
}

fn yes() -> Yes {
    let pc = installed(COMMAND);
    let program = programs(&pc).programs.remove(0);
    let start = start(&program, here(), &pc).unwrap();
    Question { program, start }.yes()
}

/// Windows' part, made up: what was started, and how that ends.
struct StandIn {
    started: RefCell<Vec<String>>,
    answer: Result<Option<u32>, Not>,
}

struct Ends(Option<u32>);

impl Open for Ends {
    fn closed(&mut self) -> Option<u32> {
        self.0
    }
}

impl Starter for StandIn {
    fn start(&self, what: &Start) -> Result<Box<dyn Open>, Not> {
        self.started.borrow_mut().push(what.command());
        self.answer
            .map(|code| Box::new(Ends(code)) as Box<dyn Open>)
    }
}

/// Runs the yes on `pc`: what was started, what was told, and how many rests there were. After
/// `hears` pieces of news nobody listens.
fn run(
    pc: &FakePc,
    answer: Result<Option<u32>, Not>,
    hears: usize,
) -> (Vec<String>, Vec<News>, usize) {
    let stand_in = StandIn {
        started: RefCell::default(),
        answer,
    };
    let (told, rests) = (RefCell::new(Vec::new()), Cell::new(0));
    let tell = |n| {
        told.borrow_mut().push(n);
        told.borrow().len() < hears
    };
    let rest = |_| rests.set(rests.get() + 1);
    go(yes(), here(), pc, &stand_in, &rest, &tell);
    (
        stand_in.started.into_inner(),
        told.into_inner(),
        rests.get(),
    )
}

const ALL: usize = usize::MAX;

#[test]
fn a_program_that_is_gone_is_told_once_its_uninstaller_has_closed() {
    // The entry goes while the uninstaller is open: the made-up PC changes in `closed`.
    struct Removes<'a>(&'a FakePc);
    struct Waits;
    impl Open for Waits {
        fn closed(&mut self) -> Option<u32> {
            Some(0)
        }
    }
    impl Starter for Removes<'_> {
        fn start(&self, _: &Start) -> Result<Box<dyn Open>, Not> {
            self.0.forget(Hive::Machine, &format!(r"{UNINSTALL}\x"));
            Ok(Box::new(Waits))
        }
    }
    let pc = installed(COMMAND);
    let told = RefCell::new(Vec::new());
    let tell = |n| {
        told.borrow_mut().push(n);
        true
    };
    let rest = |_| panic!("nothing is left to wait for");
    go(yes(), here(), &pc, &Removes(&pc), &rest, &tell);
    let gone = News::Closed {
        listed: Some(false),
        code: Some(0),
    };
    assert_eq!(told.into_inner(), [News::Open, gone]);
}

/// Exactly what the question showed is started, once.
#[test]
fn a_yes_starts_what_was_asked_once() {
    let (started, told, rests) = run(&installed(COMMAND), Ok(Some(1602)), ALL);
    assert_eq!(started, [COMMAND]);
    let still = News::Closed {
        listed: Some(true),
        code: Some(1602),
    };
    assert_eq!(told[..2], [News::Open, still]);
    // Still there: looked at for ten minutes, and then no more.
    assert_eq!((told.len(), rests), (2 + LOOKS, LOOKS));
    assert!(told[2..].iter().all(|n| *n == News::Looking));
}

/// What changed between the question and the yes is never started.
#[test]
fn a_yes_to_something_else_starts_nothing() {
    for (pc, why) in [
        (installed(r#""C:\Example\un.exe" /all"#), Cant::Changed),
        (empty(), Cant::Gone),
        (unread(), Cant::EntryUnread),
    ] {
        let (started, told, _) = run(&pc, Ok(Some(0)), ALL);
        assert!(started.is_empty(), "{why:?}: {started:?}");
        assert_eq!(told, [News::Not(Not::Cant(why))]);
    }
}

/// A start that Windows, or the person at Windows' question, refused is told, and nothing waits.
#[test]
fn a_start_that_failed_is_told() {
    for why in [Not::Refused, Not::Failed(5), Not::Closed] {
        let (started, told, rests) = run(&installed(COMMAND), Err(why), ALL);
        assert_eq!(started.len(), 1);
        assert_eq!((told, rests), (vec![News::Not(why)], 0));
    }
}

/// Once the window is gone nothing is looked at any more.
#[test]
fn nobody_listening_ends_the_looking() {
    let (_, told, rests) = run(&installed(COMMAND), Ok(None), 4);
    assert_eq!((told.len(), rests), (4, 2));
}

/// An entry that goes, or can't be read, after the uninstaller has closed is told when it is seen.
#[test]
fn a_change_after_the_end_is_told() {
    let path = format!(r"{UNINSTALL}\x");
    let pc = installed(COMMAND);
    let stand_in = StandIn {
        started: RefCell::default(),
        answer: Ok(Some(0)),
    };
    let (told, rests) = (RefCell::new(Vec::new()), Cell::new(0));
    let tell = |n| {
        told.borrow_mut().push(n);
        true
    };
    let rest = |_| {
        rests.set(rests.get() + 1);
        if rests.get() == 3 {
            pc.forget(Hive::Machine, &path);
        }
    };
    go(yes(), here(), &pc, &stand_in, &rest, &tell);
    let closed = |listed| News::Closed {
        listed,
        code: Some(0),
    };
    let want = [
        News::Open,
        closed(Some(true)),
        News::Looking,
        News::Looking,
        closed(Some(false)),
    ];
    assert_eq!(told.into_inner(), want);
}
