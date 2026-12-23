//! Restore points cancelled at each stage, and a WMI that doesn't answer, for real.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

use mcl_changes::{CancelledPoint, NoRestorePoint, RunStage};
use mcl_sysinfo::os::WmiError;

use super::super::super::cancel::{DONE, TURN_NAME, cancel_line, turn};
use super::super::super::{GIVEN_UP, Helper, Point};
use super::*;

/// The longest a cancelled call may take to return: the helper's last word, and a look.
const PROMPT: Duration = Duration::from_millis(1500);

/// Waits until no helper is at work (each holds the turn until it ends): longer than one that was
/// told to give its point up can take.
fn helpers_done() {
    let started = Instant::now();
    let longest = GIVEN_UP + Duration::from_secs(120);
    let free = std::thread::spawn(move || turn(TURN_NAME, longest, || false))
        .join()
        .unwrap();
    assert!(free, "a helper is still at work");
    eprintln!("no helper at work after {:.1?}", started.elapsed());
}

/// A restore point for `text`, cancelled `after` the call reaches `stage` (at once for none). Its
/// answer and how long the call went on after the Cancel.
fn cancelled_at(
    text: &str,
    stage: Option<RunStage>,
    after: Duration,
) -> (CancelledPoint, Duration) {
    let progress = RunProgress::new();
    let presser = std::thread::spawn({
        let progress: Arc<RunProgress> = progress.clone();
        let asked = stage.is_none();
        if asked {
            progress.cancel();
        }
        move || {
            while stage.is_some_and(|s| progress.stage() < s) {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(after);
            progress.cancel();
            Instant::now()
        }
    });
    let answer = system().create_restore_point(text, &progress);
    let returned = Instant::now();
    let took = returned.saturating_duration_since(presser.join().unwrap());
    eprintln!("cancelled at {stage:?} + {after:?}: {answer:?}, returned {took:.0?} later");
    match answer {
        Err(NoRestorePoint::Cancelled(point)) => (point, took),
        other => panic!("{other:?}"),
    }
}

/// Every point there was is still there, and none for `text`.
fn only(before: &[Point], text: &str) {
    let now = restore_points();
    eprintln!("restore points: {now:?}");
    for point in before {
        assert!(now.contains(point), "{point:?} is gone");
    }
    assert!(!now.iter().any(|(_, t)| t == text), "{text} was left");
}

/// After a Cancel nobody is worse off than before, whatever room Windows has for restore points: the
/// points there were are still there and the cancelled one (`text`) is gone, or Windows deleted an
/// older one to make room and the cancelled one stays in its place.
fn no_worse_off(before: &[Point], text: &str) {
    let now = restore_points();
    let gone: Vec<_> = before.iter().filter(|p| !now.contains(p)).collect();
    let stays = now.iter().any(|(_, t)| t == text);
    eprintln!("restore points before {before:?}, now {now:?}; gone {gone:?}");
    assert_eq!(stays, !gone.is_empty(), "{text}");
    assert!(before.is_empty() || !now.is_empty(), "no way back is left");
}

/// Cancelled where Windows has little room for restore points, so that a new one may cost the
/// oldest: a way back is always left.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_cancel_never_costs_the_way_back() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    let _limit = DailyLimit::set(0);
    point("Mister Cleaner test, kept").expect("a restore point");
    for stage in [RunStage::Making, RunStage::Listing] {
        let before = restore_points();
        assert!(!before.is_empty());
        let text = format!("Mister Cleaner test, little room at {stage:?}");
        cancelled_at(&text, Some(stage), Duration::ZERO);
        helpers_done();
        no_worse_off(&before, &text);
    }
}

/// Says that this test program is to be [`vm_app_to_be_killed`], and names its point.
const KILLED: &str = "MCL_VM_KILLED_APP";

/// An app that asks for a restore point, as a process of its own, to be killed meanwhile: it says
/// each stage it reaches.
#[test]
#[ignore = "test machines only: started by the next test"]
fn vm_app_to_be_killed() {
    let Ok(text) = std::env::var(KILLED) else {
        return;
    };
    elevated();
    let progress = RunProgress::new();
    std::thread::spawn({
        let progress: Arc<RunProgress> = progress.clone();
        move || {
            let mut said = None;
            loop {
                let stage = progress.stage();
                if said.replace(stage) != Some(stage) {
                    // Straight to the output: the test harness keeps what `println!` writes.
                    let mut out = std::io::stdout();
                    let _ = out.write_all(format!("\nstage {stage:?}\n").as_bytes());
                    let _ = out.flush();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    });
    let _ = system().create_restore_point(&text, &progress);
}

/// The app is killed while Windows makes its point, and while the point isn't listed yet: the
/// helper stays until it is whole and ends by itself, the point is kept, and so a way back is left
/// even when it cost the oldest. Run with little room for restore points and with plenty.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_an_app_killed_while_its_point_is_made_leaves_a_whole_one() {
    use std::os::windows::process::CommandExt;
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _limit = DailyLimit::set(0);
    point("Mister Cleaner test, kept").expect("a restore point");
    for stage in [RunStage::Making, RunStage::Listing] {
        helpers_done();
        let before = restore_points();
        assert!(!before.is_empty());
        let text = format!("Mister Cleaner test, app killed at {stage:?}");
        let name = concat!(module_path!(), "::vm_app_to_be_killed");
        let mut app = Command::new(std::env::current_exe().unwrap())
            .args([
                name.split_once("::").unwrap().1,
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(KILLED, &text)
            .stdout(Stdio::piped())
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let wanted = format!("stage {stage:?}");
        let reached = BufReader::new(app.stdout.take().unwrap())
            .lines()
            .any(|line| line.unwrap() == wanted);
        app.kill().unwrap();
        app.wait().unwrap();
        assert!(reached, "the app ended before {stage:?}");
        let listed = restore_points().iter().any(|(_, t)| *t == text);
        eprintln!("the app killed at {stage:?}; its point listed by then: {listed}");
        // Its turn can't come before the helper has ended.
        helpers_done();
        let now = restore_points();
        let gone: Vec<_> = before.iter().filter(|p| !now.contains(p)).collect();
        eprintln!("restore points before {before:?}, now {now:?}; gone {gone:?}");
        assert!(now.iter().any(|(_, t)| *t == text), "{text} isn't there");
    }
}

/// Needs room for all its points, as the next one does (`vssadmin resize shadowstorage`; `vm.rs`).
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_cancelled_restore_point_leaves_none_and_removes_no_other() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    let _limit = DailyLimit::set(0);
    // Somebody's way back, there all along.
    let kept = point("Mister Cleaner test, kept").expect("a restore point");
    let before = restore_points();
    // Before Windows is asked: nothing begins.
    let text = "Mister Cleaner test, cancelled first";
    let (point_was, took) = cancelled_at(text, None, Duration::ZERO);
    assert_eq!(point_was, CancelledPoint::NotAsked);
    assert!(took < PROMPT, "{took:?}");
    helpers_done();
    only(&before, text);
    // While Windows makes it, right at the start and further on.
    for after in [Duration::ZERO, Duration::from_secs(1)] {
        let text = format!("Mister Cleaner test, cancelled making {after:?}");
        let (point_was, took) = cancelled_at(&text, Some(RunStage::Making), after);
        assert!(
            matches!(point_was, CancelledPoint::BeingMade { .. }),
            "{point_was:?}"
        );
        assert!(took < PROMPT, "{took:?}");
        helpers_done();
        only(&before, &text);
    }
    // While it is looked for in the list, its number known.
    let text = "Mister Cleaner test, cancelled listing";
    let (point_was, took) = cancelled_at(text, Some(RunStage::Listing), Duration::ZERO);
    let CancelledPoint::BeingMade {
        sequence: Some(number),
    } = point_was
    else {
        panic!("{point_was:?}")
    };
    assert!(took < PROMPT, "{took:?}");
    assert!(number > kept.sequence);
    helpers_done();
    only(&before, text);
}

/// Asked for right after a cancelled one, a point waits for the cancelled one's end, is made, and
/// stays, as do the older ones.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_restore_point_right_after_a_cancelled_one_is_made() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    let _limit = DailyLimit::set(0);
    point("Mister Cleaner test, kept").expect("a restore point");
    for stage in [RunStage::Making, RunStage::Listing] {
        let before = restore_points();
        let text = format!("Mister Cleaner test, cancelled at {stage:?}");
        cancelled_at(&text, Some(stage), Duration::ZERO);
        let next = format!("Mister Cleaner test, after {stage:?}");
        let made = point(&next);
        eprintln!("asked for right after: {made:?}");
        only(&before, &text);
        assert_eq!(
            listed_as(made.expect("a restore point").sequence),
            Some(next)
        );
    }
}

/// The helper run by hand: what it says, `line` told to it once it has answered. It is started
/// without the rule an elevated app's helper has (`start.rs`), so it says nothing of that rule.
fn helper_told(text: &str, line: &str) -> Vec<Helper> {
    use std::os::windows::process::CommandExt;
    let mut child = Command::new(app_exe())
        .args(["--restore-point", text])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take();
    let mut said = Vec::new();
    for answer in BufReader::new(child.stdout.take().unwrap()).lines() {
        let answer = Helper::parse(&answer.unwrap()).expect("a line it can say");
        said.push(answer);
        if answer != Helper::Asking
            && let Some(mut input) = input.take()
        {
            input.write_all(line.as_bytes()).unwrap();
        }
    }
    eprintln!(
        "the helper, told {line:?}: {said:?}, {}",
        child.wait().unwrap()
    );
    said
}

/// An app that is gone while its helper waits for its turn wants no point any more: Windows isn't
/// asked, and the helper ends.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_helper_whose_app_is_gone_before_its_turn_asks_nothing() {
    use std::os::windows::process::CommandExt;
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    helpers_done();
    let before = restore_points();
    let (held, is_held) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        held.send(turn(TURN_NAME, Duration::ZERO, || false))
            .unwrap();
        let _ = released.recv();
    });
    assert!(is_held.recv().unwrap());
    let mut child = Command::new(app_exe())
        .args(["--restore-point", "Mister Cleaner test, app gone"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(3));
    assert!(child.try_wait().unwrap().is_none(), "it didn't wait");
    // The app's end of the pipe closes, as when its process ends.
    drop(child.stdin.take());
    let started = Instant::now();
    let said: Vec<_> = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(|line| Helper::parse(&line.unwrap()))
        .collect();
    let code = child.wait().unwrap();
    eprintln!("said {said:?}, {code}, {:.1?} later", started.elapsed());
    assert_eq!(said, [Some(Helper::NotAsked)]);
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(release);
    holder.join().unwrap();
    assert_eq!(restore_points(), before);
}

/// Within Windows' daily limit the helper is answered with an older point's number: a Cancel
/// never removes that one, whether the app named it or not.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_cancel_within_the_daily_limit_keeps_the_older_point() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    if build() < 9200 {
        eprintln!("this Windows has no daily limit: skipped");
        return;
    }
    let _log = printed_log();
    let mut limit = DailyLimit::set(0);
    let older = point("Mister Cleaner test, older").expect("a restore point");
    limit.to(24 * 60);
    let before = restore_points();
    let number = older.sequence as i64;
    let left = Helper::Left {
        sequence: number,
        status: 0,
    };
    // Also asked with the older point's own description, the app's list not naming it: only what
    // the helper saw itself keeps it then.
    for (text, line) in [
        ("Mister Cleaner test, never made", cancel_line(&before)),
        ("Mister Cleaner test, never made", cancel_line(&[])),
        ("Mister Cleaner test, older", cancel_line(&before)),
        ("Mister Cleaner test, older", cancel_line(&[])),
    ] {
        let said = helper_told(text, &line);
        assert_eq!(
            said,
            [
                Helper::Asking,
                Helper::Begun {
                    sequence: number,
                    ended: 0
                },
                left
            ]
        );
        assert_eq!(restore_points(), before);
    }
}

/// What Windows answers, and how fast, in the cases the lists can't tell apart: within the daily
/// limit, with the point it goes by removed; and whether its numbers go on once System Restore was
/// turned off and on. Printed, to be read: the helper relies on none of it.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_how_windows_numbers_restore_points() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let mut limit = DailyLimit::set(0);
    let ask = |what: &str| {
        let started = Instant::now();
        let said = helper_told(&format!("Mister Cleaner test, {what}"), DONE);
        let took = started.elapsed();
        let now = restore_points();
        eprintln!("NUMBERS {what}: {said:?} in {took:.1?}; listed {now:?}");
    };
    if build() >= 9200 {
        for others in [true, false] {
            limit.to(0);
            for (number, _) in restore_points() {
                super::super::super::remove_restore_point(number);
            }
            if others {
                point("Mister Cleaner test, another").expect("a restore point");
            }
            let last = point("Mister Cleaner test, last").expect("a restore point");
            limit.to(24 * 60);
            ask(&format!("within the day of {}, listed", last.sequence));
            super::super::super::remove_restore_point(last.sequence as u32);
            ask(&format!(
                "{} removed, others there: {others}",
                last.sequence
            ));
        }
        limit.to(0);
    }
    let last = point("Mister Cleaner test, before off and on").expect("a restore point");
    for verb in ["Disable", "Enable"] {
        let command = format!("{verb}-ComputerRestore -Drive '{}\\'", system_drive());
        let done = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &command])
            .stdin(Stdio::null())
            .status()
            .unwrap();
        assert!(done.success(), "{command}");
    }
    eprintln!("NUMBERS off and on; listed {:?}", restore_points());
    let next = point("Mister Cleaner test, after off and on").expect("a restore point");
    let goes_on = next.sequence > last.sequence;
    eprintln!(
        "NUMBERS {} before, {} after; they go on: {goes_on}",
        last.sequence, next.sequence
    );
}

/// The engine, cancelled while Windows makes its restore point: nothing is changed.
#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_batch_cancelled_at_its_restore_point_changes_nothing() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    let _limit = DailyLimit::set(0);
    let world = super::super::engine::World::new();
    world.fill();
    let mut probe = world.system();
    probe.sys.helper = Some(super::super::super::Program::Other(app_exe()));
    probe.points = true;
    // Somebody's way back.
    point("Mister Cleaner test, kept").expect("a restore point");
    let before = restore_points();
    let (mut engine, _) = Engine::open(probe, world.config()).expect("engine opens");
    let preview = engine.preview("Test, cancelled", world.changes());
    let to_make = preview.to_apply().count();
    let progress = RunProgress::new();
    let presser = std::thread::spawn({
        let progress = progress.clone();
        move || {
            while progress.stage() < RunStage::Making {
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(progress.cancel());
        }
    });
    let report = engine
        .run_with_progress(
            &preview,
            &mut |e: &mcl_changes::SysError| -> bool { panic!("asked about {e}") },
            &progress,
        )
        .expect("batch runs");
    presser.join().unwrap();
    eprintln!("the engine's restore point: {:?}", report.restore_point);
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert!(report.done.is_empty() && to_make > 0);
    // Previewed again, everything is still to be made, as before.
    let again = engine.preview("Test, again", world.changes());
    assert_eq!(again.to_apply().count(), to_make);
    helpers_done();
    no_worse_off(&before, "Mister Cleaner: Test, cancelled");
}

/// A process stopped in its tracks until dropped.
struct Suspended(std::os::windows::io::OwnedHandle);

/// `NtSuspendProcess` or `NtResumeProcess`: looked up, not imported, as Microsoft doesn't say which
/// Windows had them first.
fn nt(name: &std::ffi::CStr, process: &std::os::windows::io::OwnedHandle) -> i32 {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let ntdll: Vec<u16> = "ntdll.dll\0".encode_utf16().collect();
    // SAFETY: NUL-terminated names; ntdll.dll is in every process for its whole life.
    let f = unsafe { GetProcAddress(GetModuleHandleW(ntdll.as_ptr()), name.as_ptr().cast()) };
    let f = f.unwrap_or_else(|| panic!("no {name:?} in this Windows"));
    // SAFETY: both functions take one process handle and answer a status.
    let f: unsafe extern "system" fn(HANDLE) -> i32 = unsafe { std::mem::transmute(f) };
    // SAFETY: a live handle with the right to do so (`Suspended::new`).
    unsafe { f(process.as_raw_handle()) }
}

impl Suspended {
    fn new(pid: u32) -> Suspended {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SUSPEND_RESUME};
        // SAFETY: plain values; the handle returned is owned from here on.
        let handle = unsafe {
            let h = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
            assert!(!h.is_null(), "{}", std::io::Error::last_os_error());
            std::os::windows::io::OwnedHandle::from_raw_handle(h)
        };
        assert_eq!(nt(c"NtSuspendProcess", &handle), 0);
        Suspended(handle)
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        nt(c"NtResumeProcess", &self.0);
    }
}

/// WMI's service, stopped in its tracks.
fn silent_wmi() -> Suspended {
    let said = Command::new("sc.exe")
        .args(["queryex", "winmgmt"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&said.stdout).into_owned();
    let pid = said
        .lines()
        .find_map(|l| l.trim().strip_prefix("PID")?.split(':').nth(1))
        .and_then(|pid| pid.trim().parse().ok())
        .unwrap_or_else(|| panic!("{said}"));
    Suspended::new(pid)
}

/// WMI's service stopped in its tracks: connecting ends by Windows' own limit, and its code is
/// known as a time-out; a query on a connection made before, which Windows gives no limit, ends
/// by ours, and its thread comes back once WMI does.
#[test]
#[ignore = "test machines only: stops WMI's service in its tracks for some minutes"]
fn vm_a_wmi_that_does_not_answer_is_a_time_out() {
    use super::super::super::super::wmi;

    use std::sync::mpsc::channel;
    static BEHIND: wmi::Places = wmi::Places::new(4);
    elevated();
    let query = "SELECT BuildNumber FROM Win32_OperatingSystem";
    let two_minutes = Duration::from_secs(120);
    // Connected while WMI answers, asked once it doesn't.
    let (connected, is_connected) = channel();
    let (silenced, is_silent) = channel::<()>();
    let asking = std::thread::spawn(move || {
        let started = Instant::now();
        let got = wmi::within(&BEHIND, Duration::from_secs(30), &|| false, move || {
            let _com = wmi::Com::start()?;
            let services = wmi::connect(r"root\cimv2")?;
            connected.send(()).unwrap();
            is_silent.recv().unwrap();
            wmi::rows(&services, query, wmi::Cut::Kept)
        });
        (got, started.elapsed())
    });
    is_connected.recv().unwrap();
    let silent = silent_wmi();
    silenced.send(()).unwrap();
    let started = Instant::now();
    let connecting = wmi::query(r"root\cimv2", query);
    eprintln!(
        "connecting: {:?} after {:.1?}",
        connecting.as_ref().map(Vec::len),
        started.elapsed()
    );
    let (asked, took) = asking.join().unwrap();
    let behind = BEHIND.taken().behind;
    eprintln!(
        "a query on a connection made before: {:?} after {took:.1?}, {behind} left behind",
        asked.as_ref().map(Vec::len)
    );
    drop(silent);
    let started = Instant::now();
    while BEHIND.taken().behind > 0 && started.elapsed() < two_minutes {
        std::thread::sleep(Duration::from_millis(50));
    }
    eprintln!(
        "{} left behind {:.1?} after WMI came back",
        BEHIND.taken().behind,
        started.elapsed()
    );
    assert_eq!(connecting, Err(WmiError::TimedOut));
    assert_eq!(asked, Err(WmiError::TimedOut));
    assert_eq!((behind, BEHIND.taken().behind), (1, 0));
    assert_eq!(wmi::query(r"root\cimv2", query).map(|r| r.len()), Ok(1));
}
