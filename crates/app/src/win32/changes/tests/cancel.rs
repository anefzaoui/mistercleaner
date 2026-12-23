//! Cancelling a restore point, with Windows played by the test (for real: `vm.rs`).

use std::cell::{Cell, RefCell};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use mcl_changes::{CancelledPoint, NoRestorePoint, RunProgress, RunStage};
use mcl_sysinfo::os::WmiError;

use super::super::cancel::{
    Clock, DONE, LAST_WORD, Looks, Older, Orders, Told, await_answer, cancel_line, finish, make,
    told, turn,
};
use super::super::{
    GIVEN_UP, Helper, PAUSE, Point, SETTLED, SETTLED_STEP, SLOW_READ, asked_error, listed_before,
    listed_in_time, points_of,
};

const TEXT: &str = "Mister Cleaner: Test";
const LONG: Duration = Duration::from_secs(3600);
/// The answer for a cancelled point that stays.
const LEFT: Helper = Helper::Left {
    sequence: 8,
    status: 0,
};

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A clock the test sets: it goes on in the pauses, and by what the test says a look takes, never
/// by how busy the computer is.
struct Hand {
    began: Instant,
    gone: Cell<Duration>,
    /// Of that, the time in which Windows could work.
    worked: Cell<Duration>,
    pause: Duration,
    pauses: Cell<usize>,
    /// The pause, counted from 1, in which the PC sleeps, and for how long.
    sleeps: Cell<Option<(usize, Duration)>>,
}

impl Hand {
    fn new(pause: Duration) -> Hand {
        Hand {
            began: Instant::now(),
            gone: Cell::default(),
            worked: Cell::default(),
            pause,
            pauses: Cell::new(0),
            sleeps: Cell::new(None),
        }
    }

    fn pass(&self, time: Duration) {
        self.worked.set(self.worked.get() + time);
        self.stand(time);
    }

    /// The clock goes on, and Windows doesn't.
    fn stand(&self, time: Duration) {
        self.gone.set(self.gone.get() + time);
    }
}

impl Clock for Hand {
    fn now(&self) -> Instant {
        self.began + self.gone.get()
    }

    fn pause(&self) {
        self.pauses.set(self.pauses.get() + 1);
        self.pass(self.pause);
        if let Some((_, time)) = self.sleeps.get().filter(|(at, _)| *at == self.pauses.get()) {
            self.stand(time);
        }
    }
}

/// A cancelled point, listed from the first look on, with the app's own times: `others` gives the
/// other points of each look. The answer, and the numbers removed.
fn settle(clock: &Hand, mut others: impl FnMut() -> Vec<Point>) -> (Helper, Vec<u32>) {
    let mut removed = Vec::new();
    let answer = finish(
        8,
        TEXT,
        &Older {
            before: Some(vec![6, 7]),
            seen: Some(vec![6, 7]),
        },
        || {
            let mut points = others();
            points.push((8, TEXT.to_owned()));
            Ok(points)
        },
        |n| {
            removed.push(n);
            0
        },
        Looks {
            wait: GIVEN_UP,
            settle: SETTLED,
            step: SETTLED_STEP,
        },
        clock,
    );
    (answer, removed)
}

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
    assert_eq!(told(DONE.as_bytes()), Told::Done);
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
        "done",
        "done 8\n",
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
    let (answer, _) = make(
        || None,
        |event, _| panic!("Windows asked ({event})"),
        || true,
        |line| said.borrow_mut().push(line),
    );
    assert_eq!(answer, Helper::NotAsked);
    assert!(said.borrow().is_empty());
    // Cancelled while Windows makes it. The points there are were read before it was asked.
    let events = RefCell::new(Vec::new());
    let (answer, seen) = make(
        || {
            assert!(events.borrow().is_empty() && said.borrow().is_empty());
            Some(vec![6, 7])
        },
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
    assert_eq!(seen, Some(vec![6, 7]));
    assert_eq!(*said.borrow(), [Helper::Asking]);
    assert_eq!(
        *events.borrow(),
        [(BEGIN_SYSTEM_CHANGE, 0), (END_SYSTEM_CHANGE, 8)]
    );
}

/// The removal of a cancelled point: `lists`, one per look (the last again and again); the
/// numbers removed. The helper saw what the app saw.
fn removal(
    before: &[i64],
    lists: Vec<Result<Vec<Point>, WmiError>>,
    status: u32,
    wait: Duration,
) -> (Helper, Vec<u32>) {
    removal_seen(before, Some(before), lists, status, wait)
}

/// [`removal`], the helper having seen `seen` right before it asked Windows.
fn removal_seen(
    before: &[i64],
    seen: Option<&[i64]>,
    lists: Vec<Result<Vec<Point>, WmiError>>,
    status: u32,
    wait: Duration,
) -> (Helper, Vec<u32>) {
    let mut removed = Vec::new();
    let mut looks = 0;
    let answer = finish(
        8,
        TEXT,
        &Older {
            before: Some(before.to_vec()),
            seen: seen.map(<[i64]>::to_vec),
        },
        || {
            looks += 1;
            assert!(looks < 1000, "still looking");
            lists[(looks - 1).min(lists.len() - 1)].clone()
        },
        |n| {
            removed.push(n);
            status
        },
        Looks {
            wait,
            settle: ms(15),
            step: LONG,
        },
        &Hand::new(ms(1)),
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
    // Made by another program in between: another description. The older ones are all there, so
    // the description alone keeps it.
    let mut other = older();
    other.push((8, "Windows Update".to_owned()));
    assert_eq!(
        removal(&[6, 7], vec![Ok(other)], 0, LONG),
        (left(0), Vec::new())
    );
    // A list that can't be read, whatever the reason, says nothing of the point.
    let lists = vec![Err(WmiError::Denied), Err(WmiError::Failed(5)), own()];
    assert_eq!(
        removal(&[6, 7], lists, 0, LONG),
        (Helper::Removed(8), vec![8])
    );
    // Never listed, or never read, in the helper's time: left to Windows.
    assert_eq!(
        removal(&[6, 7], vec![Ok(older())], 0, Duration::from_millis(20)),
        (left(0), Vec::new())
    );
    assert_eq!(
        removal(
            &[6, 7],
            vec![Err(WmiError::Denied)],
            0,
            Duration::from_millis(20)
        ),
        (left(0), Vec::new())
    );
    // Windows refuses to remove it: said, with its status.
    assert_eq!(removal(&[], vec![own()], 13, LONG), (left(13), vec![8]));
}

/// Never removed: a number the app's list held, one the helper saw right before it asked Windows
/// (made in between, even with the same description), and any at all when it couldn't see.
#[test]
fn a_point_either_list_held_or_that_could_not_be_seen_is_never_removed() {
    let list = || {
        let mut list = older();
        list.push((8, TEXT.to_owned()));
        vec![Ok(list)]
    };
    let left = Helper::Left {
        sequence: 8,
        status: 0,
    };
    let kept = (left, Vec::new());
    // Only the app's list held it.
    assert_eq!(
        removal_seen(&[6, 7, 8], Some(&[6, 7]), list(), 0, LONG),
        kept
    );
    // Only the helper saw it.
    assert_eq!(
        removal_seen(&[6, 7], Some(&[6, 7, 8]), list(), 0, LONG),
        kept
    );
    assert_eq!(removal_seen(&[6, 7], None, list(), 0, LONG), kept);
    // Neither: removed.
    assert_eq!(
        removal_seen(&[6, 7], Some(&[6, 7]), list(), 0, LONG),
        (Helper::Removed(8), vec![8])
    );
}

/// Nobody cancelled it: it is looked for until it is there, whatever the older ones became, and
/// never removed. When the helper couldn't see the older ones before, the same goes for a
/// cancelled one: it isn't cut, and stays.
#[test]
fn a_point_that_is_not_to_be_removed_is_stayed_for() {
    let listed = Helper::Listed(8);
    let left = Helper::Left {
        sequence: 8,
        status: 0,
    };
    for (before, seen, says) in [
        (None, Some(vec![6, 7]), listed),
        (None, None, listed),
        (Some(vec![6, 7]), None, left),
    ] {
        let mut looks = 0;
        let got = finish(
            8,
            TEXT,
            &Older { before, seen },
            || {
                looks += 1;
                match looks {
                    1 => Err(WmiError::Denied),
                    2 => Ok(Vec::new()),
                    _ => Ok(vec![(8, TEXT.to_owned())]),
                }
            },
            |n| panic!("removed {n}"),
            Looks {
                wait: LONG,
                settle: LONG,
                step: LONG,
            },
            &Hand::new(ms(1)),
        );
        assert_eq!((got, looks), (says, 3));
    }
}

/// Only a Cancel removes a point. With every older one still there after the settling time, all else
/// that keeps a point is out of the way: one nobody cancelled stays all the same, at the first look.
#[test]
fn a_point_nobody_cancelled_stays_with_every_older_one_there() {
    let mut points = older();
    points.push((8, TEXT.to_owned()));
    let mut looks = 0;
    let got = finish(
        8,
        TEXT,
        &Older {
            before: None,
            seen: Some(vec![6, 7]),
        },
        || {
            looks += 1;
            Ok(points.clone())
        },
        |n| panic!("removed {n}"),
        Looks {
            wait: LONG,
            settle: Duration::ZERO,
            step: LONG,
        },
        &Hand::new(ms(1)),
    );
    assert_eq!((got, looks), (Helper::Listed(8), 1));
}

/// Windows may delete the oldest point to make room for the new one. Then the new one stays:
/// removing it too would leave the person with less than before the Cancel, or with nothing.
#[test]
fn a_cancelled_point_that_cost_an_older_one_stays() {
    let left = Helper::Left {
        sequence: 8,
        status: 0,
    };
    let kept = (left, Vec::new());
    let with = |mut points: Vec<Point>| {
        points.push((8, TEXT.to_owned()));
        Ok(points)
    };
    let only_7 = || older()[1..].to_vec();
    // The only one there was, and one of two.
    assert_eq!(removal(&[7], vec![with(vec![])], 0, LONG), kept);
    assert_eq!(removal(&[6, 7], vec![with(only_7())], 0, LONG), kept);
    // Deleted only after the new one showed.
    let lists = vec![with(older()), with(older()), with(only_7())];
    assert_eq!(removal(&[6, 7], lists, 0, LONG), kept);
    // There was none to lose, or it was gone before the helper asked: removed.
    let removed = (Helper::Removed(8), vec![8]);
    assert_eq!(removal(&[], vec![with(vec![])], 0, LONG), removed);
    assert_eq!(
        removal_seen(&[6, 7], Some(&[7]), vec![with(only_7())], 0, LONG),
        removed
    );
}

/// A slow read of the list isn't time gone by: its answer may date from its start. Only a look
/// begun the settling time after the first one that showed the point ended counts, whichever of
/// them is slow; else an older point deleted meanwhile is missed.
#[test]
fn a_slow_look_does_not_use_up_the_settling_time() {
    let slow = SETTLED + secs(10);
    // The look `at` is slow. Each one begun the settling time after the first one's end shows
    // `later`. Also given: how long after the first one's end the last one began.
    let run = |at: usize, later: &[Point]| {
        let clock = Hand::new(PAUSE);
        let mut looks = 0;
        let mut first_ended: Option<Instant> = None;
        let mut last_began = Duration::ZERO;
        let (answer, removed) = settle(&clock, || {
            looks += 1;
            last_began = first_ended.map_or(Duration::ZERO, |ended| clock.now() - ended);
            clock.pass(if looks == at { slow } else { ms(100) });
            first_ended.get_or_insert_with(|| clock.now());
            match last_began >= SETTLED {
                true => later.to_vec(),
                false => older(),
            }
        });
        (answer, removed, last_began)
    };
    for at in [1, 2, 3] {
        // The oldest is gone at the first look that counts: ours stays.
        let (answer, removed, _) = run(at, &older()[1..]);
        assert_eq!((answer, removed), (LEFT, Vec::new()), "look {at} slow");
        // All still there at it: removed then, not before.
        let (answer, removed, began) = run(at, &older());
        assert_eq!((answer, removed), (Helper::Removed(8), vec![8]));
        assert!(began >= SETTLED, "look {at} slow: {began:?}");
    }
}

/// Time in which Windows can't work isn't time the older points have lasted, though the clock
/// counts it: the PC asleep between two looks, or a disk that hangs during one. The older point
/// Windows deletes after that is seen all the same, and ours stays.
#[test]
fn a_standstill_does_not_use_up_the_settling_time() {
    // Windows deletes the oldest point after this much work of its own, the longest seen in the test
    // machines; none: it deletes none. Look `at`, or the pause after it, stands still for `still`.
    let run = |at: usize, asleep: bool, still: Duration, deletes: Option<Duration>| {
        let clock = Hand::new(PAUSE);
        if asleep {
            clock.sleeps.set(Some((at, still)));
        }
        let mut looks = 0;
        settle(&clock, || {
            looks += 1;
            let points = match deletes {
                Some(after) if clock.worked.get() >= after => older()[1..].to_vec(),
                _ => older(),
            };
            clock.pass(ms(100));
            if looks == at && !asleep {
                clock.stand(still);
            }
            points
        })
    };
    let hour = secs(3600);
    let mut wrong = Vec::new();
    for (asleep, still) in [
        (true, hour),
        (false, secs(40)),
        (true, secs(29)),
        (false, secs(29)),
    ] {
        for at in 1..=5 {
            let got = run(at, asleep, still, Some(secs(6)));
            if got != (LEFT, Vec::new()) {
                wrong.push(format!("asleep {asleep}, {still:?} at look {at}: {got:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "the older one's place is lost: {wrong:#?}"
    );
    // Windows deletes none: ours is removed as ever, a standstill or not.
    for at in [1, 5, usize::MAX] {
        assert_eq!(
            run(at, false, secs(40), None),
            (Helper::Removed(8), vec![8])
        );
    }
}

/// Without a standstill the settling time is what it says: ours is removed at the first look begun
/// that long after the first one, not later.
#[test]
fn the_settling_time_is_no_longer_than_it_says() {
    let clock = Hand::new(PAUSE);
    let began = clock.now();
    let mut last = began;
    let got = settle(&clock, || {
        last = clock.now();
        older()
    });
    assert_eq!(got, (Helper::Removed(8), vec![8]));
    assert_eq!(last - began, SETTLED);
}

/// A list that is always slow to read doesn't keep the helper for ever: its time ends as it does
/// without, and the point it didn't get to remove stays, which is said.
#[test]
fn a_list_that_is_always_slow_ends_with_the_point_kept() {
    // The slowest read there is ends at its own limit; slower ones are tried all the same.
    for (slow, removed) in [
        (secs(60), true),
        (SLOW_READ, true),
        (2 * SLOW_READ, false),
        (GIVEN_UP, false),
    ] {
        let clock = Hand::new(PAUSE);
        let began = clock.now();
        let got = settle(&clock, || {
            clock.pass(slow);
            older()
        });
        let want = match removed {
            true => (Helper::Removed(8), vec![8]),
            false => (LEFT, Vec::new()),
        };
        let most = GIVEN_UP + SETTLED + PAUSE + slow;
        assert_eq!(got, want, "{slow:?} a look");
        assert!(clock.now() - began <= most, "{slow:?} a look");
    }
}

/// One point that can't be read makes the whole list an error: left out, it would pass for new.
#[test]
fn a_list_with_an_unreadable_point_is_an_error() {
    use mcl_sysinfo::os::{Wmi, WmiRow};
    let row = |number: Option<Wmi>, text: Option<&str>| {
        let mut row = WmiRow::new();
        if let Some(number) = number {
            row.insert("SequenceNumber".to_owned(), number);
        }
        if let Some(text) = text {
            row.insert("Description".to_owned(), Wmi::Text(text.to_owned()));
        }
        row
    };
    let good = || row(Some(Wmi::Int(6)), Some("Setup"));
    assert_eq!(points_of(&[]), Ok(Vec::new()));
    assert_eq!(
        points_of(&[good(), row(Some(Wmi::Int(7)), None)]),
        Ok(vec![(6, "Setup".to_owned()), (7, String::new())])
    );
    for number in [
        None,
        Some(Wmi::Null),
        Some(Wmi::Text("7".to_owned())),
        Some(Wmi::Int(-1)),
        Some(Wmi::Int(1 << 32)),
    ] {
        let said = format!("{number:?}");
        let got = points_of(&[good(), row(number, Some("Windows Update"))]);
        assert!(matches!(got, Err(WmiError::Failed(_))), "{said}: {got:?}");
    }
}

/// "In use" says that Windows wasn't asked, so no answer of Windows' own is told so.
#[test]
fn an_answer_of_windows_is_never_in_use() {
    use mcl_changes::ErrorKind;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
    let e = asked_error(ERROR_SHARING_VIOLATION, "x");
    assert_eq!(e.kind, ErrorKind::Other);
    assert_eq!(e.code, Some(i64::from(ERROR_SHARING_VIOLATION)));
    let denied = asked_error(ERROR_ACCESS_DENIED, "x").kind;
    assert_eq!(denied, ErrorKind::AccessDenied);
}

/// One helper at a time: a second has no turn while the first holds it, also when told to stop;
/// it has once the first has ended. A lock that can't be opened is nobody's turn.
#[test]
fn a_turn_is_refused_while_another_holds_it_or_the_lock_is_not_to_be_had() {
    let name = format!(r"Local\mcl-turn-{}", std::process::id());
    let short = Duration::from_millis(120);
    let (held, is_held) = channel();
    let (release, released) = channel::<()>();
    let first = std::thread::spawn({
        let name = name.clone();
        move || {
            held.send(turn(&name, short, || false)).unwrap();
            let _ = released.recv();
        }
    });
    assert!(is_held.recv().unwrap());
    let started = Instant::now();
    assert!(!turn(&name, short, || false));
    assert!(started.elapsed() >= short);
    assert!(!turn(&name, LONG, || true));
    // Its thread ends without giving it back, as a helper does.
    drop(release);
    first.join().unwrap();
    assert!(turn(&name, LONG, || false));
    // The name taken by something that isn't a lock.
    let event = format!("{name}-event");
    let wide = super::super::super::wide(&event);
    // SAFETY: a NUL-terminated name; the handle stays open until the test program ends.
    let taken = unsafe {
        windows_sys::Win32::System::Threading::CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr())
    };
    assert!(!taken.is_null());
    assert!(!turn(&event, LONG, || false));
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
        let mut told = 0;
        // Without a Cancel looked at, or the last word's time, this ends with no answer after a time
        // only a hang reaches.
        let hangs = 20 * LAST_WORD;
        let answer = await_answer(&self.lines, &older(), hangs, &progress, || {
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

/// The app's word is there for every later look at it. An input that ends (the app is gone) lets
/// go, and before Windows is asked that gives the point up as a Cancel does. Either way the
/// helper's own end is set.
#[test]
fn the_apps_word_is_kept_and_an_app_that_is_gone_gives_up() {
    let read = |input: &'static [u8]| {
        let (then, ran) = channel();
        let orders = Orders::read(input, move || then.send(()).unwrap());
        ran.recv().unwrap();
        orders
    };
    let orders = read(b"cancel 6\n");
    assert_eq!(orders.wait(LONG), Some(Told::Cancel(vec![6])));
    assert!(orders.given_up() && orders.given_up());
    let orders = read(b"");
    assert!(orders.given_up());
    assert_eq!(orders.wait(LONG), Some(Told::LetGo));
    // Nothing said yet: the point is wanted, and no end is set.
    let (input, open) = std::io::pipe().unwrap();
    let orders = Orders::read(input, || panic!("nothing was said"));
    assert!(!orders.given_up());
    std::mem::forget(open);
}
