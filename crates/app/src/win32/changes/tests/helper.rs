//! The restore point helper as the process it is, its app gone or out of patience, with limits of
//! moments and a Windows played by the test: this test program starts itself as the helper
//! ([`played_helper`]), and the two share a folder. Nothing asks the real System Restore.
//!
//! The played Windows does what the real one was seen to do (docs/ARCHITECTURE.md): it finishes a
//! point only after `END_SYSTEM_CHANGE` has returned, drops it when the process that asked has
//! ended by then, and may have deleted the oldest point to make room for it either way.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mcl_changes::{CancelledPoint, ErrorKind, NoRestorePoint, RestorePointResult, RunProgress};
use mcl_changes::{RunStage, SysResult};
use mcl_sysinfo::os::WmiError;

use super::super::super::tests::Scratch;
use super::super::cancel::{Limits, Orders, Windows, cancel_line, end_after, help};
use super::super::start::{Started, piped};
use super::super::{Helper, Point, RESTORE_POINT_NO_TURN, RESTORE_POINT_SKIPPED, Waits, asked_for};
use super::{scratch, unique};

const TEXT: &str = "Mister Cleaner: Test";
/// What [`played_helper`] writes before anything of the helper's: the test harness writes too.
const READY: &str = "the played helper runs";
/// Says where the shared folder is, to a test program that is to be the helper.
const FOLDER: &str = "MCL_PLAYED_HELPER";
const LONG: Duration = Duration::from_secs(3600);
/// No helper of these tests needs as long, on a busy computer either (starting one can take many
/// seconds there); a test that waits so long has failed.
const HANGS: Duration = Duration::from_secs(60);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// What a played helper goes by.
#[derive(Clone, Copy)]
struct Play {
    limits: Limits,
    /// The number `BEGIN_SYSTEM_CHANGE` gives.
    number: i64,
    /// How long it takes, unless the test says before that that it is over ([`Computer::go_on`]).
    begin: Duration,
    /// What `END_SYSTEM_CHANGE` answers (0: done).
    end_status: u32,
    /// How long after it the point is whole; none: it never is.
    whole: Option<Duration>,
    /// Making room for it costs the oldest point there is.
    costs: bool,
    /// The list can't be read from then until the point is whole.
    unreadable: bool,
}

const PLAY: Play = Play {
    limits: Limits {
        turn: LONG,
        linger: LONG,
        wait: LONG,
        given_up: LONG,
        settle: ms(100),
        step: LONG,
        look: ms(1000),
        pause: ms(20),
    },
    number: 8,
    begin: ms(400),
    end_status: 0,
    whole: Some(ms(800)),
    costs: true,
    unreadable: false,
};

// ---- The shared folder: `list`, whose last line is the list now, and `events` ----

fn add_line(file: &Path, line: &str) {
    let mut f = std::fs::File::options()
        .create(true)
        .append(true)
        .open(file)
        .unwrap();
    f.write_all(format!("{line}\n").as_bytes()).unwrap();
}

/// The list as it is now, as the helper and the app read it.
fn list_now(folder: &Path) -> Result<Vec<Point>, WmiError> {
    let all = std::fs::read_to_string(folder.join("list")).unwrap();
    let line = all.lines().next_back().unwrap();
    if line == "unreadable" {
        return Err(WmiError::Denied);
    }
    let point = |p: &str| {
        let (number, text) = p.split_once('=').unwrap();
        (number.parse().unwrap(), text.to_owned())
    };
    let points = line.split('|').filter(|p| !p.is_empty());
    Ok(points.map(point).collect())
}

fn set_list(folder: &Path, points: &[Point]) {
    let line: Vec<_> = points.iter().map(|(n, t)| format!("{n}={t}")).collect();
    add_line(&folder.join("list"), &line.join("|"));
}

fn events(folder: &Path) -> Vec<String> {
    let all = std::fs::read_to_string(folder.join("events")).unwrap_or_default();
    all.lines().map(str::to_owned).collect()
}

// ---- The helper's side ----

/// Windows as the helper's process sees it.
struct Shared {
    folder: PathBuf,
    number: i64,
    begin: Duration,
    end_status: u32,
}

impl Windows for Shared {
    fn event(&self, event: u32, sequence: i64, _: &str) -> (bool, u32, i64) {
        use windows_sys::Win32::System::Restore::BEGIN_SYSTEM_CHANGE;
        let events = self.folder.join("events");
        if event == BEGIN_SYSTEM_CHANGE {
            add_line(&events, "begin");
            let (started, over) = (Instant::now(), self.folder.join("begin over"));
            while started.elapsed() < self.begin && !over.exists() {
                std::thread::sleep(ms(5));
            }
            return (true, 0, self.number);
        }
        add_line(&events, &format!("end {sequence}"));
        (self.end_status == 0, self.end_status, sequence)
    }

    fn list(&self, _: &dyn Fn() -> bool) -> Result<Vec<Point>, WmiError> {
        list_now(&self.folder)
    }

    fn remove(&self, number: u32) -> u32 {
        add_line(&self.folder.join("events"), &format!("remove {number}"));
        0
    }
}

/// The helper: the program's own work ([`help`]), with the test's Windows and limits.
#[test]
#[ignore = "the tests of the helper start it as a process of their own"]
fn played_helper() {
    let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
        return;
    };
    // Nobody reads its error output: what it dies of is told in the folder.
    let told = folder.join("panic");
    std::panic::set_hook(Box::new(move |what| {
        let _ = std::fs::write(&told, what.to_string());
    }));
    let play = std::fs::read_to_string(folder.join("play")).unwrap();
    let mut lines = play.lines();
    let lock = lines.next().unwrap();
    let mut next = || lines.next().unwrap().parse::<u64>().unwrap();
    let limits = Limits {
        turn: ms(next()),
        linger: ms(next()),
        wait: ms(next()),
        given_up: ms(next()),
        settle: ms(next()),
        step: ms(next()),
        look: ms(next()),
        pause: ms(next()),
    };
    let begin = ms(next());
    let end_status = next() as u32;
    let number = next() as i64;
    // Straight to the output: the test harness keeps what `println!` writes.
    let say = |line: &str| {
        let mut out = std::io::stdout();
        let _ = out.write_all(format!("{line}\n").as_bytes());
        let _ = out.flush();
    };
    say(&format!("\n{READY}"));
    let orders = Orders::read(std::io::stdin(), move |over| {
        end_after(limits.given_up, limits.look, over);
    });
    let windows = Shared {
        folder,
        number,
        begin,
        end_status,
    };
    let code = help(TEXT, &windows, lock, &limits, &orders, &mut |line| {
        say(&line.line());
    });
    std::process::exit(code.into());
}

// ---- The app's side ----

/// What a played helper says, without what the test harness wrote before.
struct AfterReady(BufReader<Box<dyn Read + Send>>, bool);

impl Read for AfterReady {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while !self.1 {
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                return Ok(0);
            }
            self.1 = line.trim_end() == READY;
        }
        self.0.read(buf)
    }
}

/// A played computer: the points there are, and the helpers asked.
struct Computer {
    _tmp: Scratch,
    folder: PathBuf,
    lock: String,
    /// The helpers started, the oldest first.
    helpers: Mutex<Vec<OwnedHandle>>,
}

impl Computer {
    /// With one restore point: the last way back there is.
    fn new() -> Computer {
        let tmp = scratch();
        let folder = tmp.path().to_path_buf();
        set_list(&folder, &before());
        Computer {
            _tmp: tmp,
            folder,
            lock: format!(r"Local\mcl-played-{}", unique()),
            helpers: Mutex::new(Vec::new()),
        }
    }

    /// A helper started for `play`.
    fn start(&self, play: &Play) -> SysResult<Started> {
        let l = &play.limits;
        let mut lines = vec![self.lock.clone()];
        let times = [
            l.turn, l.linger, l.wait, l.given_up, l.settle, l.step, l.look, l.pause,
        ];
        lines.extend(times.map(|t| t.as_millis().to_string()));
        lines.push(play.begin.as_millis().to_string());
        lines.push(play.end_status.to_string());
        lines.push(play.number.to_string());
        std::fs::write(self.folder.join("play"), lines.join("\n")).unwrap();
        let mut command = Command::new(std::env::current_exe().unwrap());
        let name = concat!(module_path!(), "::played_helper");
        let (_, name) = name.split_once("::").unwrap();
        command
            .args([name, "--exact", "--ignored", "--nocapture"])
            .env(FOLDER, &self.folder);
        let mut started = piped(command).unwrap();
        let handle = started.process.try_clone().unwrap();
        self.helpers.lock().unwrap().push(handle);
        started.said = Box::new(AfterReady(BufReader::new(started.said), false));
        Ok(started)
    }

    /// Whether the helper `n` ends within `time`, and its exit code.
    fn ends_within(&self, n: usize, time: Duration) -> Option<u32> {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        let helpers = self.helpers.lock().unwrap();
        let handle = helpers[n].as_raw_handle();
        let mut code = 0;
        // SAFETY: a live process handle; `code` outlives the call.
        unsafe {
            (WaitForSingleObject(handle, time.as_millis() as u32) == WAIT_OBJECT_0)
                .then(|| GetExitCodeProcess(handle, &mut code))
                .map(|_| code)
        }
    }

    /// Waits for the event `what`; no longer than there is a helper it can come from.
    fn until(&self, what: &str) {
        let started = Instant::now();
        loop {
            // Asked first: what a helper did before it ended is there by then.
            let ended = self.all_ended();
            let events = events(&self.folder);
            if events.iter().any(|e| e == what) {
                return;
            }
            if let Some(codes) = ended {
                let why = std::fs::read_to_string(self.folder.join("panic")).unwrap_or_default();
                panic!("no {what} after {events:?}: ended with {codes:?} {why}");
            }
            assert!(
                started.elapsed() < HANGS,
                "{what} never came after {events:?}"
            );
            std::thread::sleep(ms(5));
        }
    }

    /// The exit codes of the helpers started, once none of them runs.
    fn all_ended(&self) -> Option<Vec<u32>> {
        let count = self.helpers.lock().unwrap().len();
        let codes: Option<Vec<u32>> = (0..count)
            .map(|n| self.ends_within(n, Duration::ZERO))
            .collect();
        codes.filter(|codes| !codes.is_empty())
    }

    /// `BEGIN_SYSTEM_CHANGE` is over now, however long it was to take.
    fn go_on(&self) {
        std::fs::write(self.folder.join("begin over"), "").unwrap();
    }

    /// Windows' part, for the first helper: its point made whole after `END_SYSTEM_CHANGE`, or
    /// dropped when the helper has ended by then.
    fn finish(&self, play: &Play) {
        self.until("end 8");
        if play.unreadable {
            add_line(&self.folder.join("list"), "unreadable");
        }
        let Some(whole) = play.whole else { return };
        std::thread::sleep(whole);
        let mut points = before();
        if play.costs {
            points.remove(0);
        }
        if self.ends_within(0, Duration::ZERO).is_none() {
            points.push((8, TEXT.to_owned()));
        }
        set_list(&self.folder, &points);
    }

    /// A restore point asked for as the app does, Windows doing its part meanwhile. `list`: the
    /// app's own view of the list. The app waits for an answer only once the helper has asked
    /// Windows, however long that took it; and Windows goes on at the latest when the app has its
    /// own answer.
    fn asked(
        &self,
        play: &Play,
        waits: &Waits,
        progress: &RunProgress,
        list: &(dyn Fn() -> Result<Vec<Point>, WmiError> + Sync),
    ) -> RestorePointResult {
        std::thread::scope(|s| {
            s.spawn(|| self.finish(play));
            let start = || {
                let started = self.start(play);
                self.until("begin");
                started
            };
            let got = asked_for(TEXT, &start, &|_| list(), waits, progress);
            self.go_on();
            got
        })
    }

    fn list(&self) -> Vec<Point> {
        list_now(&self.folder).unwrap()
    }

    fn removed(&self) -> bool {
        events(&self.folder).iter().any(|e| e == "remove 8")
    }
}

impl Drop for Computer {
    /// None is left when a test fails.
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::TerminateProcess;
        for helper in self
            .helpers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            // SAFETY: a process this test started, by the handle it was given for it.
            unsafe { TerminateProcess(helper.as_raw_handle(), 9) };
        }
        for n in 0..self.helpers.get_mut().map_or(0, |h| h.len()) {
            let _ = self.ends_within(n, HANGS);
        }
    }
}

fn before() -> Vec<Point> {
    vec![(7, "Setup".to_owned())]
}

fn own() -> Point {
    (8, TEXT.to_owned())
}

const WAITS: Waits = Waits {
    before: LONG,
    helper: LONG,
    listed: LONG,
    pause: ms(20),
};

/// The lines a helper says, one at a time.
fn lines(said: Box<dyn Read + Send>) -> impl Iterator<Item = Helper> {
    BufReader::new(said)
        .lines()
        .map(|line| Helper::parse(&line.unwrap()).expect("a line it can say"))
}

/// The app closed, or crashed, while Windows makes the point: the helper stays until it is whole,
/// as its room may have cost the last older one, and leaves it: nobody cancelled it.
#[test]
fn a_point_is_finished_and_kept_when_the_app_is_gone() {
    for after_its_answer in [false, true] {
        let pc = Computer::new();
        let Started { input, said, .. } = pc.start(&PLAY).unwrap();
        let mut said = lines(said);
        assert_eq!(said.next(), Some(Helper::Asking));
        if after_its_answer {
            assert!(matches!(said.next(), Some(Helper::Begun { .. })));
        }
        // Both its ends of the pipes close, as when its process ends.
        drop((input, said));
        pc.finish(&PLAY);
        assert_eq!(pc.list(), [own()], "no way back is left");
        assert_eq!(pc.ends_within(0, HANGS), Some(0));
        assert!(!pc.removed());
    }
}

/// The app has waited long enough for the answer: it goes on without the point, and the helper
/// isn't ended while Windows makes it.
#[test]
fn a_helper_that_answers_too_late_is_let_go_not_ended() {
    let pc = Computer::new();
    let waits = Waits {
        helper: ms(300),
        ..WAITS
    };
    let play = Play {
        begin: LONG,
        ..PLAY
    };
    let got = pc.asked(&play, &waits, &RunProgress::new(), &|| Ok(pc.list()));
    let Err(NoRestorePoint::Failed(e)) = got else {
        panic!("{got:?}")
    };
    assert!(e.detail.contains("didn't answer in time"), "{e}");
    assert_eq!(pc.list(), [own()], "no way back is left");
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert!(!pc.removed());
}

/// The app can't read the list after the point is made: it doesn't report one, and the helper
/// still stays until Windows is done.
#[test]
fn a_list_the_app_cannot_read_does_not_cost_the_point() {
    let pc = Computer::new();
    let list = || match events(&pc.folder).is_empty() {
        true => Ok(pc.list()),
        false => Err(WmiError::Denied),
    };
    let got = pc.asked(&PLAY, &WAITS, &RunProgress::new(), &list);
    let Err(NoRestorePoint::Failed(e)) = got else {
        panic!("{got:?}")
    };
    assert!(e.detail.contains("numbered the restore point 8"), "{e}");
    assert_eq!(pc.list(), [own()], "no way back is left");
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert!(!pc.removed());
}

/// Nor does a list the helper itself can't read for a while, cancelled or not.
#[test]
fn a_list_the_helper_cannot_read_does_not_cost_the_point() {
    let play = Play {
        unreadable: true,
        ..PLAY
    };
    for line in ["", &cancel_line(&before())] {
        let pc = Computer::new();
        let Started {
            mut input, said, ..
        } = pc.start(&play).unwrap();
        let mut said = lines(said);
        assert_eq!(said.next(), Some(Helper::Asking));
        input.write_all(line.as_bytes()).unwrap();
        drop(input);
        pc.finish(&play);
        assert_eq!(pc.list(), [own()], "told {line:?}: no way back is left");
        assert_eq!(pc.ends_within(0, HANGS), Some(0));
        assert!(!pc.removed(), "it cost an older one");
    }
}

/// An app that hangs says nothing for longer than the helper waits for its word: the point is
/// finished all the same.
#[test]
fn a_point_is_finished_when_the_app_says_nothing() {
    let play = Play {
        limits: Limits {
            linger: ms(100),
            ..PLAY.limits
        },
        ..PLAY
    };
    let pc = Computer::new();
    let _app = pc.start(&play).unwrap();
    pc.finish(&play);
    assert_eq!(pc.list(), [own()], "no way back is left");
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
}

/// A Cancel still removes the point, and only a Cancel does.
#[test]
fn a_cancelled_point_is_still_finished_then_removed() {
    let play = Play {
        begin: LONG,
        costs: false,
        ..PLAY
    };
    let pc = Computer::new();
    let progress = RunProgress::new();
    let got = std::thread::scope(|s| {
        s.spawn(|| {
            // Once the app has read that Windows is asked.
            let started = Instant::now();
            while progress.stage() != RunStage::Making
                && pc.all_ended().is_none()
                && started.elapsed() < HANGS
            {
                std::thread::sleep(ms(5));
            }
            let stage = progress.stage();
            // In every case, or the others would wait for it.
            progress.cancel();
            pc.go_on();
            assert_eq!(stage, RunStage::Making);
        });
        pc.asked(&play, &WAITS, &progress, &|| Ok(pc.list()))
    });
    // Its number too, when the helper answers while the app still waits for its last word.
    let Err(NoRestorePoint::Cancelled(CancelledPoint::BeingMade { sequence })) = got else {
        panic!("{got:?}")
    };
    assert!(matches!(sequence, None | Some(8)), "{sequence:?}");
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert!(pc.removed());
    assert_eq!(pc.list(), [before(), vec![own()]].concat());
}

/// A point that is listed is reported, and its helper has nothing left to wait for: it ends on the
/// app's word. Its own list never shows the point here, so without that word it would stay.
#[test]
fn a_listed_point_ends_its_helper_at_once() {
    let play = Play {
        whole: None,
        ..PLAY
    };
    let pc = Computer::new();
    let progress = RunProgress::new();
    let list = || match events(&pc.folder).iter().any(|e| e == "end 8") {
        true => Ok(vec![own()]),
        false => Ok(before()),
    };
    let got = pc.asked(&play, &WAITS, &progress, &list);
    assert_eq!(got.map(|point| point.sequence), Ok(8));
    assert_eq!(progress.stage(), RunStage::Listing);
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert!(!pc.removed());
}

/// The helper's own end: Windows never comes back, or never lists the point. The app gone, it ends
/// all the same, and the next helper has its turn. One that isn't stuck in Windows ends by itself a
/// look earlier, and its last word is that its point is left to Windows.
#[test]
fn a_helper_windows_keeps_waiting_ends_by_itself() {
    let hangs = Play {
        begin: LONG,
        ..PLAY
    };
    let never_listed = Play {
        whole: None,
        ..PLAY
    };
    for (play, by_itself) in [(hangs, false), (never_listed, true)] {
        // The one that ends by itself has time to, however busy the computer is.
        let (given_up, look) = match by_itself {
            true => (HANGS + ms(1500), HANGS),
            false => (ms(1500), ms(500)),
        };
        let limits = Limits {
            given_up,
            look,
            ..PLAY.limits
        };
        let play = Play { limits, ..play };
        let pc = Computer::new();
        let Started { input, said, .. } = pc.start(&play).unwrap();
        pc.until("begin");
        let gone = Instant::now();
        drop(input);
        let last = by_itself.then(|| lines(said).last());
        let code = pc.ends_within(0, HANGS);
        assert_eq!(code, Some(if by_itself { 0 } else { 3 }));
        let took = gone.elapsed();
        assert!(took >= ms(1400), "{took:?}: too early");
        if let Some(last) = last {
            let left = Helper::Left {
                sequence: 8,
                status: 0,
            };
            assert_eq!(last, Some(left));
        }
        // It let go of its turn.
        let next = Play {
            limits: Limits {
                turn: HANGS,
                ..PLAY.limits
            },
            begin: Duration::ZERO,
            ..PLAY
        };
        let next = pc.start(&next).unwrap();
        assert_eq!(lines(next.said).next(), Some(Helper::Asking));
    }
}

/// A second helper whose turn doesn't come in time: Windows isn't asked, and the person is told
/// that an earlier point may not be finished.
#[test]
fn a_helper_whose_turn_does_not_come_asks_nothing() {
    let pc = Computer::new();
    let first = Play {
        begin: LONG,
        ..PLAY
    };
    let _first = pc.start(&first).unwrap();
    pc.until("begin");
    let second = Play {
        limits: Limits {
            turn: ms(300),
            ..PLAY.limits
        },
        ..PLAY
    };
    let progress = RunProgress::new();
    let start = || pc.start(&second);
    let got = asked_for(TEXT, &start, &|_| Ok(pc.list()), &WAITS, &progress);
    let Err(NoRestorePoint::Failed(e)) = got else {
        panic!("{got:?}")
    };
    assert_eq!(
        (e.kind, &*e.detail),
        (ErrorKind::InUse, RESTORE_POINT_NO_TURN)
    );
    assert_eq!(pc.ends_within(1, HANGS), Some(1));
    assert_eq!(events(&pc.folder), ["begin"]);
}

/// Windows says that it couldn't finish the point: it is looked for a short while only, so that
/// the next one doesn't wait for nothing.
#[test]
fn a_point_windows_could_not_finish_is_not_waited_for_long() {
    let play = Play {
        limits: Limits {
            wait: ms(300),
            ..PLAY.limits
        },
        end_status: 5,
        whole: None,
        ..PLAY
    };
    let pc = Computer::new();
    let got = pc.asked(&play, &WAITS, &RunProgress::new(), &|| Ok(pc.list()));
    assert!(matches!(got, Err(NoRestorePoint::Failed(_))), "{got:?}");
    assert_eq!(pc.ends_within(0, HANGS), Some(1));
}

/// Within Windows' daily limit it reports success, makes nothing and gives an older point's
/// number: that one is listed, so the helper has nothing to stay for, also when nobody tells it so.
#[test]
fn a_helper_answered_with_a_listed_number_ends_at_once() {
    let play = Play {
        number: 7,
        whole: None,
        ..PLAY
    };
    let pc = Computer::new();
    drop_when_asked(pc.start(&play).unwrap());
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    let pc = Computer::new();
    skipped(&pc, &play);
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert_eq!(pc.list(), before());
    assert!(!events(&pc.folder).iter().any(|e| e.starts_with("remove")));
}

/// A number below the newest one there was, and not listed: an older point's that was removed, or,
/// were Windows to number anew, a new one's being made. The app waits no longer; the helper, in
/// doubt, stays until it is there.
#[test]
fn a_number_that_may_be_a_new_points_is_stayed_for() {
    let play = Play {
        number: 5,
        whole: None,
        ..PLAY
    };
    let pc = Computer::new();
    skipped(&pc, &play);
    assert_eq!(pc.ends_within(0, ms(1000)), None, "it didn't stay");
    set_list(&pc.folder, &[(5, TEXT.to_owned())]);
    assert_eq!(pc.ends_within(0, HANGS), Some(0));
    assert!(!events(&pc.folder).iter().any(|e| e.starts_with("remove")));
}

/// The app, answered as `play` says, reports that the point was skipped.
fn skipped(pc: &Computer, play: &Play) {
    let start = || pc.start(play);
    let progress = RunProgress::new();
    let got = asked_for(TEXT, &start, &|_| Ok(pc.list()), &WAITS, &progress);
    let Err(NoRestorePoint::Failed(e)) = got else {
        panic!("{got:?}")
    };
    assert_eq!(e.detail, RESTORE_POINT_SKIPPED);
}

/// The app is gone once Windows is asked.
fn drop_when_asked(started: Started) {
    let Started { input, said, .. } = started;
    assert_eq!(lines(said).next(), Some(Helper::Asking));
    drop(input);
}
