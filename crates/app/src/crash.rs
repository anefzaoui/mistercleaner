//! Crash and freeze reports, the app's side (mcl-crash has the rest), as Mister Download
//! Manager's `crates/app/src/crash.rs` does it, cut to what Mister Cleaner needs. At start the
//! running copy starts its monitor (itself with `--crash-monitor`, [`start`]), which writes a
//! minidump of every thread from outside when Mister Cleaner:
//! - crashes natively (win32.rs attaches crash-handler),
//! - panics (the hook here sends the message, then asks for the dump),
//! - or freezes: a watchdog thread sees a stretch of a frame run past [`FREEZE_AFTER`] and asks
//!   for a dump while the window is still stuck. A frame is two timed stretches, its logic and
//!   its drawing; the waits between frames aren't timed.
//!
//! The monitor writes the report beside the dump and leaves ([`monitor_main`]); the next start
//! offers it (crashui.rs). Nothing is ever sent by itself. Without a monitor (it couldn't start)
//! Mister Cleaner runs on without crash reports.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mcl_crash::client::Reporter;
use mcl_crash::protocol::{AppState, Busy, Freeze, Kind, Notes, Panic, Session};

/// A stretch of a frame running this long is a freeze (Windows calls a window "Not responding"
/// after 5 s).
pub const FREEZE_AFTER: Duration = Duration::from_secs(8);

/// How often the watchdog looks.
const TICK: Duration = Duration::from_millis(500);

/// A watchdog tick this much later than asked is the computer waking from sleep (Windows'
/// monotonic clock counts the sleep): a stretch's time is counted from the wake, not from before.
const SLEPT: Duration = Duration::from_secs(5);

/// A stretch this long is logged: the window answered, but slowly enough to be felt.
const SLOW: Duration = Duration::from_millis(1000);

/// How long a report waits for the log's last lines to be in the file (the log writes on its own
/// thread); the monitor also gets them from memory, sent with a panic or a freeze.
const LOG_FOR_A_REPORT: Duration = Duration::from_secs(1);

static REPORTER: OnceLock<Arc<Reporter>> = OnceLock::new();
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// When the window thread's current stretch began (ms since [`EPOCH`], + 1); 0 between them.
static STRETCH: AtomicU64 = AtomicU64::new(0);
/// Which part of the frame the stretch is ([`LOGIC`] or [`DRAWING`]).
static PART: AtomicU8 = AtomicU8::new(DRAWING);
const LOGIC: u8 = 0;
const DRAWING: u8 = 1;
/// A freeze was reported and the window hasn't answered since.
static FROZEN: AtomicBool = AtomicBool::new(false);
/// A panic was reported: one dump per run (a panic while the first unwinds adds nothing).
static PANICKED: AtomicBool = AtomicBool::new(false);
/// The window thread's id as Windows knows it.
static UI_THREAD: OnceLock<u32> = OnceLock::new();

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Start the monitor and catch crashes, panics and freezes. Called on the window thread, once
/// this process is the running copy and its log has started; `data` is the data folder, whose
/// `crashes` folder the monitor writes in. `dark`: the theme the window starts with, for the
/// report. False when crash reports are off for this run (the log says why).
pub fn start(data: &Path, dark: bool) -> bool {
    let _ = EPOCH.set(Instant::now());
    let _ = UI_THREAD.set(crate::win32::thread_id());
    // A crash test opens no error box of Windows' own; the monitor inherits the mode.
    if test().is_some() {
        crate::win32::quiet_errors();
    }
    // The monitor's place, made now with the data folder's own rule (it only checks it).
    let crashes = mcl_crash::report::crashes_dir(data);
    if let Err(e) = mcl_ipc::private_dir(&crashes) {
        tracing::warn!("crash reports are off: their folder can't be made ({e})");
        return false;
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!("crash reports are off: the program's path isn't known ({e})");
            return false;
        }
    };
    let Some(reporter) = Reporter::start(&exe, data) else {
        return false;
    };
    reporter.session(&session(dark));
    if !crate::win32::attach_crash_handler(reporter.clone()) {
        tracing::warn!("crash reports: native crashes won't be caught");
    }
    let pid = reporter.monitor_pid().unwrap_or_default();
    let _ = REPORTER.set(reporter);
    std::panic::set_hook(hook(std::panic::take_hook(), report_panic));
    let watching = std::thread::Builder::new()
        .name("freeze watchdog".into())
        .spawn(watchdog);
    if let Err(e) = watching {
        tracing::warn!("crash reports: freezes won't be caught ({e})");
    }
    crate::win32::on_session_end(ending);
    tracing::info!("crash reports on: monitor {pid}");
    true
}

/// The session's description for the report.
fn session(dark: bool) -> Session {
    let install = if mcl_ipc::portable_dir().is_some() {
        "A portable copy"
    } else if cfg!(debug_assertions) {
        "Built from source (debug)"
    } else {
        "Installed"
    };
    Session {
        version: mcl_version::Version::current().display(),
        commit: option_env!("MCL_COMMIT")
            .unwrap_or("not recorded")
            .to_owned(),
        install: install.to_owned(),
        os: "Windows".to_owned(),
        os_version: crate::win32::windows_version(),
        arch: std::env::consts::ARCH.to_owned(),
        // Mister Cleaner speaks English only for now.
        language: "English".to_owned(),
        dark,
        pid: std::process::id(),
        exe: std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        started: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        renderer: "OpenGL (glow)".to_owned(),
    }
}

/// A panic hook, as `std::panic::set_hook` takes it.
type Hook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Sync + Send + 'static>;

/// A panic as the report has it: its message, where, on which thread, and Rust's backtrace.
fn panic_of(info: &std::panic::PanicHookInfo<'_>) -> Panic {
    Panic {
        message: info
            .payload_as_str()
            .unwrap_or("(a panic without a message)")
            .to_owned(),
        location: info.location().map(|l| l.to_string()).unwrap_or_default(),
        thread: std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned(),
        backtrace: std::backtrace::Backtrace::force_capture().to_string(),
    }
}

/// The panic hook: `record` has the panic first ([`report_panic`]: the monitor writes its dump),
/// then the hook it replaces (`previous`, Rust's own) runs, and the panic goes on: on the window
/// thread it ends Mister Cleaner, on another it ends that thread.
fn hook(previous: Hook, record: fn(Panic)) -> Hook {
    Box::new(move |info| {
        record(panic_of(info));
        previous(info);
    })
}

/// A panic for the report: logged, its log lines in the file, then its message and backtrace to
/// the monitor and a dump of every thread, this one asking. Once per run.
fn report_panic(p: Panic) {
    tracing::error!("panic: {} at {} ({})", p.message, p.location, p.thread);
    mcl_crash::logs::flush(LOG_FOR_A_REPORT);
    if let Some(r) = REPORTER.get()
        && !PANICKED.swap(true, Ordering::AcqRel)
    {
        r.panic(&p);
        crate::win32::dump_now();
    }
}

/// The window thread starts a timed stretch (`part`).
fn stretch_begin(part: u8) {
    PART.store(part, Ordering::Relaxed);
    STRETCH.store(now_ms() + 1, Ordering::Release);
}

/// The stretch ended: no freeze (or no more of one); a slow one is logged.
fn stretch_end() {
    let start = STRETCH.swap(0, Ordering::AcqRel);
    let took = now_ms().saturating_sub(start.saturating_sub(1));
    if start != 0 && took >= SLOW.as_millis() as u64 {
        tracing::info!("a slow frame: {} took {took} ms", part_label());
    }
    if FROZEN.swap(false, Ordering::AcqRel) {
        tracing::warn!("the window answers again");
        if let Some(r) = REPORTER.get() {
            r.recovered();
        }
    }
}

/// What the window thread's stretch is, for the log and the report.
fn part_label() -> &'static str {
    if PART.load(Ordering::Relaxed) == LOGIC {
        "the frame's logic (commands from other launches, the theme)"
    } else {
        "drawing the window"
    }
}

/// The frame's logic begins (top of `Shell::logic`).
pub fn logic_begin() {
    stretch_begin(LOGIC);
}

/// The frame's logic is done.
pub fn logic_end() {
    stretch_end();
}

/// The window starts drawing a frame (top of `Shell::ui`).
pub fn frame_begin() {
    stretch_begin(DRAWING);
}

/// The window finished drawing a frame.
pub fn frame_end() {
    stretch_end();
}

/// The watchdog's reading of the window thread, tick by tick (ms since [`EPOCH`]).
#[derive(Debug)]
struct Watch {
    /// The last tick.
    last: u64,
    /// The stretch already reported (its start, as [`STRETCH`] holds it), never twice.
    reported: u64,
    /// The stretch being timed and where its time counts from (its start, or a wake in it).
    from: Option<(u64, u64)>,
}

impl Watch {
    fn new(now: u64) -> Watch {
        Watch {
            last: now,
            reported: 0,
            from: None,
        }
    }

    /// A tick at `now`, the window thread's stretch being `stretch` (0: none runs). Some(seconds)
    /// when that stretch has run [`FREEZE_AFTER`] or more: a freeze, reported once.
    fn tick(&mut self, now: u64, stretch: u64) -> Option<u64> {
        let late = now.saturating_sub(self.last);
        self.last = now;
        let slept = late >= (TICK + SLEPT).as_millis() as u64;
        if stretch == 0 || stretch == self.reported {
            return None;
        }
        let from = match self.from {
            _ if slept => now,
            Some((s, from)) if s == stretch => from,
            _ => stretch - 1,
        };
        self.from = Some((stretch, from));
        let ran = now.saturating_sub(from);
        if ran < FREEZE_AFTER.as_millis() as u64 {
            return None;
        }
        self.reported = stretch;
        Some(ran / 1000)
    }
}

/// The freeze watchdog, on a thread of its own: every [`TICK`] it reads the window thread's
/// stretch; one running past [`FREEZE_AFTER`] is logged, told to the monitor with how much the
/// window thread ran meanwhile (a loop runs, a deadlock waits), and dumped while still stuck.
fn watchdog() {
    let ui = UI_THREAD.get().copied().unwrap_or(0);
    let cpu = || (ui != 0).then(|| crate::win32::thread_cpu_ms(ui)).flatten();
    let mut watch = Watch::new(now_ms());
    // The stretch this thread first saw, when, and the window thread's processor time then.
    let mut seen: Option<(u64, u64, Option<u64>)> = None;
    loop {
        std::thread::sleep(TICK);
        let now = now_ms();
        let stretch = STRETCH.load(Ordering::Acquire);
        if stretch != 0 && seen.is_none_or(|(s, _, _)| s != stretch) {
            seen = Some((stretch, now, cpu()));
        }
        let Some(seconds) = watch.tick(now, stretch) else {
            continue;
        };
        let busy = seen
            .filter(|(s, _, _)| *s == stretch)
            .and_then(|(_, at, before)| {
                Some(Busy {
                    wall_ms: now.saturating_sub(at),
                    cpu_ms: cpu()?.saturating_sub(before?),
                    faults: None,
                })
            });
        let step = part_label();
        tracing::error!("the window stopped responding ({seconds} s into {step})");
        if let Some(b) = busy {
            tracing::warn!("the window thread ran {} of {} ms meanwhile", b.cpu_ms, b.wall_ms);
        }
        mcl_crash::logs::flush(LOG_FOR_A_REPORT);
        FROZEN.store(true, Ordering::Release);
        if let Some(r) = REPORTER.get() {
            r.freeze(&Freeze {
                ui_thread: ui,
                main: true,
                seconds,
                busy,
                step: step.to_owned(),
            });
            crate::win32::dump_now();
        }
    }
}

/// What Mister Cleaner has open, for the report (sent when it changes): the section by its id,
/// the windows by theirs, the display's scale. Never what a page shows.
pub fn state(section: &str, report_open: bool, scale: f32) {
    let Some(r) = REPORTER.get() else {
        return;
    };
    let mut windows = vec!["main".to_owned()];
    if report_open {
        windows.push("crash-report".to_owned());
    }
    r.state(&AppState {
        section: section.to_owned(),
        task: String::new(),
        found: 0,
        windows,
        scale,
    });
}

/// Mister Cleaner is closing normally: the monitor leaves without a report.
pub fn clean_exit() {
    if let Some(r) = REPORTER.get() {
        tracing::info!("closing: the crash monitor leaves");
        r.clean();
    }
}

/// Windows is ending the session (`true`) or called it off (`false`), from the main window's
/// procedure (win32.rs): the app may be ended without its clean mark, which is no crash.
fn ending(ending: bool) {
    if let Some(r) = REPORTER.get() {
        if ending {
            tracing::info!("Windows is ending the session");
        } else {
            tracing::info!("the session goes on");
        }
        r.ending(ending);
    }
}

/// The crash tests: `MCL_CRASH_TEST=<what>` in debug and `dev` builds, so the reports can be
/// checked from start to end without anyone clicking. Release builds never read it.
pub const TEST_VAR: &str = "MCL_CRASH_TEST";

/// What a crash test does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    /// An access violation on the window thread (`crash`).
    Crash,
    /// A panic on the window thread (`panic`).
    Panic,
    /// The window thread waits on itself for ever (`freeze`): a deadlock.
    Freeze,
    /// The window thread runs for 12 s, then answers again (`spin`).
    Spin,
    /// The report window, shown at once from a made-up report (`report`): nothing crashes.
    Report,
}

impl Test {
    pub fn parse(s: &str) -> Option<Test> {
        Some(match s.trim() {
            "crash" => Test::Crash,
            "panic" => Test::Panic,
            "freeze" => Test::Freeze,
            "spin" => Test::Spin,
            "report" => Test::Report,
            _ => return None,
        })
    }
}

/// The crash test this run was asked for, if any (debug and `dev` builds only).
pub fn test() -> Option<Test> {
    static TEST: OnceLock<Option<Test>> = OnceLock::new();
    *TEST.get_or_init(|| {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return None;
        }
        std::env::var(TEST_VAR).ok().and_then(|v| Test::parse(&v))
    })
}

/// A crash test waits this long after the start, so the window is up and drawn.
const TEST_AFTER: u64 = 3_000;
/// A crash test whose monitor hasn't connected by now is skipped: it would end in Windows' own
/// error handling, with no report.
const TEST_GIVE_UP: u64 = 30_000;
static TEST_DONE: AtomicBool = AtomicBool::new(false);

/// The crash test, once its time came (each frame's logic): the monitor connected and
/// [`TEST_AFTER`] past the start. Until then the window asks for frames to come back.
pub fn test_tick(ctx: &egui::Context) {
    let Some(t) = test().filter(|t| *t != Test::Report) else {
        return;
    };
    if TEST_DONE.load(Ordering::Acquire) {
        return;
    }
    let connected = REPORTER.get().is_some_and(|r| r.connected());
    let since = now_ms();
    if !connected || since < TEST_AFTER {
        if since >= TEST_GIVE_UP {
            TEST_DONE.store(true, Ordering::Release);
            tracing::warn!("crash test {t:?} skipped: the crash monitor never connected");
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        return;
    }
    TEST_DONE.store(true, Ordering::Release);
    tracing::warn!("crash test: {t:?}, on purpose");
    mcl_crash::logs::flush(LOG_FOR_A_REPORT);
    match t {
        Test::Crash => crate::win32::crash_now(),
        Test::Panic => panic!("crash test: a panic on purpose"),
        Test::Freeze => test_freeze(),
        Test::Spin => test_spin(Duration::from_secs(12)),
        Test::Report => {}
    }
}

/// The window thread waits on itself: a lock taken twice.
#[inline(never)]
fn test_freeze() {
    let lock = std::sync::Mutex::new(());
    let _held = lock.lock();
    let _never = lock.lock();
}

/// The window thread runs for `long` without a break, as an endless loop would.
#[inline(never)]
fn test_spin(long: Duration) {
    let until = Instant::now() + long;
    let mut n = 0u64;
    while Instant::now() < until {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

/// The monitor's process (`--crash-monitor --data <dir> --parent <pid>`, started by [`start`]):
/// no window, no console. It logs to `<data>\logs\monitor.log`, waits beside the app, writes the
/// dump and the report when it crashes, panics or freezes (and the report of an exit nothing
/// caught), and leaves once the app is gone. The next start offers the report (crashui.rs).
pub fn monitor_main(args: &[String]) -> std::process::ExitCode {
    let Some(m) = mcl_crash::MonitorArgs::parse(args) else {
        return std::process::ExitCode::from(MONITOR_BAD_ARGS);
    };
    mcl_crash::logs::init(&m.data, mcl_crash::logs::MONITOR);
    tracing::info!(
        "crash monitor (process {}) for {}",
        std::process::id(),
        m.parent
    );
    let symbols = symbol_stores(&m.data);
    let write = |dump: Option<&Path>, kind: Kind, notes: Notes| {
        let made = mcl_crash::report::make(dump, kind, notes, &m.data, &symbols);
        tracing::warn!("{} report: {}", kind.word(), made.path.display());
    };
    match mcl_crash::monitor::watch(&m) {
        mcl_crash::monitor::Outcome::Dump {
            dump,
            kind,
            notes,
            events,
        } => {
            write(dump.as_deref(), kind, *notes);
            follow(kind, std::iter::from_fn(|| events.recv().ok()), write);
        }
        mcl_crash::monitor::Outcome::Exited(made) => {
            tracing::warn!("exit report: {}", made.path.display());
        }
        mcl_crash::monitor::Outcome::Closed => tracing::info!("the app closed: nothing to report"),
        mcl_crash::monitor::Outcome::Failed(e) => tracing::warn!("crash monitor failed: {e}"),
    }
    mcl_crash::logs::flush(Duration::from_secs(2));
    std::process::ExitCode::SUCCESS
}

/// What `--crash-monitor` exits with when its arguments aren't a monitor's.
pub const MONITOR_BAD_ARGS: u8 = 2;

/// The release's symbols, when they were fetched into the data folder: reports name the stacks'
/// functions from them. (A build from source names them from its own debug info.)
fn symbol_stores(data: &Path) -> Vec<std::path::PathBuf> {
    let version = mcl_version::VERSION;
    if mcl_crash::symbols::have(data, version) {
        vec![mcl_crash::symbols::store(data, version)]
    } else {
        Vec::new()
    }
}

/// After the first dump (`first`, already reported), what else the app's end brings: another
/// dump is reported as well (a freeze the app lived through, then a crash); an end without the
/// clean mark after a freeze the window recovered from is an exit of its own. After a crash or a
/// panic the end is that crash's, and nothing more is written. It stops when the app is gone.
fn follow(
    first: Kind,
    events: impl Iterator<Item = mcl_crash::monitor::Event>,
    mut write: impl FnMut(Option<&Path>, Kind, Notes),
) {
    use mcl_crash::monitor::Event;
    let (mut last, mut recovered) = (first, false);
    for e in events {
        match e {
            Event::Dump { path, kind, notes } => {
                write(Some(&path), kind, notes);
                (last, recovered) = (kind, false);
            }
            Event::DumpFailed { kind, notes, error } => {
                tracing::error!("crash monitor: no dump ({error})");
                write(None, kind, notes);
                (last, recovered) = (kind, false);
            }
            Event::Recovered => {
                tracing::info!("the window answers again");
                recovered = true;
            }
            Event::Gone { clean, notes } => {
                let unexplained = !clean && !notes.ending && notes.session.is_some();
                if unexplained && last == Kind::Freeze && recovered {
                    write(None, Kind::Exit, notes);
                }
                return;
            }
            Event::ParentGone | Event::ServeFailed(_) => return,
        }
    }
}
