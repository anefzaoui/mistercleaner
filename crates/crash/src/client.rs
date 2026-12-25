//! The app's side: start the monitor, connect to it, tell it what it needs to know, ask it for
//! dumps. (Catching native crashes is the app's Windows layer, win32.rs: it hands
//! [`Reporter::dump`] to crash-handler.) Adapted from Mister Download Manager's
//! `crates/crash/src/client.rs`.
//!
//! The app makes the key the two prove themselves with and hands it over the monitor's standard
//! input; the monitor says its port over its standard output. Both pipes are the app's own, so
//! nothing another program put in place (a file, a socket) is ever taken for the monitor
//! (`loopback`).

use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::loopback::{self, Key};
use crate::protocol::{AppState, Freeze, Panic, Session, kind, pipe};

/// How long the window thread tries the connection itself. The first moments are the riskiest
/// stretch (the renderer starting, a graphics driver loading): a crash there is reported when
/// the monitor answers promptly, as it usually does. Past this the waiting goes to a thread of
/// its own, and the window goes on ([`CONNECT_FOR`] keeps the try going beside it).
const FIRST_TRY: Duration = Duration::from_millis(500);
/// How long the connection is tried in all. The window never waits past [`FIRST_TRY`], so a
/// slow monitor (a cold disk at log-on) is given a minute; past it Mister Cleaner runs on without
/// crash reports, as when the monitor couldn't start at all.
const CONNECT_FOR: Duration = Duration::from_secs(60);
/// Between two tries to connect, doubling up to [`RETRY_MAX`].
const RETRY: Duration = Duration::from_millis(25);
const RETRY_MAX: Duration = Duration::from_millis(1000);
/// The most of the log's last lines sent with a panic or a freeze, about the size of a panic's
/// backtrace (one message to the monitor).
const LOG_BYTES: usize = 24 * 1024;
/// The same refusal this many times in a row (about twenty seconds with the back-off) is the
/// system's answer about this connection, not a slow monitor: the try is given up instead of ending
/// the same way a minute later.
const SAME_REFUSALS: u32 = 20;

/// The app's connection to its monitor. Keep it for the whole session: it holds the app's end of
/// the monitor's standard input, whose closing tells the monitor the app is gone
/// ([`crate::monitor::watch`]).
pub struct Reporter {
    /// The connection, published once it is made. Read without a lock, so a crash handler can
    /// ask for its dump while any other thread holds any other lock.
    client: OnceLock<loopback::Client>,
    /// The key the monitor and the app prove themselves with: the app's, handed to the monitor
    /// over its standard input.
    key: Key,
    /// The monitor's port, once it has said it over its standard output.
    port: Arc<OnceLock<u16>>,
    monitor: Mutex<Option<Child>>,
    /// What was sent before the connection, and whether the app has quit normally. This lock
    /// keeps the order of what reaches the monitor: the connection's first sends go out under
    /// it, before the client is published, and `session` and `state` store and send under it.
    kept: Mutex<Kept>,
    /// Crash reports are off for this session (the monitor could never be reached): nothing
    /// more is tried.
    off: AtomicBool,
}

/// What was sent before the connection (sent again when it is made), and whether the app quit
/// normally.
#[derive(Default)]
struct Kept {
    session: Option<Session>,
    state: Option<AppState>,
    clean: bool,
    /// Windows is ending the session: it may end the monitor before the app.
    ending: bool,
}

/// How the tries to connect have gone so far, carried from the window thread's first try to
/// the connector thread's.
struct Tries {
    started: Instant,
    /// The wait before the next try, doubling up to [`RETRY_MAX`].
    wait: Duration,
    last_refusal: Option<std::io::ErrorKind>,
    same_refusals: u32,
    /// The last try's error, for the log when the time is up.
    error: String,
}

impl Tries {
    fn new() -> Tries {
        Tries {
            started: Instant::now(),
            wait: RETRY,
            last_refusal: None,
            same_refusals: 0,
            error: String::new(),
        }
    }
}

impl Reporter {
    /// Start `exe --crash-monitor --data <dir> --parent <pid>` and connect to it: the window
    /// thread tries for a moment, then a thread of its own takes the try over. None when it
    /// can't start: Mister Cleaner runs on without crash reports.
    ///
    /// The monitor's standard input is a pipe whose other end only this process holds (kept in
    /// the reporter): the key goes over it first, and after it only that Windows is ending the
    /// session ([`Self::ending`]); Windows closes it when this process ends, however it ends, which is
    /// how the monitor sees it gone. Its standard output
    /// is the other way: the monitor's port.
    pub fn start(exe: &Path, data: &Path) -> Option<Arc<Reporter>> {
        let key = match loopback::new_key() {
            Ok(k) => k,
            Err(e) => {
                tracing::warn!("crash monitor not started: {e}");
                return None;
            }
        };
        let mut cmd = Command::new(exe);
        cmd.arg(crate::MONITOR_ARG)
            .arg("--data")
            .arg(data)
            .arg("--parent")
            .arg(std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Never this process's own: it may be no open handle (a windowed program started from
            // a command prompt on Windows 7), and Windows then refuses to start the monitor.
            .stderr(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("crash monitor didn't start: {e}");
                return None;
            }
        };
        let handed = child
            .stdin
            .as_mut()
            .map(|pipe| pipe.write_all(loopback::key_line(&key).as_bytes()));
        let out = child.stdout.take();
        let reporter = Arc::new(Reporter {
            client: OnceLock::new(),
            key,
            port: Arc::new(OnceLock::new()),
            monitor: Mutex::new(Some(child)),
            kept: Mutex::new(Kept::default()),
            off: AtomicBool::new(false),
        });
        match (handed, out) {
            (Some(Ok(())), Some(out)) => Self::listen_for_port(&reporter, out),
            _ => {
                reporter.give_up("the monitor's pipes didn't open");
                return Some(reporter);
            }
        }
        Self::connect(&reporter);
        Some(reporter)
    }

    /// Read the monitor's port from its standard output, on a thread of its own: the monitor
    /// says it once it listens. A monitor that ends first closes it, and the connector sees it
    /// gone. Nothing more is said over it: its end, later, is the monitor's
    /// ([`Self::monitor_ended`]).
    fn listen_for_port(reporter: &Arc<Self>, mut out: impl std::io::Read + Send + 'static) {
        let port = Arc::clone(&reporter.port);
        // Not kept alive by this thread: its end is what tells the monitor the app is gone.
        let app = Arc::downgrade(reporter);
        let spawned = std::thread::Builder::new()
            .name("monitor port".into())
            .spawn(move || match loopback::read_port_line(&mut out) {
                Ok(p) => {
                    let _ = port.set(p);
                    crate::monitor::wait_for_end(out);
                    if let Some(app) = app.upgrade() {
                        app.monitor_ended();
                    }
                }
                Err(e) => tracing::warn!("crash monitor didn't say its port: {e}"),
            });
        if let Err(e) = spawned {
            reporter.give_up(&format!("no thread to hear the monitor's port ({e})"));
        }
    }

    /// The monitor's process has ended. While the app still runs, connected to it, that is no normal
    /// end (another program ended it, or it failed): the log says crash reports are off from here on.
    /// Nothing is said when Windows is ending the session, and may end the monitor first.
    /// (Before the connection it is the connector's to see.)
    fn monitor_ended(&self) {
        let expected = {
            let kept = self.lock_kept();
            kept.clean || kept.ending
        };
        if self.connected() && !expected && !self.off() {
            self.give_up("the crash monitor has ended");
        }
    }

    /// Connect to the monitor: on the caller's thread for [`FIRST_TRY`], then, if it hasn't
    /// answered yet, from a thread of its own until [`CONNECT_FOR`] is up. The first try's end
    /// only hands the try over: a monitor that listens past it (a slow start) is still reached.
    fn connect(reporter: &Arc<Self>) {
        let mut tries = Tries::new();
        let deadline = tries.started + CONNECT_FOR;
        if reporter.connect_until(tries.started + FIRST_TRY, &mut tries) {
            Self::connect_in_background(reporter, deadline, tries);
        }
    }

    /// Connect to the monitor from a thread of its own. It listens a moment after it starts,
    /// and a slow start (a cold disk at log-on, a busy computer) must neither hold the window
    /// back nor take the monitor away: it may answer later, and what was sent meanwhile goes
    /// over then. Past `deadline` it is given up.
    fn connect_in_background(reporter: &Arc<Self>, deadline: Instant, mut tries: Tries) {
        let connector = Arc::clone(reporter);
        let spawned = std::thread::Builder::new()
            .name("monitor connector".into())
            .spawn(move || {
                if connector.connect_until(deadline, &mut tries) {
                    connector.give_up(&format!("crash monitor didn't answer: {}", tries.error));
                }
            });
        if let Err(e) = spawned {
            reporter.give_up(&format!("no thread to connect with ({e})"));
        }
    }

    /// Try to connect until it answers, the app quits, the monitor goes on its own, or the
    /// system refuses the same way once too often: false then. True when `deadline` came first,
    /// the monitor still not answering: the caller hands the try over or gives up. Never waits
    /// past `deadline`.
    fn connect_until(&self, deadline: Instant, tries: &mut Tries) -> bool {
        loop {
            if self.off() || self.is_clean() {
                return false;
            }
            match self.link() {
                Ok(client) => {
                    // What was sent before the connection goes again, under the kept lock and
                    // before the client is published: a `session` or `state` arriving while this
                    // runs waits for the lock, so what reaches the monitor keeps its order, and
                    // the newer of two sessions is the one sent last.
                    let kept = self.lock_kept();
                    if kept.clean {
                        // The app quit as we connected: a connection now would look to the
                        // monitor like a fresh app that is about to die.
                        return false;
                    }
                    // First of all, as Windows may end the app at any moment now.
                    if kept.ending {
                        self.say_over_pipe(true);
                        Self::send_json(&client, kind::ENDING, &true);
                    }
                    if let Some(s) = &kept.session {
                        Self::send_json(&client, kind::SESSION, s);
                    }
                    if let Some(s) = &kept.state {
                        Self::send_json(&client, kind::STATE, s);
                    }
                    let _ = self.client.set(client);
                    let ending = kept.ending;
                    drop(kept);
                    // In before the system ends the process. Not under the lock: a monitor that
                    // hangs now would hold back what Windows says next as well.
                    if ending && let Some(client) = self.client.get() {
                        let _ = client.ping_for(loopback::AT_SESSION_END);
                    }
                    tracing::info!(
                        "crash monitor {} listening, {} ms after start",
                        self.monitor_pid().unwrap_or_default(),
                        tries.started.elapsed().as_millis()
                    );
                    return false;
                }
                Err(e) => {
                    // A monitor that couldn't listen has already said why in its own log and
                    // gone: don't try for a process that is already gone.
                    if self.monitor_exited() {
                        self.give_up("crash monitor exited before it listened");
                        return false;
                    }
                    // A listener on the monitor's port that didn't prove itself is no monitor:
                    // nothing more is said to it.
                    if e.kind() == std::io::ErrorKind::PermissionDenied {
                        self.give_up(&format!("crash monitor didn't prove itself: {e}"));
                        return false;
                    }
                    // The same refusal over and over is the system's answer about this
                    // connection: trying the whole minute would only end the same way. The
                    // monitor simply not being there yet (starting) is not a refusal, and
                    // doesn't count: that is what the minute is for.
                    let refusal = refusal_of(&e);
                    tries.same_refusals =
                        refusals_after(tries.same_refusals, &tries.last_refusal, &refusal);
                    tries.last_refusal = refusal;
                    tries.error = e.to_string();
                    if tries.same_refusals >= SAME_REFUSALS {
                        self.give_up(&format!("crash monitor keeps being refused: {e}"));
                        return false;
                    }
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return true;
                    }
                    // Up to the deadline, not past it: the window thread is held no longer
                    // than its first try, and the last try is made at the deadline.
                    pause(tries.wait.min(left));
                    tries.wait = (tries.wait * 2).min(RETRY_MAX);
                }
            }
        }
    }

    /// Crash reports are off for the session: the monitor can never be reached, or is gone. It
    /// is ended, so no second Mister Cleaner process stays behind.
    fn give_up(&self, why: &str) {
        tracing::warn!("crash reports are off for this session ({why})");
        self.off.store(true, Ordering::Release);
        if let Some(mut child) = self.lock_monitor().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// The monitor's process id.
    pub fn monitor_pid(&self) -> Option<u32> {
        self.lock_monitor().as_ref().map(Child::id)
    }

    /// Connected to the monitor? (The connection is made first on the window thread, then from
    /// a thread of its own.)
    pub fn connected(&self) -> bool {
        self.client.get().is_some()
    }

    /// The app has quit normally: nothing more is sent, so a connection made after this can't
    /// be taken for a fresh app, and a monitor that never connected is ended at once instead of
    /// lingering beside a closed app.
    pub fn clean(&self) {
        let ending = {
            let mut kept = self.lock_kept();
            kept.clean = true;
            kept.ending
        };
        if let Some(client) = self.client.get() {
            if ending {
                let _ = client.tell_at_session_end(kind::CLEAN, b"null");
                return;
            }
            Self::send_json(client, kind::CLEAN, &());
            let _ = client.ping();
        } else if let Some(mut child) = self.lock_monitor().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Windows is ending the session (`true`: the window heard WM_QUERYENDSESSION), or called
    /// it off (`false`: WM_ENDSESSION said no). Logging off or shutting down may end the app
    /// before it quits normally; the monitor then makes no report of it.
    ///
    /// The window waits meanwhile, so the monitor's answer gets a second at most
    /// ([`loopback::AT_SESSION_END`]). One that is too slow for it still learns it: what the app sent
    /// over the connection is lost when it ends unread, what it wrote to the monitor's standard
    /// input isn't.
    pub fn ending(&self, ending: bool) {
        self.lock_kept().ending = ending;
        // Not before the monitor has said its port: it holds the app's process by then, for which
        // its standard input has to be empty. The connector says it otherwise.
        if self.port.get().is_some() {
            self.say_over_pipe(ending);
        }
        if let Some(client) = self.client.get() {
            // In before the system ends the process.
            Self::tell_ending(client, ending);
        }
    }

    fn tell_ending(client: &loopback::Client, ending: bool) {
        let word: &[u8] = if ending { b"true" } else { b"false" };
        if let Err(e) = client.tell_at_session_end(kind::ENDING, word) {
            tracing::warn!("the crash monitor didn't answer as the session ends: {e}");
        }
    }

    /// The same over the monitor's standard input ([`pipe`]): a byte, so it never waits for a
    /// monitor that doesn't read.
    fn say_over_pipe(&self, ending: bool) {
        let word = if ending { pipe::ENDING } else { pipe::GOES_ON };
        if let Some(stdin) = self.lock_monitor().as_mut().and_then(|m| m.stdin.as_mut())
            && let Err(e) = stdin.write_all(&[word])
        {
            tracing::warn!("the crash monitor's standard input is closed: {e}");
        }
    }

    pub fn session(&self, s: &Session) {
        let mut kept = self.lock_kept();
        kept.session = Some(s.clone());
        if let Some(client) = self.client.get() {
            Self::send_json(client, kind::SESSION, s);
        }
    }

    /// Send the state when it changed since the last time.
    pub fn state(&self, s: &AppState) {
        let mut kept = self.lock_kept();
        if kept.state.as_ref() != Some(s) {
            kept.state = Some(s.clone());
            if let Some(client) = self.client.get() {
                Self::send_json(client, kind::STATE, s);
            }
        }
    }

    pub fn panic(&self, p: &Panic) {
        if let Some(client) = self.client.get() {
            Self::send_json(client, kind::PANIC, p);
            Self::send_log(client);
            // The messages are in before the dump request.
            let _ = client.ping();
        }
    }

    pub fn freeze(&self, f: &Freeze) {
        if let Some(client) = self.client.get() {
            Self::send_json(client, kind::FREEZE, f);
            Self::send_log(client);
            let _ = client.ping();
        }
    }

    /// The last lines logged, from memory, for the report (the disk may still hold the file's):
    /// the newest that fit in [`LOG_BYTES`].
    fn send_log(client: &loopback::Client) {
        let mut lines = crate::logs::recent();
        let mut bytes = 0;
        let keep = lines
            .iter()
            .rev()
            .take_while(|l| {
                bytes += l.len() + 4;
                bytes <= LOG_BYTES
            })
            .count();
        lines.drain(..lines.len() - keep);
        if !lines.is_empty() {
            Self::send_json(client, kind::LOG, &lines);
        }
    }

    pub fn recovered(&self) {
        if let Some(client) = self.client.get() {
            Self::send_json(client, kind::RECOVERED, &());
        }
    }

    /// Ask the monitor for a dump of this process, `context` being the thread that asks (from
    /// crash-handler). True when it was written. Takes no lock: a fault can come while any
    /// other thread is anywhere else.
    pub fn dump(&self, context: &crash_handler::CrashContext) -> bool {
        self.client
            .get()
            .is_some_and(|client| client.request_dump(context).is_ok())
    }

    fn send_json(client: &loopback::Client, kind: u32, body: &impl serde::Serialize) {
        if let Ok(b) = serde_json::to_vec(body) {
            let _ = client.send_message(kind, b);
        }
    }

    fn lock_monitor(&self) -> MutexGuard<'_, Option<Child>> {
        self.monitor.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_clean(&self) -> bool {
        self.lock_kept().clean
    }

    fn off(&self) -> bool {
        self.off.load(Ordering::Acquire)
    }

    /// One try at the connection: the monitor's port once it has said it (`NotFound` before:
    /// it is starting), then the hello.
    fn link(&self) -> std::io::Result<loopback::Client> {
        let port = self
            .port
            .get()
            .copied()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        loopback::Client::connect(port, &self.key)
    }

    /// The monitor is gone on its own (it couldn't listen, or the computer took it).
    fn monitor_exited(&self) -> bool {
        self.lock_monitor()
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(Some(_))))
    }
}

/// Wait before the next try. (The tests ask how long this thread was made to wait so, [`ASKED`]: how
/// long it really took says more about how busy the computer is.)
fn pause(wait: Duration) {
    #[cfg(test)]
    ASKED.set(ASKED.get() + wait);
    std::thread::sleep(wait);
}

#[cfg(test)]
thread_local! {
    /// All this thread has asked [`pause`] for.
    static ASKED: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// What a failed try means for [`SAME_REFUSALS`]: `None` when the monitor simply isn't there yet
/// (it is starting: its port not said yet, or nothing listening on it yet — what the minute is
/// for), or a refusal, by kind, to tell one kind from another (a listener that doesn't prove
/// itself is `PermissionDenied`).
fn refusal_of(e: &std::io::Error) -> Option<std::io::ErrorKind> {
    match e.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => None,
        kind => Some(kind),
    }
}

/// The count of refusals in a row, after one more: the same refusal as last time counts up
/// ([`SAME_REFUSALS`] of them and the try is given up), another kind starts over, and the
/// monitor not being there yet was never one.
fn refusals_after(
    count: u32,
    last: &Option<std::io::ErrorKind>,
    refusal: &Option<std::io::ErrorKind>,
) -> u32 {
    match (refusal, last) {
        (Some(r), Some(l)) if r == l => count + 1,
        (Some(_), _) => 1,
        (None, _) => 0,
    }
}

#[cfg(test)]
mod tests;
