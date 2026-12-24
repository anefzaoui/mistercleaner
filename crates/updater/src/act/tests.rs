//! Updates against a made-up winget.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::*;
use crate::list::Program;

/// What the made-up winget does with one program.
#[derive(Clone)]
struct Made {
    /// What is installed, before and after its update.
    now: Result<Installed, i32>,
    then: Result<Installed, i32>,
    answer: Result<Answer, NoAnswer>,
}

#[derive(Default)]
struct Fake {
    programs: RefCell<HashMap<String, Made>>,
    /// What it was asked to install, in order.
    asked: RefCell<Vec<(String, String)>>,
}

impl Winget for Fake {
    fn installed(&self, id: &str) -> Result<Installed, i32> {
        self.programs.borrow()[id].now.clone()
    }
    fn update(&self, wanted: &Wanted) -> Result<Answer, NoAnswer> {
        let asked = (wanted.id.clone(), wanted.to.clone());
        self.asked.borrow_mut().push(asked);
        let mut all = self.programs.borrow_mut();
        let made = all.get_mut(&wanted.id).unwrap();
        made.now = made.then.clone();
        made.answer
    }
}

const FINE: Answer = Answer {
    status: Status::Ok,
    code: 0,
    installer: 0,
    restart: false,
};

fn at(v: &str) -> Result<Installed, i32> {
    Ok(Installed::At(Some(v.into())))
}

fn failed(status: Status, code: u32, installer: u32) -> Answer {
    Answer {
        status,
        code: code as i32,
        installer,
        restart: false,
    }
}

fn wanted(id: &str) -> Wanted {
    Wanted {
        id: id.into(),
        name: format!("Program {id}"),
        from: Some("1".into()),
        to: "2".into(),
    }
}

/// Runs updates from 1 to 2 of programs that do as `made` says.
fn runs(made: &[(&str, Made)]) -> (Vec<Done>, Fake) {
    let fake = Fake::default();
    let mut plan = Plan::default();
    for (id, m) in made {
        fake.programs.borrow_mut().insert((*id).into(), m.clone());
        plan.wanted.push(wanted(id));
    }
    let done = run(&plan, &fake, &|| true, &mut |_, _| {});
    (done, fake)
}

fn made(then: Result<Installed, i32>, answer: Answer) -> Made {
    Made {
        now: at("1"),
        then,
        answer: Ok(answer),
    }
}

fn only(m: Made) -> (Done, Fake) {
    let (mut done, fake) = runs(&[("A", m)]);
    assert_eq!(done.len(), 1);
    (done.remove(0), fake)
}

#[test]
fn one_that_fails_doesnt_stop_the_others() {
    let broken = failed(Status::InstallError, 0x8A15_0006, 1603);
    let (done, fake) = runs(&[
        ("A", made(at("1"), broken)),
        (
            "B",
            Made {
                answer: Err(NoAnswer::During(5)),
                ..made(at("1"), FINE)
            },
        ),
        ("C", made(at("2"), FINE)),
    ]);
    let outcomes: Vec<&Outcome> = done.iter().map(|d| &d.outcome).collect();
    let want = [
        &Outcome::Failed(broken),
        &Outcome::Unclear(5),
        &Outcome::Updated,
    ];
    assert_eq!(outcomes, want);
    // Each is asked for once, in the version shown.
    let asked = fake.asked.borrow();
    let ids: Vec<(&str, &str)> = asked.iter().map(|(a, b)| (&a[..], &b[..])).collect();
    assert_eq!(ids, [("A", "2"), ("B", "2"), ("C", "2")]);
    assert_eq!(summary(&done), "1 updated, 1 not updated, 1 not certain.");
}

/// "Not known" is said only when winget was told to install something.
#[test]
fn no_answer_is_said_as_what_it_means() {
    for (why, want, words, line) in [
        (
            NoAnswer::Off,
            Outcome::NotStarted,
            "Not started",
            "0 updated, 1 not started.",
        ),
        (
            NoAnswer::Before(5),
            Outcome::NotAsked(5),
            "Not updated: winget couldn't be asked (0x00000005). Nothing was installed",
            "0 updated, 1 not updated.",
        ),
        (
            NoAnswer::During(5),
            Outcome::Unclear(5),
            "winget broke off (0x00000005). Whether anything was installed isn't known",
            "0 updated, 1 not certain.",
        ),
    ] {
        let (done, _) = only(Made {
            answer: Err(why),
            ..made(at("1"), FINE)
        });
        assert_eq!(done.outcome, want);
        assert_eq!(done.words(), words);
        assert_eq!(summary(&[done]), line);
    }
}

/// winget saying "done" is not enough.
#[test]
fn updated_is_said_only_when_the_new_version_is_there() {
    let none = Ok(Installed::At(Some("Unknown".into())));
    for (then, want, words) in [
        (at("2"), Outcome::Updated, "Updated to 2"),
        (
            at("1"),
            Outcome::StillOld,
            "winget says it is done, but installed is still version 1",
        ),
        (
            at("2.1"),
            Outcome::UpdatedTo(Some("2.1".into())),
            "winget is done, but installed is now version 2.1, not 2",
        ),
        (
            none,
            Outcome::UpdatedTo(None),
            "winget is done, but installed is now one that isn't known, not 2",
        ),
        (
            Err(5),
            Outcome::NotChecked,
            "winget says it is done; the installed version couldn't be checked",
        ),
        (
            Ok(Installed::Gone),
            Outcome::NotChecked,
            "winget says it is done; the installed version couldn't be checked",
        ),
    ] {
        let (done, _) = only(made(then, FINE));
        assert_eq!(done.outcome, want);
        assert_eq!(done.words(), words);
    }
}

#[test]
fn what_changed_since_the_page_showed_it_is_left_alone() {
    for (now, want) in [
        (at("1.5"), Outcome::Changed(Some("1.5".into()))),
        (at("2"), Outcome::Changed(Some("2".into()))),
        (Ok(Installed::At(None)), Outcome::Changed(None)),
        (Ok(Installed::Gone), Outcome::Gone),
        (Ok(Installed::Several), Outcome::Several),
        (Err(7), Outcome::NotRead(7)),
    ] {
        let (done, fake) = only(Made {
            now,
            ..made(at("2"), FINE)
        });
        assert_eq!(done.outcome, want);
        assert!(fake.asked.borrow().is_empty(), "{want:?}");
        assert!(done.words().starts_with("Left alone"), "{}", done.words());
        assert_eq!(summary(&[done]), "0 updated, 1 not updated.");
    }
}

/// winget doesn't fill in its own word on restarts, so each of the codes counts.
#[test]
fn a_restart_is_told_from_every_sign_of_it() {
    for answer in [
        Answer {
            restart: true,
            ..FINE
        },
        failed(Status::Ok, 0, 3010),
        failed(Status::InstallError, 0x8A15_0109, 0),
        failed(Status::InstallError, 0x8A15_010A, 0),
        failed(Status::InstallError, 0x8A15_010B, 0),
        failed(Status::InstallError, 0x8A15_0006, 1641),
    ] {
        let (done, _) = only(made(at("1"), answer));
        assert!(done.restart, "{answer:?}");
        assert!(done.words().contains("restart"), "{}", done.words());
        assert!(summary(&[done]).ends_with("Windows needs a restart."));
    }
    let (done, _) = only(made(at("2"), FINE));
    assert!(!done.restart && !done.words().contains("restart"));
}

#[test]
fn finished_but_for_a_restart_is_not_a_failure_nor_the_other_way_round() {
    let finish = failed(Status::InstallError, 0x8A15_0109, 3010);
    assert_eq!(only(made(at("1"), finish)).0.outcome, Outcome::AfterRestart);
    // The new version shows already.
    assert_eq!(only(made(at("2"), finish)).0.outcome, Outcome::Updated);
    let first = failed(Status::InstallError, 0x8A15_010A, 0);
    let (done, _) = only(made(at("1"), first));
    assert_eq!(done.outcome, Outcome::RestartFirst);
    assert!(!done.outcome.good());
}

#[test]
fn nothing_new_is_begun_while_windows_restarts() {
    let restarting = failed(Status::Ok, 0, 1641);
    let (done, fake) = runs(&[("A", made(at("2"), restarting)), ("B", made(at("2"), FINE))]);
    assert_eq!(done[1].outcome, Outcome::NotStarted);
    assert_eq!(fake.asked.borrow().len(), 1);
}

#[test]
fn stop_leaves_the_rest_and_is_told_so() {
    let fake = Fake::default();
    let mut plan = Plan::default();
    for id in ["A", "B", "C"] {
        fake.programs
            .borrow_mut()
            .insert(id.into(), made(at("2"), FINE));
        plan.wanted.push(wanted(id));
    }
    let stopped = Cell::new(false);
    let mut heard = Vec::new();
    // Stop is pressed while the first one is being updated.
    let done = run(&plan, &fake, &|| !stopped.get(), &mut |n, d| {
        stopped.set(true);
        heard.push((n, d.map(|d| d.outcome.clone())));
    });
    assert_eq!(fake.asked.borrow().len(), 1, "the running one is finished");
    assert_eq!(summary(&done), "1 updated, 2 not started.");
    let want = [
        (0, None),
        (0, Some(Outcome::Updated)),
        (1, Some(Outcome::NotStarted)),
        (2, Some(Outcome::NotStarted)),
    ];
    assert_eq!(heard, want);
}

#[test]
fn a_failure_says_why_and_gives_its_numbers() {
    for (answer, want) in [
        (
            failed(Status::InstallError, 0x8A15_0006, 1603),
            "Not updated: the program's installer failed (winget's error 0x8A150006, the \
             installer's 1603)",
        ),
        (
            failed(Status::Terms, 0, 0),
            "Not updated: it has terms to accept first. In a command prompt, winget upgrade shows \
             them",
        ),
        (
            failed(Status::Other(99), 0, 0),
            "Not updated: winget failed",
        ),
    ] {
        assert_eq!(only(made(at("1"), answer)).0.words(), want);
    }
    // Every status winget has is one of ours, and no two are the same.
    let all: Vec<Status> = (0..=11).map(Status::of).collect();
    assert_eq!(all[11], Status::Other(11));
    for (i, s) in all.iter().enumerate() {
        assert!(!all[..i].contains(s), "{s:?}");
    }
}

fn row(id: &str, installed: &str, offered: Option<&str>, withheld: Option<&str>) -> Update {
    Update::of(Program {
        id: id.into(),
        name: format!("Program {id}"),
        installed: Some(installed.into()),
        offered: offered.map(str::to_owned),
        withheld: withheld.map(str::to_owned),
        ..Program::default()
    })
    .unwrap()
}

#[test]
fn a_plan_has_each_program_once_and_nothing_held_back() {
    let rows = [
        row("A", "1", Some("2"), None),
        row("B", "1", None, Some("2")),
        row("A", "1", Some("2"), None),
        row("C", "Unknown", Some("3"), None),
    ];
    let plan = Plan::new(&rows);
    let ids: Vec<&str> = plan.wanted.iter().map(|w| &w.id[..]).collect();
    assert_eq!(ids, ["A", "C"]);
    assert_eq!(plan.wanted[1].from, None);
}

#[test]
fn the_question_names_every_program_and_that_there_is_no_way_back() {
    let rows = [
        row("A", "1", Some("2"), None),
        row("C", "Unknown", Some("3"), None),
    ];
    let (title, says, button) = Plan::new(&rows).question();
    assert_eq!(title, "Update 2 programs?");
    assert_eq!(button, "Update 2 programs");
    assert_eq!(says[0], "Program A: 1 to 2");
    assert_eq!(says[1], "Program C: a version not known to 3");
    assert!(says[2].starts_with("An update can't be undone"));
    assert!(says.iter().any(|s| s.contains("restart")));
    assert!(says.iter().any(|s| s.contains("install other programs")));
    let (title, says, button) = Plan::new(&rows[..1]).question();
    assert_eq!((&title[..], &button[..]), ("Update Program A?", "Update"));
    assert!(!says.iter().any(|s| s.contains("one after the other")));
}
