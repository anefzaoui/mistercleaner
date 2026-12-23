//! Cancelling a restore point ([`System::create_restore_point`](mcl_changes::System)), on both
//! sides: the app, which stops waiting, and its helper, which owns the point.
//!
//! `SRSetRestorePointW` can't be interrupted, and a helper that ends before the snapshot is whole
//! leaves Windows to clean up: the point is dropped, and the oldest one may have been deleted for it.
//! So once Windows is asked, no point is cut, whether it is cancelled, the app is closed or crashes,
//! or it waits no longer: the helper stays until System Restore lists the point, or until its own
//! time is over. Only a cancelled one is then removed, whole (`SRRemoveRestorePoint`, which
//! Microsoft documents for an operation the user cancelled). The app is told what is known at once
//! and doesn't wait for that.
//!
//! To cancel, the app writes one line on the helper's standard input: `cancel` and the numbers of the points
//! listed before this one was asked for. Within its daily limit Windows answers with the number of
//! an older point, somebody's way back: the helper never removes a number from that line, nor one
//! it saw itself right before it asked Windows, nor a point listed with another description. When
//! it couldn't read that list, it removes nothing.
//!
//! Nor does it remove its own when that would leave the person with less than before: Windows keeps
//! restore points within a storage limit and may delete the oldest to make room for a new one. A
//! cancelled point that cost an older one stays in its place.

use std::cell::RefCell;
use std::io::{BufRead, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use mcl_changes::{CancelledPoint, ErrorKind, NoRestorePoint, RunProgress, RunStage, SysError};
use mcl_sysinfo::os::WmiError;

use super::{Helper, Point};

/// How long a cancelled call waits for what the helper may say right away (that it never asked
/// Windows, or the point's number).
pub(super) const LAST_WORD: Duration = Duration::from_secs(1);

/// How often a wait looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// The longest line the helper reads: thousands of numbers.
const LINE_MAX: u64 = 1 << 16;

// ---- The app's side ----

/// The line that cancels: the points there were before.
pub(super) fn cancel_line(before: &[Point]) -> String {
    let mut line = "cancel".to_owned();
    for (number, _) in before {
        line.push_str(&format!(" {number}"));
    }
    line.push('\n');
    line
}

/// The line that ends the helper at once: its point is listed, or Windows is making none.
pub(super) const DONE: &str = "done\n";

/// The helper's answer, waited for up to `time`. Cancelled meanwhile (`progress`), `cancel` tells
/// the helper (false: it couldn't be told), and what is known of the point is the answer,
/// [`LAST_WORD`] later at most. None: no answer in time.
pub(super) fn await_answer(
    lines: &Receiver<String>,
    before: &[Point],
    time: Duration,
    progress: &RunProgress,
    mut cancel: impl FnMut() -> bool,
) -> Option<Result<Helper, NoRestorePoint>> {
    let cancelled = |point| Some(Err(NoRestorePoint::Cancelled(point)));
    let started = Instant::now();
    let mut asked = false;
    let mut told: Option<Instant> = None;
    loop {
        let line = match lines.recv_timeout(LOOK) {
            Ok(line) => Some(line),
            Err(RecvTimeoutError::Timeout) => None,
            // It ended.
            Err(RecvTimeoutError::Disconnected) => Some(String::new()),
        };
        match line.map(|line| Helper::parse(&line)) {
            Some(Some(Helper::Asking)) => {
                asked = true;
                progress.at(RunStage::Making);
            }
            Some(Some(answer)) if told.is_some() => return cancelled(became(answer, before)),
            Some(Some(answer)) => return Some(Ok(answer)),
            Some(None) if told.is_some() => {
                return cancelled(CancelledPoint::Unknown { sequence: None });
            }
            Some(None) => {
                return Some(Err(SysError::new(
                    ErrorKind::Other,
                    "the restore point helper gave no answer it could be read by",
                )
                .into()));
            }
            None => {}
        }
        match told {
            None if progress.is_cancelled() => {
                if !cancel() {
                    return cancelled(CancelledPoint::Unknown { sequence: None });
                }
                told = Some(Instant::now());
            }
            Some(since) if since.elapsed() >= LAST_WORD => {
                return cancelled(if asked {
                    CancelledPoint::BeingMade { sequence: None }
                } else {
                    CancelledPoint::Unknown { sequence: None }
                });
            }
            _ => {}
        }
        if started.elapsed() >= time {
            return None;
        }
    }
}

/// What the helper's answer says of a cancelled point.
fn became(answer: Helper, before: &[Point]) -> CancelledPoint {
    match answer {
        Helper::NotAsked => CancelledPoint::NotAsked,
        Helper::Missing | Helper::Refused(_) => CancelledPoint::NotMade,
        // Windows' daily limit: it made none.
        Helper::Begun { sequence, .. } if listed(before, sequence) => CancelledPoint::NotMade,
        Helper::Begun { sequence, ended: 0 } => CancelledPoint::BeingMade {
            sequence: u64::try_from(sequence).ok(),
        },
        Helper::Begun { sequence, .. } => CancelledPoint::Unknown {
            sequence: u64::try_from(sequence).ok(),
        },
        Helper::Asking | Helper::Listed(_) | Helper::Removed(_) | Helper::Left { .. } => {
            CancelledPoint::Unknown { sequence: None }
        }
    }
}

/// Whether `sequence`, which Windows answered with, is most likely no new point's: within its daily
/// limit Windows makes none, reports success and gives an older one's number. Numbers grow, so one
/// up to the newest of the `points` there were before is an older one's, even if it isn't listed
/// any more. For the app, which then waits no longer; the helper goes by the list alone
/// ([`finish`]), as a new point must never pass for an old one there.
pub(super) fn looks_older(points: &[Point], sequence: i64) -> bool {
    points.iter().any(|(n, _)| i64::from(*n) >= sequence)
}

fn listed(points: &[Point], sequence: i64) -> bool {
    points.iter().any(|(n, _)| i64::from(*n) == sequence)
}

// ---- The helper's side ----

/// What the app tells the helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// Give the point up; the numbers of the points there were before it.
    Cancel(Vec<i64>),
    /// The point is listed, or there is none: nothing is left to stay for.
    Done,
    /// The app waits no longer, or is gone (its end of the pipe is closed). Before Windows is
    /// asked, that is a Cancel too: nobody wants the point any more. After it, the point is
    /// finished, and kept.
    LetGo,
}

/// The one line the app writes, read strictly: a cut or odd one removes nothing.
pub(super) fn told(input: impl Read) -> Told {
    let mut line = String::new();
    if std::io::BufReader::new(input.take(LINE_MAX))
        .read_line(&mut line)
        .is_err()
    {
        return Told::LetGo;
    }
    if line == DONE {
        return Told::Done;
    }
    let Some(numbers) = line
        .strip_suffix('\n')
        .and_then(|line| line.strip_prefix("cancel"))
    else {
        return Told::LetGo;
    };
    if numbers.is_empty() {
        return Told::Cancel(Vec::new());
    }
    let number = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    numbers
        .strip_prefix(' ')
        .and_then(|n| n.split(' ').map(number).collect())
        .map_or(Told::LetGo, Told::Cancel)
}

/// The app's word, read on a thread of its own, looked at while the helper works.
pub(super) struct Orders {
    word: Receiver<Told>,
    got: RefCell<Option<Told>>,
    /// The helper's own end is near ([`end_after`]).
    over: Arc<AtomicBool>,
}

impl Orders {
    /// Reads `input` until it says something or ends; `then` runs after that, on the same thread,
    /// with what it tells the helper by that its end is near.
    pub(super) fn read(
        input: impl Read + Send + 'static,
        then: impl FnOnce(&AtomicBool) + Send + 'static,
    ) -> Orders {
        let (send, word) = std::sync::mpsc::channel();
        let over = Arc::new(AtomicBool::new(false));
        let near = Arc::clone(&over);
        std::thread::spawn(move || {
            let _ = send.send(told(input));
            then(&near);
        });
        Orders {
            word,
            got: RefCell::new(None),
            over,
        }
    }

    /// The app's word, waited for up to `time`.
    pub(super) fn wait(&self, time: Duration) -> Option<Told> {
        let mut got = self.got.borrow_mut();
        if got.is_none() {
            *got = self.word.recv_timeout(time).ok();
        }
        got.clone()
    }

    /// Whether nobody waits for the point any more: cancelled, let go, or the app is gone.
    pub(super) fn given_up(&self) -> bool {
        self.wait(Duration::ZERO).is_some()
    }

    /// Whether only the time for one more look is left before this process is ended.
    fn over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

/// The helper's calls: it reads the points there are (`seen`: their numbers, none when they
/// couldn't be read), then, unless `cancelled` before, says it asks (`say`), begins the point and
/// ends it (`event`: `SRSetRestorePointW`'s event and number; its success, status and number). Its
/// answer, and what it saw.
pub(super) fn make(
    seen: impl FnOnce() -> Option<Vec<i64>>,
    mut event: impl FnMut(u32, i64) -> (bool, u32, i64),
    cancelled: impl Fn() -> bool,
    mut say: impl FnMut(Helper),
) -> (Helper, Option<Vec<i64>>) {
    use windows_sys::Win32::System::Restore::{BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE};
    // A failure without a status still isn't a success.
    let failure = |status: u32| if status == 0 { u32::MAX } else { status };
    let seen = seen();
    if cancelled() {
        return (Helper::NotAsked, seen);
    }
    say(Helper::Asking);
    let (ok, status, sequence) = event(BEGIN_SYSTEM_CHANGE, 0);
    if !ok {
        return (Helper::Refused(failure(status)), seen);
    }
    // Ended whether cancelled meanwhile or not: a cancelled point is finished, then removed.
    let (ok, status, _) = event(END_SYSTEM_CHANGE, sequence);
    let ended = if ok { 0 } else { failure(status) };
    (Helper::Begun { sequence, ended }, seen)
}

/// System Restore, as the helper works with it (tests play it).
pub(super) trait Windows {
    /// `SRSetRestorePointW`: the event, the number it ends and the description. Whether it
    /// succeeded, Windows' status and the number.
    fn event(&self, event: u32, sequence: i64, text: &str) -> (bool, u32, i64);
    /// Every point System Restore lists, given up on as soon as `stop` says so.
    fn list(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Point>, WmiError>;
    /// `SRRemoveRestorePoint`: Windows' status.
    fn remove(&self, number: u32) -> u32;
}

/// How long the helper waits, for each thing it waits for (changes.rs has the app's; tests have
/// their own).
#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// For its turn.
    pub(super) turn: Duration,
    /// For the app's word, its point ended.
    pub(super) linger: Duration,
    /// For its point in the list, when Windows says it couldn't finish it.
    pub(super) wait: Duration,
    /// For everything, once nobody waits for the point: its own end.
    pub(super) given_up: Duration,
    /// For the older points to have lasted beside it.
    pub(super) settle: Duration,
    /// Of that, what the time from one look to the next counts for at most.
    pub(super) step: Duration,
    /// What one look and the pause before it can take, and count for in its waits, at most.
    pub(super) look: Duration,
    /// Between two looks.
    pub(super) pause: Duration,
}

/// The helper's whole work for `text`, once it is started: its turn (the lock `turn_name`), the
/// point ([`make`]), then what the app says of it (`orders`), each answer said (`say`). The
/// process's exit code.
pub(super) fn help(
    text: &str,
    windows: &impl Windows,
    turn_name: &str,
    limits: &Limits,
    orders: &Orders,
    say: &mut dyn FnMut(Helper),
) -> u8 {
    let gone = || orders.given_up();
    let (answer, seen) = if turn(turn_name, limits.turn, gone) {
        make(
            || {
                let points = windows.list(&gone).ok()?;
                Some(points.iter().map(|(n, _)| i64::from(*n)).collect())
            },
            |event, sequence| windows.event(event, sequence, text),
            gone,
            &mut *say,
        )
    } else {
        (Helper::NotAsked, None)
    };
    say(answer);
    let Helper::Begun { sequence, ended } = answer else {
        return 1;
    };
    let before = match orders.wait(limits.linger) {
        Some(Told::Done) => return u8::from(ended != 0),
        Some(Told::Cancel(before)) => Some(before),
        // Nobody cancelled it: it is finished, and kept.
        Some(Told::LetGo) | None => None,
    };
    say(finish(
        sequence,
        text,
        &Older { before, seen },
        || windows.list(&|| false),
        |number| windows.remove(number),
        Looks {
            // One Windows is making is stayed for to this helper's own end; one it says it
            // couldn't finish, not for long.
            wait: if ended == 0 {
                limits.given_up
            } else {
                limits.wait
            },
            settle: limits.settle,
            step: limits.step,
            look: limits.look,
        },
        &Own {
            pause: limits.pause,
            orders,
        },
    ));
    u8::from(ended != 0)
}

/// Ends this process `time` from now (exit code 3), whatever its other threads wait for. `last`
/// before that it says so (`over`), so that a helper that isn't stuck ends by itself, with a last
/// word.
pub(super) fn end_after(time: Duration, last: Duration, over: &AtomicBool) {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    let last = last.min(time);
    wait_out(time - last, std::thread::sleep);
    over.store(true, Ordering::Relaxed);
    wait_out(last, std::thread::sleep);
    // SAFETY: ends this process, whose every other thread may be stuck in Windows: nothing of it
    // is waited for, as `exit` would.
    unsafe { TerminateProcess(GetCurrentProcess(), 3) };
}

/// Waits for `time`, in short steps (`sleep`). Up to Windows 7 a wait goes on counting while the PC
/// sleeps (from Windows 8 on it doesn't): so a sleep of the PC, however long, counts for one step.
/// Windows makes no point meanwhile, and one whose helper has ended is dropped.
pub(super) fn wait_out(time: Duration, mut sleep: impl FnMut(Duration)) {
    const STEP: Duration = Duration::from_secs(5);
    let mut left = time;
    while !left.is_zero() {
        let step = left.min(STEP);
        sleep(step);
        left -= step;
    }
}

/// The points there were before the helper's own.
pub(super) struct Older {
    /// In the app's list, which comes with a Cancel; none: nobody cancelled.
    pub(super) before: Option<Vec<i64>>,
    /// Seen by the helper itself right before it asked Windows; none when it couldn't see.
    pub(super) seen: Option<Vec<i64>>,
}

impl Older {
    /// Whether `sequence` is known to be one of them.
    fn hold(&self, sequence: i64) -> bool {
        [&self.before, &self.seen]
            .into_iter()
            .flatten()
            .any(|points| points.contains(&sequence))
    }

    /// Whether every point the helper saw is still in `points`.
    fn all_in(&self, points: &[Point]) -> bool {
        self.seen
            .as_ref()
            .is_some_and(|seen| seen.iter().all(|&n| listed(points, n)))
    }
}

/// How long a point is looked for in the list (`wait`; one look and the pause before it count for
/// `look` at most, so a sleep of the PC doesn't use it up), and how long the older points have to
/// be still there beside a cancelled one before it is removed (`settle`): Windows may delete one
/// to make room only after the new one shows. The time from one look to the next counts for `step` at
/// most: a longer one may be a PC asleep or a disk that hangs, when Windows deletes nothing either.
/// The time up to a look whose list couldn't be read doesn't count at all.
#[derive(Clone, Copy)]
pub(super) struct Looks {
    pub(super) wait: Duration,
    pub(super) settle: Duration,
    pub(super) step: Duration,
    pub(super) look: Duration,
}

/// The time as [`finish`] tells it, and its pauses (tests have a clock they set).
pub(super) trait Clock {
    fn now(&self) -> Instant;
    /// Between two looks.
    fn pause(&self);
    /// Whether only the time for one more look is left ([`Orders::over`]).
    fn over(&self) -> bool;
}

/// The computer's own, and the helper's end. An [`Instant`] doesn't follow the clock people
/// set, so setting it back or forward changes nothing. It does count the time the PC sleeps.
struct Own<'a> {
    pause: Duration,
    orders: &'a Orders,
}

impl Clock for Own<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn pause(&self) {
        std::thread::sleep(self.pause);
    }

    fn over(&self) -> bool {
        self.orders.over()
    }
}

/// Stays until System Restore lists the point `sequence`, made for `text` (`list`, a pause of
/// `clock` between two looks): Windows drops a point whose helper ends before it is whole, and may
/// have deleted an older one for it by then. A list that can't be read says nothing of the point,
/// whatever the reason: it is looked at again.
///
/// Within its daily limit Windows makes none and answers with an older one's number: that one is
/// listed, so the first look ends it. The list as it was before isn't enough to say so: were
/// Windows to number anew, a point being made could have a number from it.
///
/// Then a cancelled one is removed (`remove`: Windows' status), once every point the helper saw is
/// still there beside it, also after the settling time. It is left alone when nobody cancelled it,
/// when one of those is gone (this one took its room, and is the way back that is left), when it
/// isn't this helper's own (it is one of the `older` ones, or may be, or has another description),
/// and when it doesn't show in time or the helper's own end is near. The status of one left without
/// asking Windows is 0.
pub(super) fn finish(
    sequence: i64,
    text: &str,
    older: &Older,
    mut list: impl FnMut() -> Result<Vec<Point>, WmiError>,
    mut remove: impl FnMut(u32) -> u32,
    looks: Looks,
    clock: &impl Clock,
) -> Helper {
    let left = |status| Helper::Left { sequence, status };
    let kept = || match older.before {
        Some(_) => left(0),
        None => Helper::Listed(sequence),
    };
    let (mut waited, mut looked) = (Duration::ZERO, clock.now());
    // How long the older points have lasted beside it, and until when that is counted.
    let mut shows: Option<(Duration, Instant)> = None;
    loop {
        // What the list shows may be as old as the moment it was asked for: a slow read isn't time
        // the older points have lasted. So the settling time runs from the end of the first look
        // that shows the point to the start of the one that decides.
        let asked = clock.now();
        let points = list();
        if let Some((lasted, until)) = &mut shows {
            if points.is_ok() {
                *lasted += asked.saturating_duration_since(*until).min(looks.step);
                *until = asked;
            } else {
                *until = clock.now();
            }
        }
        if let Ok(points) = points {
            let own = points.iter().find(|(n, _)| i64::from(*n) == sequence);
            if let Some((number, listed)) = own {
                if older.before.is_none()
                    || older.hold(sequence)
                    || listed != text
                    || !older.all_in(&points)
                {
                    return kept();
                }
                let (lasted, _) = *shows.get_or_insert_with(|| (Duration::ZERO, clock.now()));
                if lasted >= looks.settle {
                    return match remove(*number) {
                        0 => Helper::Removed(sequence),
                        status => left(status),
                    };
                }
            } else {
                shows = None;
            }
        }
        let most = match shows {
            Some(_) => looks.wait + looks.settle,
            None => looks.wait,
        };
        let now = clock.now();
        waited += now.saturating_duration_since(looked).min(looks.look);
        looked = now;
        if waited >= most || clock.over() {
            return left(0);
        }
        clock.pause();
    }
}

/// The lock every helper takes before it asks Windows, one on the computer.
pub(super) const TURN_NAME: &str = r"Global\MisterCleaner.RestorePoint";

/// This helper's turn (the lock `name`), held until the process ends: one point at a time on the
/// computer, so none is told from a cancelled one still being finished and removed. False when an
/// earlier helper isn't done after `wait`, when `stop` says so first, or when the lock can't be
/// opened or waited for: without it nobody knows whose turn it is.
pub(super) fn turn(name: &str, wait: Duration, stop: impl Fn() -> bool) -> bool {
    use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
    let name = super::super::wide(name);
    // SAFETY: a NUL-terminated name; the handle is kept on purpose for the process's life.
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if mutex.is_null() {
        return false;
    }
    let started = Instant::now();
    loop {
        // SAFETY: a live handle.
        match unsafe { WaitForSingleObject(mutex, LOOK.as_millis() as u32) } {
            // Free, or its owner ended without giving it back, as every helper does.
            WAIT_OBJECT_0 | WAIT_ABANDONED => return true,
            WAIT_TIMEOUT if !stop() && started.elapsed() < wait => {}
            _ => return false,
        }
    }
}
