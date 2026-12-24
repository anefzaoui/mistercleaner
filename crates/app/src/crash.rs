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
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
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
/// What the monitor was told of this run, to tell it again when the language changes.
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// When the window thread's current stretch began (ms since [`EPOCH`], + 1); 0 between them.
static STRETCH: AtomicU64 = AtomicU64::new(0);
/// Which part of the frame the stretch is ([`LOGIC`] or [`DRAWING`]).
static PART: AtomicU8 = AtomicU8::new(DRAWING);
const LOGIC: u8 = 0;
const DRAWING: u8 = 1;
/// A freeze was reported and the window hasn't answered since.
static FROZEN: AtomicBool = AtomicBool::new(false);
/// A panic nothing catches was reported: one dump per run (a panic while the first unwinds adds
/// nothing). Caught panics never set it.
static PANICKED: AtomicBool = AtomicBool::new(false);
/// The window thread's id as Windows knows it.
static UI_THREAD: OnceLock<u32> = OnceLock::new();

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Start the monitor and catch crashes, panics and freezes. Called on the window thread, once
/// this process is the running copy and its log has started; `data` is the data folder, whose
/// `crashes` folder the monitor writes in. `dark`: the theme the window starts with, for the
/// report. The error is why crash reports are off for this run, for the person and the log.
pub fn start(data: &Path, dark: bool) -> Result<(), String> {
    let _ = EPOCH.set(Instant::now());
    let _ = UI_THREAD.set(crate::win32::thread_id());
    // A crash test opens no error box of Windows' own; the monitor inherits the mode.
    if test().is_some() {
        crate::win32::quiet_errors();
    }
    // The monitor's place, made now with the data folder's own rule (it only checks it).
    let crashes = mcl_crash::report::crashes_dir(data);
    if let Err(e) = mcl_ipc::private_dir(&crashes) {
        let why = format!("their folder can't be made ({e})");
        tracing::warn!("crash reports are off for this run: {why}");
        return Err(why);
    }
    let exe = match crate::win32::own::to_start() {
        Ok(exe) => exe,
        Err(why) => {
            tracing::warn!("crash reports are off for this run: {why}");
            return Err(why);
        }
    };
    // One whose pipes didn't open is given up at once, and has no monitor any more.
    let Some(reporter) = Reporter::start(&exe, data).filter(|r| r.monitor_pid().is_some()) else {
        return Err("the program that writes them didn't start (the log says why)".to_owned());
    };
    let told = session(Some(dark));
    reporter.session(&told);
    *SESSION.lock().unwrap_or_else(|e| e.into_inner()) = Some(told);
    if !crate::win32::attach_crash_handler(reporter.clone()) {
        tracing::warn!("crash reports: native crashes won't be caught");
    }
    let pid = reporter.monitor_pid().unwrap_or_default();
    let _ = REPORTER.set(reporter);
    std::panic::set_hook(hook(report_panic, log_caught));
    let watching = std::thread::Builder::new()
        .name("freeze watchdog".into())
        .spawn(watchdog);
    if let Err(e) = watching {
        tracing::warn!("crash reports: freezes won't be caught ({e})");
    }
    crate::win32::on_session_end(ending);
    tracing::info!("crash reports on: monitor {pid}");
    Ok(())
}

/// The window's language changed: a report from now on names the new one.
pub fn language_changed() {
    let mut told = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(session) = told.as_mut()
        && in_language(session, mcl_language::english_name())
        && let Some(reporter) = REPORTER.get()
    {
        reporter.session(session);
    }
}

/// Puts `language` in `session` and leaves the rest, its start time too. False when it is there.
fn in_language(session: &mut Session, language: &str) -> bool {
    let changed = session.language != language;
    session.language = language.to_owned();
    changed
}

/// The session's description for the report.
fn session(dark: Option<bool>) -> Session {
    let install = if mcl_ipc::is_portable() {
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
        // The window's; the report itself stays English.
        language: mcl_language::english_name().to_owned(),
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

/// The description of the app of process `pid`, by its monitor, for one that ended before it could
/// say it: the same program on the same system. Its start and its theme aren't known.
fn session_of(pid: u32) -> Session {
    Session {
        pid,
        started: 0,
        ..session(None)
    }
}

/// A panic hook, as `std::panic::set_hook` takes it.
type Hook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Sync + Send + 'static>;

/// A panic as the report has it: its message, where, and on which thread. No backtrace: naming
/// its functions loads the program's debug info through dbghelp (a debug build's is hundreds of
/// MB, and a cold read took most of a minute, the report waiting meanwhile), and dbghelp may
/// look for symbols on a server `_NT_SYMBOL_PATH` names. The dump has every thread's stack, and
/// the monitor names them from local files only.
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
        backtrace: String::new(),
    }
}

/// The panic hook: a panic Mister Cleaner catches itself (caught.rs), or tells the person about
/// (nowindow.rs: the graphics driver's, before the window is up), goes to `caught`, logged only; any other to `record` ([`report_panic`]: the monitor writes its dump). Then the panic
/// goes on: on the window thread it ends Mister Cleaner, on another it ends that thread. Rust's
/// own hook isn't called: it writes to a console Mister Cleaner doesn't have, and with
/// `RUST_BACKTRACE` set it would resolve a backtrace (see [`panic_of`]). While the hook runs on
/// the window thread, the freeze watchdog doesn't count that time.
fn hook(record: fn(Panic), caught: fn(Panic)) -> Hook {
    Box::new(move |info| {
        let _paused = HookRuns::enter();
        let p = panic_of(info);
        if crate::caught::catching() || crate::nowindow::says(&p.message) {
            caught(p);
        } else {
            record(p);
        }
    })
}

/// The panic hook runs on the window thread meanwhile (a count: a panic inside the hook nests).
static IN_HOOK: AtomicU32 = AtomicU32::new(0);

/// Marks the hook's run on the window thread, until dropped.
struct HookRuns(bool);

impl HookRuns {
    fn enter() -> HookRuns {
        let ui = UI_THREAD
            .get()
            .is_some_and(|t| *t == crate::win32::thread_id());
        if ui {
            IN_HOOK.fetch_add(1, Ordering::AcqRel);
        }
        HookRuns(ui)
    }
}

impl Drop for HookRuns {
    fn drop(&mut self) {
        if self.0 {
            IN_HOOK.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// A panic Mister Cleaner caught (a background task's, which the window shows as failed): logged,
/// no report and no dump; a later panic nothing catches is still reported.
fn log_caught(p: Panic) {
    tracing::error!(
        "a panic, caught: {} at {} ({})",
        p.message,
        p.location,
        p.thread
    );
}

/// A panic of the crash monitor's own: into its log, on the disk before the process can end. Its
/// standard error is the null device, so nothing else would say why it went.
fn log_monitor_panic(p: Panic) {
    tracing::error!(
        "the crash monitor panicked: {} at {} ({})",
        p.message,
        p.location,
        p.thread
    );
    mcl_crash::logs::flush(LOG_FOR_A_REPORT);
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
    /// when that stretch has run [`FREEZE_AFTER`] or more: a freeze, reported once. `paused`:
    /// the panic hook runs on the window thread; the stretch's time counts from after it.
    fn tick(&mut self, now: u64, stretch: u64, paused: bool) -> Option<u64> {
        let late = now.saturating_sub(self.last);
        self.last = now;
        let slept = late >= (TICK + SLEPT).as_millis() as u64;
        if stretch == 0 || stretch == self.reported {
            return None;
        }
        let from = match self.from {
            _ if slept || paused => now,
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
        let paused = IN_HOOK.load(Ordering::Acquire) > 0;
        let Some(seconds) = watch.tick(now, stretch, paused) else {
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
            tracing::warn!(
                "the window thread ran {} of {} ms meanwhile",
                b.cpu_ms,
                b.wall_ms
            );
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

/// Windows is ending the session or called it off, from the main window's procedure (win32.rs): the
/// app may be ended without its clean mark, which is no crash.
fn ending(said: crate::win32::SessionEnd) {
    let ending = said != crate::win32::SessionEnd::CalledOff;
    if let Some(r) = REPORTER.get() {
        if ending {
            // Twice: when Windows asks, and when it does.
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
    /// `spin`, then a crash a few seconds after the window answered again (`spin-crash`): a
    /// second problem in the same run, a second report.
    SpinThenCrash,
    /// The report window, shown at once from a made-up report (`report`): nothing crashes.
    Report,
    /// The same as a copy started as administrator shows it (`report-admin`).
    ReportAdmin,
    /// The crash monitor itself panics as it starts (`monitor-panic`): its log says why.
    MonitorPanic,
}

impl Test {
    pub fn parse(s: &str) -> Option<Test> {
        Some(match s.trim() {
            "crash" => Test::Crash,
            "panic" => Test::Panic,
            "freeze" => Test::Freeze,
            "spin" => Test::Spin,
            "spin-crash" => Test::SpinThenCrash,
            "report" => Test::Report,
            "report-admin" => Test::ReportAdmin,
            "monitor-panic" => Test::MonitorPanic,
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
/// `spin-crash`: when its crash comes (ms since the start; 0: not yet set).
static CRASH_AT: AtomicU64 = AtomicU64::new(0);
/// How long after the spin `spin-crash` crashes.
const CRASH_AFTER_SPIN: u64 = 4_000;

/// The crash test, once its time came (each frame's logic): the monitor connected and
/// [`TEST_AFTER`] past the start. Until then the window asks for frames to come back.
pub fn test_tick(ctx: &egui::Context) {
    let own = |t: &Test| !matches!(t, Test::Report | Test::ReportAdmin | Test::MonitorPanic);
    let Some(t) = test().filter(own) else {
        return;
    };
    if TEST_DONE.load(Ordering::Acquire) {
        let at = CRASH_AT.load(Ordering::Acquire);
        if at != 0 {
            if now_ms() >= at {
                tracing::warn!("crash test: the crash after the spin, on purpose");
                mcl_crash::logs::flush(LOG_FOR_A_REPORT);
                crate::win32::crash_now();
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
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
        Test::SpinThenCrash => {
            test_spin(Duration::from_secs(12));
            CRASH_AT.store(now_ms() + CRASH_AFTER_SPIN, Ordering::Release);
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        Test::Report | Test::ReportAdmin | Test::MonitorPanic => {}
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
    // Its folders follow the data folder's rule, as in the app.
    crate::startup::harden();
    mcl_crash::logs::init_monitor(&m.data);
    tracing::info!(
        "crash monitor (process {}) for {}",
        std::process::id(),
        m.parent
    );
    std::panic::set_hook(hook(log_monitor_panic, log_caught));
    if test() == Some(Test::MonitorPanic) {
        panic!("crash test: the monitor panics on purpose");
    }
    let symbols = symbol_stores(&m.data);
    let write = |dump: Option<&Path>, kind: Kind, notes: Notes| {
        let made = mcl_crash::report::make(dump, kind, notes, &m.data, &symbols);
        tracing::warn!("{} report: {}", kind.word(), made.path.display());
    };
    let about = || session_of(m.parent);
    match mcl_crash::monitor::watch(&m, crate::win32::hold_app, crate::win32::DUMP_FILE, about) {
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
/// functions from them. (A build from source names them from its own debug info, its .pdb, only
/// when built with the `native-symbols` feature; without either, reports give modules and offsets.)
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
            // Only a connection before the app's: the one that asked for the dump has spoken.
            Event::Unheard => {}
            Event::ParentGone => {
                tracing::info!("the app's process is gone");
                return;
            }
            Event::ServeFailed(e) => {
                tracing::error!("crash monitor: serving the app ended: {e}");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREEZE: u64 = FREEZE_AFTER.as_millis() as u64;
    const STEP: u64 = TICK.as_millis() as u64;

    /// A language picked while the app runs is told once, and nothing else of the run changes.
    #[test]
    fn a_new_language_changes_only_the_language() {
        let start = session(Some(true));
        let mut told = start.clone();
        assert!(in_language(&mut told, "French"));
        assert_eq!(told.language, "French");
        assert!(!in_language(&mut told, "French"));
        assert!(in_language(&mut told, &start.language));
        assert_eq!(told, start);
    }

    /// The monitor's own description of the app has the versions a report needs, and leaves out
    /// what only the app knows.
    #[test]
    fn the_monitor_describes_an_app_that_never_did() {
        let said = session_of(7);
        assert_eq!(said.version, mcl_version::Version::current().display());
        assert_eq!(said.os_version, crate::win32::windows_version());
        assert!(!said.os_version.is_empty());
        assert_eq!((said.pid, said.started, said.dark), (7, 0, None));
    }

    /// The watchdog's ticks over `ms`, the window thread in `stretch` all along; the first tick
    /// that saw a freeze, and its seconds.
    fn run(w: &mut Watch, from: u64, ms: u64, stretch: u64) -> Option<(u64, u64)> {
        let mut now = from;
        while now < from + ms {
            now += STEP;
            if let Some(s) = w.tick(now, stretch, false) {
                return Some((now, s));
            }
        }
        None
    }

    /// A stretch that runs past the limit is a freeze, seen within a tick of it, and reported
    /// once however long it lasts; frames that end in time never are.
    #[test]
    fn the_watchdog_sees_a_stalled_frame_once() {
        let mut w = Watch::new(0);
        // A frame began at 1000 ms (stored + 1) and never ends.
        let (at, secs) = run(&mut w, 1000, 20_000, 1001).expect("a freeze");
        assert!((1000 + FREEZE..=1000 + FREEZE + STEP).contains(&at), "{at}");
        assert_eq!(secs, FREEZE / 1000);
        assert_eq!(run(&mut w, at, 30_000, 1001), None, "reported twice");
        // Short frames, one after the other, and the waits between them (0).
        let mut w = Watch::new(0);
        let mut now = 0;
        for frame in 0..100u64 {
            now += STEP;
            assert_eq!(w.tick(now, now - 200 + 1, false), None, "frame {frame}");
            now += STEP;
            assert_eq!(w.tick(now, 0, false), None);
        }
    }

    /// A tick that came very late is the computer waking: the stretch's time counts from the
    /// wake, so a frame open as it went to sleep isn't a freeze unless it stays stuck after.
    #[test]
    fn a_sleep_in_a_frame_is_no_freeze() {
        let mut w = Watch::new(0);
        assert_eq!(w.tick(STEP, 1, false), None);
        // An hour asleep in the middle of the frame.
        let woke = STEP + 3_600_000;
        assert_eq!(
            w.tick(woke, 1, false),
            None,
            "the sleep was taken for a freeze"
        );
        // Still stuck well after the wake: that one is a freeze, counted from the wake.
        let (at, secs) = run(&mut w, woke, 20_000, 1).expect("a freeze after the wake");
        assert!(at >= woke + FREEZE, "{at}");
        assert_eq!(secs, FREEZE / 1000);
    }

    /// The panic hook's time on the window thread isn't a freeze: however long it took (a log
    /// to flush, a dump to wait for), the stretch counts from after it.
    #[test]
    fn the_panic_hooks_time_is_no_freeze() {
        let mut w = Watch::new(0);
        let mut now = 0;
        while now < 3 * FREEZE {
            now += STEP;
            assert_eq!(w.tick(now, 1, true), None, "a freeze while the hook ran");
        }
        let hook_ended = now;
        let (at, _) = run(&mut w, now, 20_000, 1).expect("a freeze after the hook");
        assert!(at >= hook_ended + FREEZE, "{at}");
    }

    /// The hook records a panic nothing catches (its message, place and thread, no backtrace)
    /// and the panic goes on; one caught by caught.rs is only logged.
    #[test]
    fn the_panic_hook_records_the_panic() {
        static SEEN: std::sync::Mutex<Vec<Panic>> = std::sync::Mutex::new(Vec::new());
        static CAUGHT: std::sync::Mutex<Vec<Panic>> = std::sync::Mutex::new(Vec::new());
        // Only this test's panics: other tests may panic meanwhile.
        fn record(p: Panic) {
            if p.message.contains("hook test 7d1f") {
                SEEN.lock().unwrap().push(p);
            }
        }
        fn caught(p: Panic) {
            if p.message.contains("hook test 7d1f") {
                CAUGHT.lock().unwrap().push(p);
            }
        }
        std::panic::set_hook(hook(record, caught));
        let ended = std::thread::Builder::new()
            .name("hook-test".into())
            .spawn(|| panic!("hook test 7d1f: on purpose"))
            .unwrap()
            .join();
        let answered = std::thread::Builder::new()
            .name("hook-test-caught".into())
            .spawn(|| crate::caught::catch(|| panic!("hook test 7d1f: caught")).is_err())
            .unwrap()
            .join();
        let _ = std::panic::take_hook();
        assert!(ended.is_err(), "the panic didn't go on");
        assert_eq!(answered.ok(), Some(true), "the caught panic wasn't caught");
        let seen = SEEN.lock().unwrap();
        assert_eq!(seen.len(), 1, "{seen:?}");
        assert_eq!(seen[0].message, "hook test 7d1f: on purpose");
        assert_eq!(seen[0].thread, "hook-test");
        assert!(
            seen[0].location.contains("crash.rs"),
            "{}",
            seen[0].location
        );
        assert!(seen[0].backtrace.is_empty(), "a backtrace was resolved");
        let caught = CAUGHT.lock().unwrap();
        assert_eq!(caught.len(), 1, "{caught:?}");
        assert_eq!(caught[0].thread, "hook-test-caught");
    }

    #[test]
    fn crash_tests_are_named() {
        assert_eq!(Test::parse("crash"), Some(Test::Crash));
        assert_eq!(Test::parse(" panic "), Some(Test::Panic));
        assert_eq!(Test::parse("freeze"), Some(Test::Freeze));
        assert_eq!(Test::parse("spin"), Some(Test::Spin));
        assert_eq!(Test::parse("spin-crash"), Some(Test::SpinThenCrash));
        assert_eq!(Test::parse("report"), Some(Test::Report));
        assert_eq!(Test::parse("report-admin"), Some(Test::ReportAdmin));
        assert_eq!(Test::parse("monitor-panic"), Some(Test::MonitorPanic));
        assert_eq!(Test::parse("1"), None);
        assert_eq!(Test::parse(""), None);
    }

    /// The monitor is started with the arguments its role reads: the command line
    /// `Reporter::start` gives it is the monitor's role in lib.rs, for this data folder and this
    /// process; anything else isn't started as a monitor.
    #[test]
    fn the_monitor_is_started_with_its_arguments() {
        let data = r"E:\data\MisterCleaner";
        let pid = std::process::id().to_string();
        // As mcl-crash's Reporter::start writes it.
        let args: Vec<String> = [
            r"C:\Program Files\Mister Cleaner\mistercleaner.exe",
            mcl_crash::MONITOR_ARG,
            "--data",
            data,
            "--parent",
            &pid,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(crate::CRASH_MONITOR, mcl_crash::MONITOR_ARG);
        assert_eq!(
            mcl_crash::MonitorArgs::parse(&args),
            Some(mcl_crash::MonitorArgs {
                data: data.into(),
                parent: std::process::id(),
            })
        );
        let bad: Vec<String> = ["x", mcl_crash::MONITOR_ARG, "--data", data]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            monitor_main(&bad),
            std::process::ExitCode::from(MONITOR_BAD_ARGS)
        );
    }

    /// The app the monitor dumps in these tests: the test program itself, started on
    /// [`idle_child`], with no window and no console (a dump of the tests' own process stops
    /// every other thread while it is written, and one that held the heap's lock deadlocks the
    /// run). Ended when dropped. Its output stays open, so that the child can still write it.
    struct Idle {
        child: std::process::Child,
        _out: Option<std::io::BufReader<std::process::ChildStdout>>,
    }

    impl Idle {
        fn start() -> Idle {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crash::tests::idle_child", "--ignored", "-q"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .expect("the idle child");
            let out = std::io::BufReader::new(child.stdout.take().expect("piped"));
            // Held from here on, so that a panic below ends the child too.
            let mut idle = Idle { child, _out: None };
            // Not dumped before it says it runs: a process Windows is still starting loads its
            // DLLs, and a dump fails when a DLL is loaded or unloaded while it is written
            // (ERROR_BAD_LENGTH, "the command length is incorrect": #100).
            idle._out = Some(until_ready(out, Duration::from_secs(60)).expect("the idle child"));
            idle
        }
    }

    /// Reads `out` up to [`IDLE_READY`]'s line and hands it back, or says why it can't: a child
    /// that hangs before it says so fails its test after `limit`, not the whole run at its end.
    fn until_ready<R: std::io::BufRead + Send + 'static>(
        mut out: R,
        limit: Duration,
    ) -> Result<R, String> {
        let read = move || {
            let mut line = String::new();
            while line.trim_end() != IDLE_READY {
                line.clear();
                match out.read_line(&mut line) {
                    Ok(0) => return Err("ended before it said it runs".to_string()),
                    Ok(_) => {}
                    Err(e) => return Err(format!("its output can't be read: {e}")),
                }
            }
            Ok(out)
        };
        let (told, ready) = std::sync::mpsc::channel();
        std::thread::spawn(move || told.send(read()));
        ready
            .recv_timeout(limit)
            .unwrap_or_else(|_| Err(format!("didn't say it runs within {limit:?}")))
    }

    #[test]
    fn a_child_that_never_says_it_runs_is_not_waited_for() {
        let limit = Duration::from_millis(50);
        // Its output open and silent, as a hung child's.
        let (silent, _held) = std::io::pipe().unwrap();
        let hung = until_ready(std::io::BufReader::new(silent), limit);
        assert!(hung.unwrap_err().contains("within 50ms"));
        let ended = until_ready(&b"running 1 test\n"[..], Duration::from_secs(60));
        assert!(ended.unwrap_err().contains("ended before"));
        let text = format!("running 1 test\n{IDLE_READY}\nrest").leak();
        let rest = until_ready(text.as_bytes(), Duration::from_secs(60));
        assert_eq!(rest.unwrap(), b"rest");
    }

    impl Drop for Idle {
        fn drop(&mut self) {
            drop(self.child.stdin.take());
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// What [`idle_child`] writes once it runs.
    const IDLE_READY: &str = "idle child runs";

    /// [`Idle`]'s side: say it runs, then wait until its standard input closes, a minute at most.
    #[test]
    #[ignore = "the dump tests start it as a process of their own"]
    fn idle_child() {
        // Straight to the output: the test harness keeps what `println!` writes.
        let mut out = std::io::stdout();
        let _ = std::io::Write::write_all(&mut out, format!("{IDLE_READY}\n").as_bytes());
        let _ = std::io::Write::flush(&mut out);
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            let mut input = std::io::stdin();
            while matches!(std::io::Read::read(&mut input, &mut buf), Ok(n) if n > 0) {}
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(Duration::from_secs(60));
    }

    /// A dump of the app `pid`, as the app asks for one.
    fn dump(app: &mcl_crash::loopback::Client, pid: u32) {
        app.request_dump(&mcl_crash::crash_handler::CrashContext {
            exception_pointers: std::ptr::null(),
            process_id: pid,
            thread_id: 0,
            exception_code: 0,
        })
        .unwrap();
    }

    /// The real monitor (mcl-crash's server, on 127.0.0.1) serving an app (a child process,
    /// [`Idle`], dumped; this test speaks for it): `app` says a session and a freeze, has its
    /// dump taken, then does the rest with the app's process id. The first dump's kind, and what
    /// [`follow`] writes after it from the events that really came.
    fn after_a_freeze(app: impl FnOnce(&mcl_crash::loopback::Client, u32)) -> (Kind, Vec<Kind>) {
        use mcl_crash::loopback;
        use mcl_crash::monitor::Event;
        use mcl_crash::protocol::kind;
        let dir = tempfile::tempdir().unwrap();
        let child = Idle::start();
        let pid = child.child.id();
        let key = loopback::new_key().unwrap();
        let (events, heard) = std::sync::mpsc::channel();
        let (told, port) = std::sync::mpsc::channel();
        let data = dir.path().to_path_buf();
        let held = std::os::windows::io::AsHandle::as_handle(&child.child)
            .try_clone_to_owned()
            .ok();
        let served = std::thread::spawn(move || {
            mcl_crash::monitor::serve(
                key,
                &data,
                pid,
                held,
                crate::win32::DUMP_FILE,
                events,
                move |p| told.send(p).map_err(std::io::Error::other),
            )
        });
        let port = port.recv_timeout(Duration::from_secs(30)).unwrap();
        let client = loopback::Client::connect(port, &key).unwrap();
        let session = serde_json::to_vec(&Session::default()).unwrap();
        client.send_message(kind::SESSION, session).unwrap();
        client
            .send_message(kind::FREEZE, br#"{"ui_thread":7,"seconds":8}"#)
            .unwrap();
        client.ping().unwrap();
        dump(&client, pid);
        app(&client, pid);
        drop(client);
        let next = || heard.recv_timeout(Duration::from_secs(30)).ok();
        let first = match next() {
            Some(Event::Dump { kind, .. }) => kind,
            other => panic!("not a dump first: {other:?}"),
        };
        let mut written = Vec::new();
        follow(first, std::iter::from_fn(next), |_, k, _| written.push(k));
        served.join().unwrap().unwrap();
        (first, written)
    }

    /// What the monitor writes after a freeze's dump, from what the real monitor sends: a later
    /// crash is a report of its own; leaving without the clean mark after the window recovered
    /// is an exit; a clean close, or the session's end, is nothing; and the freeze's own end
    /// (the app ended while still stuck) adds nothing to the freeze's report.
    #[test]
    fn the_monitor_reports_what_follows_a_freeze() {
        use mcl_crash::protocol::kind;
        let recovered = |app: &mcl_crash::loopback::Client, _: u32| {
            app.send_message(kind::RECOVERED, b"null").unwrap();
            app.ping().unwrap();
        };
        assert_eq!(
            after_a_freeze(|app, pid| {
                recovered(app, pid);
                dump(app, pid);
            }),
            (Kind::Freeze, vec![Kind::Crash])
        );
        assert_eq!(after_a_freeze(recovered), (Kind::Freeze, vec![Kind::Exit]));
        assert_eq!(
            after_a_freeze(|app, pid| {
                recovered(app, pid);
                app.send_message(kind::CLEAN, b"null").unwrap();
            }),
            (Kind::Freeze, vec![])
        );
        assert_eq!(
            after_a_freeze(|app, pid| {
                recovered(app, pid);
                app.send_message(kind::ENDING, b"true").unwrap();
            }),
            (Kind::Freeze, vec![])
        );
        assert_eq!(after_a_freeze(|_, _| {}), (Kind::Freeze, vec![]));
    }
}
