use super::*;
use crate::loopback::{Handler, LoopAction, NoDump};
use std::io::Read;
use std::net::{Ipv4Addr, TcpListener};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A long-lived program in the monitor's place, so a test can end it (a real one exits only
/// with the app).
fn slow_program() -> std::process::Child {
    std::process::Command::new("ping.exe")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("the stand-in monitor starts")
}

/// A reporter with `monitor` in the monitor's place (or none) and a key of its own; its port is
/// set by the test, as the monitor's standard output would.
fn reporter(monitor: Option<Child>) -> Arc<Reporter> {
    Arc::new(Reporter {
        client: OnceLock::new(),
        key: loopback::new_key().unwrap(),
        port: Arc::new(OnceLock::new()),
        monitor: Mutex::new(monitor),
        kept: Mutex::new(Kept::default()),
        off: AtomicBool::new(false),
    })
}

/// What the monitor's side has received, as (kind, body).
type Received = Arc<std::sync::Mutex<Vec<(u32, Vec<u8>)>>>;

/// A monitor's side that records what arrives, and answers pings.
struct Record(Received);

impl Handler for Record {
    fn create_minidump_file(&self) -> std::io::Result<(std::fs::File, PathBuf)> {
        Err(std::io::Error::other("no dumps are asked for here"))
    }
    fn on_minidump_created(&self, _: Result<(std::fs::File, PathBuf), NoDump>) -> LoopAction {
        LoopAction::Continue
    }
    fn on_message(&self, kind: u32, buffer: Vec<u8>) {
        self.0.lock().unwrap().push((kind, buffer));
    }
}

/// The monitor's side for `reporter`, on a thread of its own: it tells the reporter its port as
/// the monitor's standard output does.
fn serve_for(reporter: &Reporter) -> Received {
    let seen: Received = Arc::new(std::sync::Mutex::new(Vec::new()));
    serve_with(reporter, Box::new(Record(Arc::clone(&seen))));
    seen
}

/// [`serve_for`], what arrives going to `handler`.
fn serve_with(reporter: &Reporter, handler: Box<dyn Handler>) {
    let (key, port) = (reporter.key, Arc::clone(&reporter.port));
    std::thread::spawn(move || {
        let _ = loopback::serve(key, std::process::id(), None, handler, move |p| {
            let _ = port.set(p);
            Ok(())
        });
    });
}

/// How long this thread has been made to wait between tries, in whole milliseconds (a sleep may end a
/// few microseconds early by the clock the deadline is read from).
fn asked() -> Duration {
    Duration::from_millis(ASKED.get().as_millis() as u64)
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < limit, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A monitor starting is not a refusal: its port not said yet and nothing listening yet don't
/// count, the real refusals do, and the count runs to the give-up.
#[test]
fn a_slow_start_is_not_a_refusal() {
    let by_kind = std::io::Error::from;
    let refused = std::io::ErrorKind::InvalidInput;
    // The monitor starting: its port not said yet, or nothing listening on it yet.
    assert_eq!(refusal_of(&by_kind(std::io::ErrorKind::NotFound)), None);
    assert_eq!(
        refusal_of(&by_kind(std::io::ErrorKind::ConnectionRefused)),
        None
    );
    assert_eq!(refusal_of(&by_kind(refused)), Some(refused));
    assert!(refusal_of(&std::io::Error::from_raw_os_error(10022)).is_some());
    // None of the starts above count toward the give-up…
    assert_eq!(refusals_after(0, &None, &None), 0);
    // …a first refusal does…
    assert_eq!(refusals_after(0, &None, &Some(refused)), 1);
    // …the same one counts up to it…
    assert_eq!(
        refusals_after(SAME_REFUSALS - 1, &Some(refused), &Some(refused)),
        SAME_REFUSALS
    );
    // …another kind starts over, and a start that comes back resets it.
    assert_eq!(
        refusals_after(
            SAME_REFUSALS - 1,
            &Some(refused),
            &Some(std::io::ErrorKind::TimedOut)
        ),
        1
    );
    assert_eq!(refusals_after(SAME_REFUSALS - 1, &Some(refused), &None), 0);
}

/// A monitor that exits at once (it couldn't listen) is given up at the first look that finds it
/// gone, without a wait, and nothing ever connects. Told by the waits asked for, as in the tests below,
/// not by a clock: on a busy computer Windows alone can take seconds to start a program, or to go on
/// after a short sleep.
#[test]
fn a_monitor_that_exits_before_listening_is_not_waited_for() {
    // A system program that starts and exits at once, gone before the first look.
    let mut gone = std::process::Command::new("whoami.exe")
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("the monitor program starts");
    gone.wait().unwrap();
    let reporter = reporter(Some(gone));
    let mut tries = Tries::new();
    let not_there_yet = reporter.connect_until(tries.started + CONNECT_FOR, &mut tries);
    assert!(!not_there_yet, "a gone monitor is taken for a slow one");
    assert!(reporter.off(), "a gone monitor isn't given up");
    assert_eq!(asked(), Duration::ZERO, "a gone monitor was waited for");

    // The same from the start: the program knows none of the monitor's arguments, and says no port.
    let dir = tempfile::tempdir().unwrap();
    let reporter =
        Reporter::start(Path::new("whoami.exe"), dir.path()).expect("the monitor program starts");
    let held = asked();
    assert!(held <= FIRST_TRY, "the window thread was held {held:?}");
    // However long it takes to run (`None`: it has been given up already).
    if let Some(child) = reporter.lock_monitor().as_mut() {
        child.wait().unwrap();
    }
    wait_until("a gone monitor is kept being waited for", || reporter.off());
    assert!(!reporter.connected());
}

/// What is sent before the connection is made is kept for it: a monitor that listens late (a
/// slow start at log-on) misses nothing, and what arrives keeps its order.
#[test]
fn what_is_sent_before_the_connection_is_kept_for_it() {
    // A reporter with no monitor process of its own: only its connection is tested. The session
    // and the state are sent while nothing is listening, the way they are when the monitor is
    // slow.
    let reporter = reporter(None);
    let session = Session {
        version: "test".into(),
        ..Default::default()
    };
    reporter.session(&session);
    let state = AppState {
        section: "custom".into(),
        found: 2,
        ..Default::default()
    };
    reporter.state(&state);
    assert!(!reporter.connected());
    Reporter::connect_in_background(&reporter, Instant::now() + CONNECT_FOR, Tries::new());
    // The monitor comes up late, past the first tries the connector has already made.
    std::thread::sleep(Duration::from_millis(200));
    let seen = serve_for(&reporter);
    wait_until("the connection never came", || reporter.connected());
    let arrived = |wanted: u32| seen.lock().unwrap().iter().any(|(k, _)| *k == wanted);
    // The messages reach the monitor once it has read them (a moment after the connect).
    wait_until("the session didn't reach the monitor", || {
        arrived(kind::SESSION)
    });
    wait_until("the state didn't reach the monitor", || {
        arrived(kind::STATE)
    });
    // And what is sent once connected goes once, not again with the kept ones.
    reporter.clean();
    let count = |wanted: u32| {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| *k == wanted)
            .count()
    };
    assert_eq!(count(kind::SESSION), 1);
    assert_eq!(count(kind::STATE), 1);
    assert_eq!(count(kind::CLEAN), 1);
}

/// Windows ending the session before the monitor is connected is told to it once it is, before
/// anything else: the app may be ended at any moment then, and that is no unexplained exit.
#[test]
fn windows_ending_the_session_before_the_connection_is_told_first() {
    let reporter = reporter(None);
    reporter.session(&Session::default());
    reporter.ending(true);
    assert!(!reporter.connected());
    let seen = serve_for(&reporter);
    let mut tries = Tries::new();
    assert!(!reporter.connect_until(tries.started + CONNECT_FOR, &mut tries));
    assert!(reporter.connected());
    // Its answer comes after everything sent before it was read.
    reporter.client.get().unwrap().ping().unwrap();
    let seen = seen.lock().unwrap();
    let kinds: Vec<u32> = seen.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds, [kind::ENDING, kind::SESSION]);
    assert_eq!(seen[0].1, b"true");
}

/// A monitor's side that says what arrives, then hangs until the test lets it go.
struct Hangs(Sender<u32>, std::sync::Mutex<Receiver<()>>);

impl Handler for Hangs {
    fn create_minidump_file(&self) -> std::io::Result<(std::fs::File, PathBuf)> {
        Err(std::io::Error::other("no dumps are asked for here"))
    }
    fn on_minidump_created(&self, _: Result<(std::fs::File, PathBuf), NoDump>) -> LoopAction {
        LoopAction::Continue
    }
    fn on_message(&self, kind: u32, _: Vec<u8>) {
        let _ = self.0.send(kind);
        let _ = self.1.lock().unwrap().recv();
    }
}

/// A monitor that hangs right after the connection doesn't hold it back: the wait for its answer
/// comes once the connection is there for everyone, with nothing locked.
#[test]
fn a_monitor_that_hangs_as_windows_ends_the_session_holds_nothing_back() {
    let reporter = reporter(None);
    reporter.ending(true);
    let (says, said) = channel();
    let (go, held) = channel::<()>();
    serve_with(
        &reporter,
        Box::new(Hangs(says, std::sync::Mutex::new(held))),
    );
    Reporter::connect_in_background(&reporter, Instant::now() + CONNECT_FOR, Tries::new());
    // Only a wait for its answer reaches this limit: a ping gives up later still in tests.
    const HANGS: Duration = Duration::from_secs(60);
    let first = said.recv_timeout(HANGS).unwrap();
    assert_eq!(first, kind::ENDING);
    // It hangs now. The connector may still hold the lock for a moment after the connection is
    // there, so both are looked at together.
    let limit = Instant::now() + HANGS;
    while !(reporter.connected() && reporter.kept.try_lock().is_ok()) {
        assert!(Instant::now() < limit, "something waits for its answer");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(go);
}

/// Windows asks before it ends the session, then ends it, and gives a window five seconds for each: a
/// monitor that never answers holds neither up. In this crate's tests an ordinary wait for an
/// answer is far longer than the limit here.
#[test]
fn a_monitor_that_never_answers_does_not_hold_up_the_end_of_the_session() {
    let reporter = reporter(None);
    let (says, said) = channel();
    let (go, held) = channel::<()>();
    serve_with(
        &reporter,
        Box::new(Hangs(says, std::sync::Mutex::new(held))),
    );
    let mut tries = Tries::new();
    assert!(!reporter.connect_until(tries.started + CONNECT_FOR, &mut tries));
    assert!(reporter.connected());
    let (done, returned) = channel();
    let app = Arc::clone(&reporter);
    std::thread::spawn(move || {
        app.ending(true);
        app.ending(true);
        let _ = done.send(());
    });
    // The word was sent, and the monitor hangs on it.
    let first = said.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(first, kind::ENDING);
    returned
        .recv_timeout(Duration::from_secs(30))
        .expect("the end of the session waits for a monitor that never answers");
    drop(go);
}

/// The end of the session is also said over the monitor's standard input, where it isn't lost when
/// the app ends before the monitor reads it; not before the monitor has said its port, as it looks at
/// that pipe until then.
#[test]
fn the_end_of_the_session_goes_over_the_monitors_standard_input_too() {
    for port_said in [true, false] {
        // Windows' own sort in the monitor's place: it gives back what it read once its input closes.
        let system = std::env::var_os("SystemRoot").unwrap();
        let sort = std::process::Command::new(Path::new(&system).join(r"System32\sort.exe"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let reporter = reporter(Some(sort));
        if port_said {
            // No one listens on it: nothing here connects.
            reporter.port.set(1).unwrap();
        }
        reporter.ending(true);
        reporter.ending(false);
        let sort = reporter.lock_monitor().take().unwrap();
        let read = sort.wait_with_output().unwrap().stdout;
        let read = String::from_utf8(read).unwrap();
        assert_eq!(read.trim(), if port_said { "EG" } else { "" });
    }
}

/// A monitor that never says its port is ended when the time is up, not waited for past it, and
/// nothing is left behind.
#[test]
fn a_monitor_that_never_answers_is_ended_when_the_time_is_up() {
    const TIME: Duration = Duration::from_millis(300);
    let reporter = reporter(Some(slow_program()));
    let mut tries = Tries::new();
    let deadline = tries.started + TIME;
    assert!(
        reporter.connect_until(deadline, &mut tries),
        "the try didn't end because its time was up"
    );
    assert!(Instant::now() >= deadline, "the try ended early");
    let waited = asked();
    assert!(
        waited <= TIME,
        "asked to wait {waited:?}, past the deadline"
    );
    // The time is up already: the connector thread gives the monitor up.
    Reporter::connect_in_background(&reporter, deadline, tries);
    wait_until("the give-up is not remembered", || reporter.off());
    assert!(!reporter.connected());
    assert!(
        reporter.monitor_pid().is_none(),
        "the monitor was not ended"
    );
}

/// A monitor that listens only after the window thread's first try is still connected to, from
/// the connector thread: the first try's end hands the try over, it gives nothing up. (It did
/// give up, and ended the monitor: a monitor slower than half a second to start, a cold start or
/// a busy computer, left the whole session without crash reports.)
#[test]
fn a_monitor_slower_than_the_first_try_is_still_connected_to() {
    // The monitor's process, alive and not listening yet.
    let reporter = reporter(Some(slow_program()));
    let started = Instant::now();
    Reporter::connect(&reporter);
    // The window thread is held for its first try only, then goes on.
    assert!(started.elapsed() >= FIRST_TRY, "the first try ended early");
    let held = asked();
    assert!(held <= FIRST_TRY, "the window thread was held {held:?}");
    assert!(!reporter.connected());
    assert!(!reporter.off(), "the first try's end gave the monitor up");
    assert!(
        reporter.monitor_pid().is_some(),
        "the slow monitor was ended"
    );
    // The monitor listens a second after the first try ended.
    std::thread::sleep(Duration::from_secs(1));
    serve_for(&reporter);
    wait_until("the slow monitor was never connected to", || {
        reporter.connected()
    });
    assert!(!reporter.off());
    if let Some(mut child) = reporter.lock_monitor().take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// A clean exit ends a monitor that never connected, and nothing is sent after it: a connection
/// made then would look to the monitor like a fresh app about to die.
#[test]
fn a_clean_exit_ends_a_monitor_that_never_connected_and_sends_no_more() {
    // A monitor in the monitor's place, alive and never connected to, and a session sent while
    // nothing is connected.
    let reporter = reporter(Some(slow_program()));
    let seen = serve_for(&reporter);
    wait_until("the monitor never listened", || {
        reporter.port.get().is_some()
    });
    reporter.session(&Session {
        version: "test".into(),
        ..Default::default()
    });
    // The app quits normally: the never-connected monitor is ended at once.
    reporter.clean();
    assert!(
        reporter.monitor_pid().is_none(),
        "the never-connected monitor was left behind"
    );
    // The connector that was on its way stops without connecting or sending.
    let timed_out =
        reporter.connect_until(Instant::now() + Duration::from_secs(1), &mut Tries::new());
    assert!(!timed_out, "the connector kept trying after a clean exit");
    assert!(!reporter.connected(), "connected after a clean exit");
    assert!(
        seen.lock().unwrap().is_empty(),
        "something was sent after the clean exit"
    );
}

/// A listener on the monitor's port that doesn't prove it is the monitor is told nothing: the
/// reporter gives crash reports up for the session at once, and its session never goes there.
#[test]
fn a_listener_that_is_not_the_monitor_is_told_nothing() {
    let impostor = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = impostor.local_addr().unwrap().port();
    let heard = std::thread::spawn(move || {
        let (mut s, _) = impostor.accept().unwrap();
        // The app's challenge, anything for a proof, then whatever the app says next.
        let mut first = [0u8; 8 + loopback::KEY];
        s.read_exact(&mut first).unwrap();
        std::io::Write::write_all(&mut s, &[9u8; loopback::KEY * 2]).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut rest = Vec::new();
        let _ = s.read_to_end(&mut rest);
        rest
    });
    let reporter = reporter(Some(slow_program()));
    reporter.session(&Session {
        version: "secret".into(),
        ..Default::default()
    });
    reporter.port.set(port).unwrap();
    let timed_out =
        reporter.connect_until(Instant::now() + Duration::from_secs(5), &mut Tries::new());
    assert!(!timed_out);
    assert!(reporter.off(), "crash reports kept trying an impostor");
    assert!(!reporter.connected());
    assert!(
        reporter.monitor_pid().is_none(),
        "the monitor was left behind"
    );
    assert!(
        heard.join().unwrap().is_empty(),
        "the app said more to a listener that didn't prove itself"
    );
}

/// A monitor that ends while the app runs is noticed, by its standard output closing: crash reports
/// are off from then on, and the log says so. After a normal close, or while Windows ends the session,
/// its end is expected.
#[test]
fn a_monitor_that_ends_while_the_app_runs_is_noticed() {
    for expected in [None, Some("closed"), Some("session ending")] {
        let reporter = reporter(None);
        let (out, said) = std::io::pipe().unwrap();
        Reporter::listen_for_port(&reporter, out);
        let (key, mut port) = (reporter.key, said.try_clone().unwrap());
        std::thread::spawn(move || {
            let handler = Box::new(Record(Received::default()));
            let _ = loopback::serve(key, std::process::id(), None, handler, move |p| {
                std::io::Write::write_all(&mut port, loopback::port_line(p).as_bytes())
            });
        });
        let mut tries = Tries::new();
        assert!(!reporter.connect_until(tries.started + CONNECT_FOR, &mut tries));
        assert!(reporter.connected());
        assert!(!reporter.off(), "a monitor that runs is taken for gone");
        // Asked directly: no wait could show that nothing comes later.
        match expected {
            Some("closed") => reporter.clean(),
            Some(_) => reporter.ending(true),
            None => {}
        }
        if let Some(why) = expected {
            reporter.monitor_ended();
            assert!(!reporter.off(), "{why}: taken for a failure");
        }
        let app = Arc::downgrade(&reporter);
        // The monitor's process ends: Windows closes its standard output.
        drop(said);
        if expected.is_none() {
            wait_until("a monitor gone isn't noticed", || reporter.off());
        }
        // The thread that waits for it doesn't keep the app's side alive.
        drop(reporter);
        wait_until("the app's side is kept alive", || app.upgrade().is_none());
    }
}
