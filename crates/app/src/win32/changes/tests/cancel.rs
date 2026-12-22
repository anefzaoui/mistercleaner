//! Cancelling a restore point, with Windows played by the test (for real: `vm.rs`).

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use mcl_changes::{CancelledPoint, NoRestorePoint, RunProgress, RunStage};
use mcl_sysinfo::os::WmiError;

use super::super::cancel::{
    LAST_WORD, Orders, Told, await_answer, cancel_line, make, remove_when_made, told,
};
use super::super::{Helper, Point, listed_before, listed_in_time};

const TEXT: &str = "Mister Cleaner: Test";
const LONG: Duration = Duration::from_secs(3600);

fn older() -> Vec<Point> {
    vec![(6, "Windows Update".to_owned()), (7, "Setup".to_owned())]
}

/// What the app tells the helper is read back exactly; a cut, odd or missing line cancels
/// nothing: the helper would remove a point on the strength of it.
#[test]
fn the_cancel_line_is_read_strictly() {
    assert_eq!(cancel_line(&older()), "cancel 6 7\n");
    assert_eq!(
        told(cancel_line(&older()).as_bytes()),
        Told::Cancel(vec![6, 7])
    );
    assert_eq!(told(cancel_line(&[]).as_bytes()), Told::Cancel(Vec::new()));
    for odd in [
        "",
        "\n",
        "cancel",
        "cancel 6 7",
        "cancel 6 \n",
        "cancel  6\n",
        "cancel6\n",
        "cancel -6\n",
        "cancel 6 x\n",
        "cancel 6\r\n",
        "Cancel 6\n",
        "6 7\n",
    ] {
        assert_eq!(told(odd.as_bytes()), Told::LetGo, "{odd:?}");
    }
    // Longer than it reads: cut, so nothing.
    let many = format!("cancel{}\n", " 123456".repeat(20_000));
    assert_eq!(told(many.as_bytes()), Told::LetGo);
}

/// Windows is never asked once the app has cancelled; one it is already making is ended like any
/// other, never cut.
#[test]
fn a_cancelled_helper_asks_nothing_or_finishes_its_point() {
    use windows_sys::Win32::System::Restore::{BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE};
    let said = RefCell::new(Vec::new());
    let answer = make(
        |event, _| panic!("Windows asked ({event})"),
        || true,
        |line| said.borrow_mut().push(line),
    );
    assert_eq!(answer, Helper::NotAsked);
    assert!(said.borrow().is_empty());
    // Cancelled while Windows makes it.
    let events = RefCell::new(Vec::new());
    let answer = make(
        |event, sequence| {
            events.borrow_mut().push((event, sequence));
            (true, 0, 8)
        },
        || !events.borrow().is_empty(),
        |line| said.borrow_mut().push(line),
    );
    assert_eq!(
        answer,
        Helper::Begun {
            sequence: 8,
            ended: 0
        }
    );
    assert_eq!(*said.borrow(), [Helper::Asking]);
    assert_eq!(
        *events.borrow(),
        [(BEGIN_SYSTEM_CHANGE, 0), (END_SYSTEM_CHANGE, 8)]
    );
}

/// The removal of a cancelled point: `lists`, one per look (the last again and again); the
/// numbers removed.
fn removal(
    before: &[i64],
    lists: Vec<Result<Vec<Point>, WmiError>>,
    status: u32,
    wait: Duration,
) -> (Helper, Vec<u32>) {
    let mut removed = Vec::new();
    let mut looks = 0;
    let answer = remove_when_made(
        8,
        TEXT,
        before,
        || {
            looks += 1;
            assert!(looks < 1000, "still looking");
            lists[(looks - 1).min(lists.len() - 1)].clone()
        },
        |n| {
            removed.push(n);
            status
        },
        wait,
        || std::thread::sleep(Duration::from_millis(1)),
    );
    (answer, removed)
}

/// A cancelled point is removed only whole (once it is listed), and only when it is the helper's
/// own: Windows' daily limit answers with an older point's number, which is somebody's way back.
#[test]
fn only_the_helpers_own_finished_point_is_removed() {
    let own = || {
        let mut list = older();
        list.push((8, TEXT.to_owned()));
        Ok(list)
    };
    let left = |status| Helper::Left {
        sequence: 8,
        status,
    };
    // Not listed yet, a read that timed out, then there: removed, itself and nothing else.
    let lists = vec![Ok(older()), Err(WmiError::TimedOut), Ok(older()), own()];
    assert_eq!(
        removal(&[6, 7], lists, 0, LONG),
        (Helper::Removed(8), vec![8])
    );
    // There before it was asked for (the daily limit), even with the same description.
    assert_eq!(
        removal(&[6, 7, 8], vec![own()], 0, LONG),
        (left(0), Vec::new())
    );
    // Made by another program in between: another description.
    let other = Ok(vec![(8, "Windows Update".to_owned())]);
    assert_eq!(
        removal(&[6, 7], vec![other], 0, LONG),
        (left(0), Vec::new())
    );
    // Never listed, or a list that can't be read: left to Windows.
    assert_eq!(
        removal(&[6, 7], vec![Ok(older())], 0, Duration::from_millis(20)),
        (left(0), Vec::new())
    );
    assert_eq!(
        removal(&[6, 7], vec![Err(WmiError::Denied)], 0, LONG),
        (left(0), Vec::new())
    );
    // Windows refuses to remove it: said, with its status.
    assert_eq!(removal(&[], vec![own()], 13, LONG), (left(13), vec![8]));
}

/// A helper played by the test.
struct Played {
    say: Option<Sender<String>>,
    lines: Receiver<String>,
}

impl Played {
    fn new(said: &[Helper]) -> Played {
        let (say, lines) = channel();
        for line in said {
            say.send(line.line()).unwrap();
        }
        Played {
            say: Some(say),
            lines,
        }
    }

    /// Cancelled while it is awaited; the helper then says `then` (or ends). What the app says of
    /// the point, within the last word's time.
    fn cancelled(mut self, then: Option<&[Helper]>) -> CancelledPoint {
        let progress = RunProgress::new();
        let presser = std::thread::spawn({
            let progress = progress.clone();
            move || {
                std::thread::sleep(Duration::from_millis(100));
                progress.cancel();
            }
        });
        let started = Instant::now();
        let mut told = 0;
        // Without a Cancel looked at, this ends after its time with no answer.
        let answer = await_answer(&self.lines, &older(), 3 * LAST_WORD, &progress, || {
            told += 1;
            match then {
                Some(lines) => {
                    for line in lines {
                        self.say.as_ref().unwrap().send(line.line()).unwrap();
                    }
                }
                None => self.say = None,
            }
            true
        });
        presser.join().unwrap();
        assert!(
            started.elapsed() < LAST_WORD + Duration::from_millis(900),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(told, 1);
        match answer {
            Some(Err(NoRestorePoint::Cancelled(point))) => point,
            other => panic!("{other:?}"),
        }
    }
}

/// Cancelled while the helper is awaited, the call returns within about a second and says what is
/// known of the point, no more.
#[test]
fn a_cancel_while_the_helper_is_awaited_says_what_became_of_the_point() {
    let begun = |sequence, ended| Helper::Begun { sequence, ended };
    let at_start = |then: Option<&[Helper]>| Played::new(&[]).cancelled(then);
    let asked = |then: Option<&[Helper]>| Played::new(&[Helper::Asking]).cancelled(then);
    assert_eq!(
        at_start(Some(&[Helper::NotAsked])),
        CancelledPoint::NotAsked
    );
    assert_eq!(
        asked(Some(&[])),
        CancelledPoint::BeingMade { sequence: None }
    );
    assert_eq!(
        asked(Some(&[begun(8, 0)])),
        CancelledPoint::BeingMade { sequence: Some(8) }
    );
    // Windows' daily limit, a refusal: none was made.
    assert_eq!(asked(Some(&[begun(7, 0)])), CancelledPoint::NotMade);
    assert_eq!(
        asked(Some(&[Helper::Refused(1058)])),
        CancelledPoint::NotMade
    );
    // It doesn't say, it ends, it couldn't finish: not known.
    let unknown = |sequence| CancelledPoint::Unknown { sequence };
    assert_eq!(at_start(Some(&[])), unknown(None));
    assert_eq!(asked(None), unknown(None));
    assert_eq!(asked(Some(&[begun(8, 5)])), unknown(Some(8)));
}

/// Without a Cancel: the stage follows the helper, its answer comes through, one that can't be
/// told is said to be unknown, and one that never answers ends the wait.
#[test]
fn the_helper_is_awaited_as_before_without_a_cancel() {
    let progress = RunProgress::new();
    let begun = Helper::Begun {
        sequence: 8,
        ended: 0,
    };
    let played = Played::new(&[Helper::Asking, begun]);
    let never = || -> bool { panic!("told to give up") };
    let answer = await_answer(&played.lines, &[], LONG, &progress, never);
    assert_eq!(answer, Some(Ok(begun)));
    assert_eq!(progress.stage(), RunStage::Making);
    let silent = Played::new(&[]);
    let time = Duration::from_millis(80);
    assert_eq!(
        await_answer(&silent.lines, &[], time, &progress, never),
        None
    );
    progress.cancel();
    assert_eq!(
        await_answer(&silent.lines, &[], 3 * LAST_WORD, &progress, || false),
        Some(Err(NoRestorePoint::Cancelled(CancelledPoint::Unknown {
            sequence: None
        })))
    );
}

/// The looks at the list end soon after a Cancel, before the point is asked for and while it is
/// waited for.
#[test]
fn a_cancel_ends_the_looks_at_the_list() {
    let progress = RunProgress::new();
    let stop = || progress.is_cancelled();
    // Cancelled during the second look; a look too many fails the test.
    let mut looks = 0;
    let mut list = || {
        looks += 1;
        assert!(looks <= 2, "looked again after the Cancel");
        if looks == 2 {
            progress.cancel();
        }
        Err(WmiError::TimedOut)
    };
    assert!(listed_before(&stop, &mut list, LONG, || {}).is_err());
    let progress = RunProgress::new();
    let stop = || progress.is_cancelled();
    let mut looks = 0;
    let mut list = || {
        looks += 1;
        assert!(looks <= 2, "looked again after the Cancel");
        if looks == 2 {
            progress.cancel();
        }
        Ok(older())
    };
    assert!(listed_in_time(&stop, &older(), 8, TEXT, &mut list, LONG, || {}).is_err());
}

/// The app's word is there for every later look at it, and an input that ends lets go.
#[test]
fn the_apps_word_is_kept() {
    let orders = Orders::read(&b"cancel 6\n"[..]);
    assert_eq!(orders.wait(LONG), Some(Told::Cancel(vec![6])));
    assert!(orders.cancelled() && orders.cancelled());
    let orders = Orders::read(&b""[..]);
    assert_eq!(orders.wait(LONG), Some(Told::LetGo));
    assert!(!orders.cancelled());
}
