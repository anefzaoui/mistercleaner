use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use mcl_changes::{RestorePoint, WITHOUT_POINT};

use super::*;
use crate::win32::changes::{RESTORE_POINT_NO_ANSWER, RESTORE_POINT_NO_TURN};

const ALL: [Refused; 10] = [
    Refused::OneADay,
    Refused::Older,
    Refused::NotKnown,
    Refused::Off,
    Refused::NoRoom,
    Refused::SafeMode,
    Refused::NotThere,
    Refused::Busy,
    Refused::NotListed,
    Refused::Failed,
];

fn error(kind: ErrorKind, detail: &str, code: Option<i64>) -> SysError {
    let e = SysError::new(kind, detail);
    match code {
        Some(code) => e.with_code(code),
        None => e,
    }
}

fn off() -> SysError {
    error(ErrorKind::Disabled, "System Restore is off", Some(1058))
}

fn skipped() -> SysError {
    error(ErrorKind::Other, RESTORE_POINT_SKIPPED, None)
}

/// Nobody may look at the list for this refusal.
fn unasked() -> Option<Duration> {
    panic!("the points' age was asked for")
}

const HOUR: Duration = Duration::from_secs(60 * 60);

#[test]
fn only_what_is_the_computers_gets_a_point() {
    assert!(!wanted(0));
    assert!(wanted(1));
}

/// As `win32/changes.rs` gives them: the kinds and codes of `asked_for`.
#[test]
fn each_refusal_is_told_apart() {
    let made = "the restore point couldn't be made";
    let numbered = format!("{RESTORE_POINT_NOT_LISTED} (its number: 12)");
    for (e, want) in [
        (off(), Refused::Off),
        (error(ErrorKind::Other, made, Some(112)), Refused::NoRoom),
        (error(ErrorKind::Other, made, Some(10)), Refused::SafeMode),
        (error(ErrorKind::Other, made, Some(1460)), Refused::Busy),
        (
            error(ErrorKind::InUse, RESTORE_POINT_NO_TURN, None),
            Refused::Busy,
        ),
        (
            error(
                ErrorKind::Unsupported,
                "this Windows has no System Restore",
                None,
            ),
            Refused::NotThere,
        ),
        (error(ErrorKind::Other, &numbered, None), Refused::NotListed),
        (error(ErrorKind::Other, made, Some(1359)), Refused::Failed),
        (
            error(ErrorKind::AccessDenied, made, Some(5)),
            Refused::Failed,
        ),
        // Windows' own "not supported" isn't a Windows without System Restore.
        (
            error(ErrorKind::Unsupported, made, Some(50)),
            Refused::Failed,
        ),
    ] {
        assert_eq!(Refused::of(&e, unasked), want, "{e:?}");
    }
}

/// Windows was asked, and what became of the point can't be told: it is never said that there is
/// none, whatever code came with it.
#[test]
fn a_point_that_may_exist_is_not_said_to_have_failed() {
    let list = "Windows numbered the restore point 12, but System Restore's list can't say whether \
                it was made: it couldn't be read";
    let end = "the restore point couldn't be finished (its number: 12)";
    for (detail, code) in [
        (list, None),
        (list, Some(i64::from(0x8004_1010_u32 as i32))),
        (RESTORE_POINT_NO_ANSWER, None),
        (
            "the restore point helper gave no answer it could be read by",
            None,
        ),
        (end, Some(112)),
        (end, Some(1460)),
    ] {
        for kind in [ErrorKind::Other, ErrorKind::Unsupported] {
            let e = error(kind, detail, code);
            assert_eq!(Refused::of(&e, unasked), Refused::NotKnown, "{e:?}");
        }
    }
    assert_eq!(Refused::NotKnown.next(), Next::Ask);
    assert!(Refused::NotKnown.why().contains("isn't known"));
}

/// How often Windows makes one is a setting of the PC: "from the last 24 hours" is only said of a
/// point that is.
#[test]
fn a_skipped_point_goes_by_the_age_of_the_newest() {
    let day = 24 * HOUR;
    for (age, want) in [
        (Some(Duration::ZERO), Refused::OneADay),
        (Some(day - Duration::from_secs(1)), Refused::OneADay),
        (Some(day), Refused::Older),
        (Some(7 * day), Refused::Older),
        (None, Refused::Older),
    ] {
        assert_eq!(Refused::of(&skipped(), || age), want, "{age:?}");
    }
    assert!(!Refused::Older.why().contains("24 hours"));
}

#[test]
fn only_a_point_from_today_goes_on_without_asking() {
    for r in ALL {
        let goes = r.next() == Next::GoOn;
        assert_eq!(goes, r == Refused::OneADay, "{r:?}");
    }
}

#[test]
fn going_on_without_is_offered_only_once_it_takes_long() {
    let stages = [RunStage::Asking, RunStage::Making, RunStage::Listing];
    for stage in stages {
        let w = waiting(stage, SLOW - Duration::from_millis(1)).unwrap();
        assert!(!w.go_on && w.slow.is_none(), "{stage:?}");
        let w = waiting(stage, SLOW).unwrap();
        assert!(w.go_on && w.slow.is_some(), "{stage:?}");
    }
    assert_eq!(waiting(RunStage::Changing, SLOW), None);
}

#[test]
fn the_time_is_said_in_words() {
    let said = |s| {
        waiting(RunStage::Making, Duration::from_secs(s))
            .unwrap()
            .time
    };
    assert_eq!(said(0), "0 seconds so far.");
    assert_eq!(said(1), "1 second so far.");
    assert_eq!(said(60), "1 minute so far.");
    assert_eq!(said(541), "9 minutes 1 second so far.");
}

#[test]
fn the_question_says_why_and_that_nothing_happened_yet() {
    for r in ALL {
        for kept in [true, false] {
            let q = Question::new(r, kept);
            assert_eq!(q.lines[0], r.why());
            assert!(q.lines.contains(&"Nothing has been cleaned yet."));
            let undo = q.lines.iter().any(|l| l.starts_with("You can undo"));
            assert_eq!(undo, kept, "{r:?}");
        }
    }
}

/// Asks on a thread of its own, as the engine does; the page answers each question with `answer`,
/// or goes away.
fn ask(e: SysError, answer: Option<bool>) -> (bool, Option<Refused>, usize) {
    let woken = Arc::new(AtomicUsize::new(0));
    let wake = woken.clone();
    let wake = move || {
        wake.fetch_add(1, Ordering::SeqCst);
    };
    let (mut engine, page) = page_ask_with(wake, || Some(HOUR));
    assert_eq!(page.waiting(), None);
    // What the page says before it is asked waits for the question.
    match answer {
        Some(a) => page.answer(a),
        None => drop(page),
    }
    let thread = std::thread::spawn(move || {
        let on = engine.continue_without_restore_point(&e);
        (on, engine.refused)
    });
    let (on, refused) = thread.join().unwrap();
    (on, refused, woken.load(Ordering::SeqCst))
}

#[test]
fn the_page_decides_and_a_closed_one_says_no() {
    assert_eq!(ask(off(), Some(true)), (true, Some(Refused::Off), 1));
    assert_eq!(ask(off(), Some(false)), (false, Some(Refused::Off), 1));
    assert_eq!(ask(off(), None), (false, Some(Refused::Off), 0));
    // Nobody is asked.
    assert_eq!(ask(skipped(), None), (true, Some(Refused::OneADay), 0));
}

#[test]
fn the_page_gets_the_question_once() {
    let (mut engine, page) = page_ask(|| {});
    page.answer(false);
    assert!(!engine.continue_without_restore_point(&off()));
    assert_eq!(page.waiting(), Some(Refused::Off));
    assert_eq!(page.waiting(), None);
}

#[test]
fn the_result_says_what_became_of_the_point() {
    let failed = |continued| RestorePointRecord::Failed {
        error: WITHOUT_POINT.into(),
        continued,
    };
    let made = RestorePointRecord::Made {
        point: RestorePoint { sequence: 7 },
    };
    let said = |r: &RestorePointRecord, why| told(Some(r), why).unwrap();
    assert_eq!(told(None, None), None);
    assert!(said(&made, None).starts_with("Windows made a restore point"));
    assert!(said(&failed(true), None).ends_with("as you chose."));
    for r in ALL {
        let on = said(&failed(true), Some(r));
        assert!(on.contains(r.why()), "{on}");
        assert_eq!(on.contains("without"), r != Refused::OneADay, "{on}");
        let not = said(&failed(false), Some(r));
        assert!(not.starts_with("Nothing was cleaned."), "{not}");
    }
}

/// "Clean without one" doesn't wait for a point that Windows is still making, so it is said.
#[test]
fn a_clean_beside_a_point_still_being_made_says_so() {
    for point in [CancelledPoint::NotAsked, CancelledPoint::NotMade] {
        assert_eq!(beside(point), None);
    }
    for sequence in [None, Some(7)] {
        let said = beside(CancelledPoint::BeingMade { sequence }).unwrap();
        assert!(said.contains("still") && said.contains("middle"), "{said}");
        let said = beside(CancelledPoint::Unknown { sequence }).unwrap();
        assert!(
            said.contains("isn't known") && said.contains("middle"),
            "{said}"
        );
    }
    let said = beside(CancelledPoint::Made { sequence: 7 }).unwrap();
    assert!(said.contains("was made"), "{said}");
    // Before the click too.
    let slow = waiting(RunStage::Making, SLOW).unwrap().slow.unwrap();
    assert!(slow.contains("may still finish"), "{slow}");
}

/// A point is never said to be gone or whole on a guess.
#[test]
fn a_cancelled_clean_says_only_what_is_known() {
    for (point, word) in [
        (CancelledPoint::NotAsked, "no restore point was made"),
        (CancelledPoint::NotMade, "no restore point was made"),
        (
            CancelledPoint::BeingMade { sequence: None },
            "tries to remove",
        ),
        (CancelledPoint::Made { sequence: 7 }, "stays"),
        (CancelledPoint::Unknown { sequence: None }, "isn't known"),
    ] {
        let said = told_cancelled(point);
        assert!(said.starts_with("Nothing was cleaned"), "{said}");
        assert!(said.contains(word), "{said}");
    }
}
