//! The whole way on a made-up PC, with a stand-in for Windows: no program is ever started.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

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
    fn wait(&mut self, _: Duration) -> Stands {
        self.0.map_or(Stands::Unseen, Stands::Closed)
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
    // The entry goes while the uninstaller is being started.
    struct Removes<'a>(&'a FakePc);
    struct Waits;
    impl Open for Waits {
        fn wait(&mut self, _: Duration) -> Stands {
            Stands::Closed(0)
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

/// An uninstaller that stays open for as many looks as `there` has letters, and closes then with 0.
/// At each look the entry is there (`+`), away (`-`) or can't be read (`?`). What was told, and at
/// which look; after `hears` pieces of news nobody listens.
fn stays(there: &str, hears: usize) -> Vec<(usize, News)> {
    struct Stays {
        pc: Rc<FakePc>,
        there: String,
        look: Rc<Cell<usize>>,
    }
    impl Open for Stays {
        fn wait(&mut self, most: Duration) -> Stands {
            assert_eq!(most, PAUSE);
            let Some(now) = self.there.chars().nth(self.look.get()) else {
                return Stands::Closed(0);
            };
            self.look.set(self.look.get() + 1);
            let path = format!(r"{UNINSTALL}\x");
            self.pc.restore(Hive::Machine, &path);
            self.pc.lock(Hive::Machine, &path, now == '?');
            if now == '-' {
                self.pc.forget(Hive::Machine, &path);
            }
            Stands::Open
        }
    }
    struct Starts(Rc<FakePc>, String, Rc<Cell<usize>>);
    impl Starter for Starts {
        fn start(&self, _: &Start) -> Result<Box<dyn Open>, Not> {
            Ok(Box::new(Stays {
                pc: self.0.clone(),
                there: self.1.clone(),
                look: self.2.clone(),
            }))
        }
    }
    let (pc, look) = (Rc::new(installed(COMMAND)), Rc::new(Cell::new(0)));
    let told = RefCell::new(Vec::new());
    let tell = |n| {
        told.borrow_mut().push((look.get(), n));
        told.borrow().len() < hears
    };
    let starts = Starts(pc.clone(), there.into(), look.clone());
    go(yes(), here(), &*pc, &starts, &|_| {}, &tell);
    let mut told = told.into_inner();
    told.retain(|(_, n)| *n != News::Looking);
    told
}

fn closed(listed: bool) -> News {
    News::Closed {
        listed: Some(listed),
        code: Some(0),
    }
}

/// An uninstaller that stays open after its program went: told once, after half a minute.
#[test]
fn a_program_that_is_gone_is_told_while_its_uninstaller_is_open() {
    let there = format!("++{}", "-".repeat(3 * AWAY));
    let all = there.len();
    let want = [
        (0, News::Open),
        (2 + AWAY, News::Gone),
        (all, closed(false)),
    ];
    assert_eq!(stays(&there, ALL), want);
    // Closed before that: only its end is told.
    let there = "-".repeat(AWAY - 1);
    assert_eq!(
        stays(&there, ALL),
        [(0, News::Open), (AWAY - 1, closed(false))]
    );
    // Nobody listens any more: nothing is looked at after that.
    let there = "-".repeat(3 * AWAY);
    assert_eq!(stays(&there, 2), [(0, News::Open), (AWAY, News::Gone)]);
}

/// An entry that is only written anew is away for a moment, however often: it isn't told as gone.
/// Neither is one that couldn't be read in between: the looks count only in a row.
#[test]
fn an_entry_that_is_away_for_a_moment_isnt_gone() {
    let short = "-".repeat(AWAY - 1);
    for there in [
        format!("+{short}+{short}+"),
        format!("{short}?{short}+"),
        "?".repeat(3 * AWAY) + "+",
    ] {
        let want = [(0, News::Open), (there.len(), closed(true))];
        assert_eq!(stays(&there, ALL), want, "{there}");
    }
}

/// A program that comes back after it was told as gone, as with an update, is told as open again.
/// An entry that can't be read then says nothing new.
#[test]
fn a_program_that_comes_back_is_told() {
    let away = "-".repeat(AWAY);
    let there = format!("{away}?+{away}+");
    let want = [
        (0, News::Open),
        (AWAY, News::Gone),
        (AWAY + 2, News::Open),
        (2 * AWAY + 2, News::Gone),
        (2 * AWAY + 3, News::Open),
        (there.len(), closed(true)),
    ];
    assert_eq!(stays(&there, ALL), want);
}
