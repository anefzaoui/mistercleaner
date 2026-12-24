use super::*;
use std::time::Instant;

/// What stands for Windows' calls on a dump's file, which only the app has: nothing is marked, and the
/// `.dmp` name is a link to the staged file. That file is found by what it is, not by the new name: of
/// two dumps in one second, the second is staged as `.dmp-2.part`.
const FILES: ByHandle = ByHandle {
    going: |_, _| Ok(()),
    rename: |file, to| {
        let is = |m: std::fs::Metadata| Ok::<_, std::io::Error>((m.created()?, m.len()));
        let this = is(file.metadata()?)?;
        for entry in std::fs::read_dir(to.parent().unwrap())? {
            let staged = entry?.path();
            let part = staged.extension().is_some_and(|e| e == "part");
            if part && is(std::fs::metadata(&staged)?)? == this {
                return std::fs::hard_link(staged, to);
            }
        }
        Err(std::io::ErrorKind::NotFound.into())
    },
};

/// The app's connection, once the monitor listens on `port`.
fn connect(port: u16, key: &Key) -> loopback::Client {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        match loopback::Client::connect(port, key) {
            Ok(c) => return c,
            Err(e) if Instant::now() > limit => panic!("the monitor never listened: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// A connection that goes before it says anything (a try caught halfway, the monitor still
/// starting) doesn't end the monitor: the app's next connection is served, and its leaving is
/// the one that ends it.
#[test]
fn a_connection_gone_before_it_said_anything_is_not_the_app_leaving() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_path_buf();
    let key = loopback::new_key().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (told, port) = std::sync::mpsc::channel();
    let served = std::thread::spawn(move || {
        serve(key, &data, std::process::id(), None, FILES, tx, move |p| {
            told.send(p).map_err(std::io::Error::other)
        })
    });
    let port = port.recv_timeout(Duration::from_secs(10)).unwrap();
    // A connection that says nothing and goes; the monitor has seen it go once it answers the
    // next connection's ping.
    drop(connect(port, &key));
    let app = connect(port, &key);
    app.ping().expect("the monitor still answers");
    assert!(matches!(rx.try_recv(), Ok(Event::Unheard)));
    assert!(
        rx.try_recv().is_err(),
        "the monitor took the silent connection for the app"
    );
    app.send_message(crate::protocol::kind::CLEAN, b"null")
        .unwrap();
    app.ping().unwrap();
    drop(app);
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Event::Gone { clean, .. }) => assert!(clean, "the app's clean exit was lost"),
        other => panic!("the app's leaving wasn't seen: {other:?}"),
    }
    served.join().unwrap().unwrap();
}

/// A session as the app says it.
const SESSION: &[u8] = br#"{"version":"0.1.0","commit":"","install":"","os":"Windows","os_version":"","arch":"","language":"","pid":1,"exe":"","started":0}"#;

/// The app's end of the pipe, for a test: the key's line, then the bytes its sender sends, open
/// until that is dropped.
struct Pipe {
    key: std::io::Cursor<Vec<u8>>,
    open: std::sync::mpsc::Receiver<u8>,
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.key.read(buf)?;
        if n > 0 {
            return Ok(n);
        }
        // Blocks until a byte comes, or the sender is dropped: the pipe's other end is closed then.
        Ok(self.open.recv().map_or(0, |byte| {
            buf[0] = byte;
            1
        }))
    }
}

/// The monitor's standard output, for a test: what it says goes to the test.
struct Out(std::sync::mpsc::Sender<Vec<u8>>);

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.send(buf.to_vec()).map_err(std::io::Error::other)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn args(dir: &Path) -> MonitorArgs {
    MonitorArgs {
        data: dir.join("data"),
        parent: std::process::id(),
    }
}

fn reports(data: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(crashes_dir(data))
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// [`watch`]'s `hold` that gives `held`, or can't hold the app.
fn holding(held: Option<OwnedHandle>) -> impl FnOnce(u32) -> std::io::Result<OwnedHandle> {
    move |_| held.ok_or_else(|| std::io::Error::other("not held, by the test"))
}

/// A watch started as the app starts its monitor: its key over the pipe, its port read back
/// from what the monitor says. Returns the watch, the app's end of the pipe (drop it: the app is
/// gone), and the app's connection.
fn watching(
    m: &MonitorArgs,
    held: Option<OwnedHandle>,
    grace: Duration,
) -> (
    std::thread::JoinHandle<Outcome>,
    std::sync::mpsc::Sender<u8>,
    loopback::Client,
) {
    let (watch, app_end, port, key) = listening(m, held, grace);
    (watch, app_end, connect(port, &key))
}

/// [`watching`], the app not connected yet: the monitor's port and the key instead.
fn listening(
    m: &MonitorArgs,
    held: Option<OwnedHandle>,
    grace: Duration,
) -> (
    std::thread::JoinHandle<Outcome>,
    std::sync::mpsc::Sender<u8>,
    u16,
    loopback::Key,
) {
    let key = loopback::new_key().unwrap();
    let (app_end, open) = std::sync::mpsc::channel::<u8>();
    let pipe = Pipe {
        key: std::io::Cursor::new(loopback::key_line(&key).into_bytes()),
        open,
    };
    let (said, out) = std::sync::mpsc::channel();
    let watch = {
        let m = m.clone();
        std::thread::spawn(move || {
            watch_with(
                &m,
                holding(held),
                FILES,
                pipe,
                Out(said),
                grace,
                Session::default,
            )
        })
    };
    let line = out.recv_timeout(Duration::from_secs(10)).unwrap();
    let port = loopback::read_port_line(&mut line.as_slice()).unwrap();
    (watch, app_end, port, key)
}

/// An app that said who it was and then went without its clean mark (ended from outside, or a
/// crash nothing caught) leaves an Exit report, with no dump; one that closed normally leaves
/// nothing.
#[test]
fn an_unexplained_exit_becomes_a_report_and_a_clean_one_does_not() {
    for clean in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        // The app's process stays (its pipe open) all along: only its connection tells.
        let (watch, _app_end, app) = watching(&m, None, Duration::from_secs(60));
        let session = crate::protocol::Session {
            version: "0.1.0".into(),
            ..Default::default()
        };
        app.send_message(
            crate::protocol::kind::SESSION,
            serde_json::to_vec(&session).unwrap(),
        )
        .unwrap();
        if clean {
            app.send_message(crate::protocol::kind::CLEAN, b"null")
                .unwrap();
        }
        app.ping().unwrap();
        drop(app);
        match watch.join().unwrap() {
            Outcome::Exited(made) => {
                assert!(!clean, "a clean exit was reported");
                assert_eq!(made.kind, Kind::Exit);
                assert!(made.dump.is_none());
                assert!(
                    made.text
                        .contains("Description: Mister Cleaner closed unexpectedly"),
                    "{}",
                    made.text
                );
                assert_eq!(reports(&m.data), std::slice::from_ref(&made.path));
                assert_eq!(std::fs::read_to_string(&made.path).unwrap(), made.text);
            }
            Outcome::Closed => {
                assert!(clean, "an unexplained exit wasn't reported");
                assert!(reports(&m.data).is_empty());
            }
            other => panic!("{other:?}"),
        }
    }
}

/// Windows logging off or shutting down ends the app without its clean mark; the app says so
/// first (it hears it: WM_QUERYENDSESSION), and its leaving then is no unexplained exit. A
/// shutdown cancelled after it was announced counts as nothing.
#[test]
fn a_session_ending_is_no_unexplained_exit() {
    for (said, reported) in [(&[true][..], false), (&[true, false][..], true)] {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        let (watch, _app_end, app) = watching(&m, None, Duration::from_secs(60));
        let session = crate::protocol::Session {
            version: "0.1.0".into(),
            ..Default::default()
        };
        app.send_message(
            crate::protocol::kind::SESSION,
            serde_json::to_vec(&session).unwrap(),
        )
        .unwrap();
        for ending in said {
            app.send_message(
                crate::protocol::kind::ENDING,
                serde_json::to_vec(ending).unwrap(),
            )
            .unwrap();
        }
        app.ping().unwrap();
        drop(app);
        match watch.join().unwrap() {
            Outcome::Closed => assert!(!reported, "{said:?}: no report"),
            Outcome::Exited(_) => assert!(reported, "{said:?}: a report"),
            other => panic!("{other:?}"),
        }
        assert_eq!(reports(&m.data).is_empty(), !reported, "{said:?}");
    }
}

/// What the app says of the session's end over its connection is lost when Windows ends the app
/// before the monitor has read it. Said over the pipe as well it isn't, and no report is made; one
/// called off counts as nothing there too, also when the connection only told of the end.
#[test]
fn a_session_ending_the_connection_lost_is_no_unexplained_exit() {
    use crate::protocol::pipe;
    for (over_pipe, connection, reported) in [
        (&[pipe::ENDING][..], false, false),
        (&[pipe::ENDING, pipe::GOES_ON][..], false, true),
        (&[pipe::ENDING, pipe::GOES_ON][..], true, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        let (watch, app_end, app) = watching(&m, None, Duration::from_secs(60));
        app.send_message(crate::protocol::kind::SESSION, SESSION)
            .unwrap();
        if connection {
            app.send_message(crate::protocol::kind::ENDING, b"true")
                .unwrap();
        }
        app.ping().unwrap();
        for byte in over_pipe {
            app_end.send(*byte).unwrap();
        }
        // The app has ended: its connection and its end of the pipe go together.
        drop((app, app_end));
        let outcome = watch.join().unwrap();
        let made = matches!(outcome, Outcome::Exited(_));
        assert_eq!(made, reported, "{over_pipe:?}, {connection}: {outcome:?}");
        assert_eq!(reports(&m.data).len(), usize::from(reported));
    }
}

/// The same for an app that ended before the monitor had read a word from its connection.
#[test]
fn a_session_ending_before_a_word_was_read_is_no_unexplained_exit() {
    for (ending, reported) in [(true, false), (false, true)] {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        let (watch, app_end, app) = watching(&m, None, Duration::from_millis(300));
        if ending {
            app_end.send(crate::protocol::pipe::ENDING).unwrap();
        }
        app.ping().unwrap();
        drop((app, app_end));
        let outcome = watch.join().unwrap();
        let made = matches!(outcome, Outcome::Exited(_));
        assert_eq!(made, reported, "{ending}: {outcome:?}");
        assert_eq!(reports(&m.data).len(), usize::from(reported));
    }
}

/// A dump of the app `pid`, as the app asks for one (no exception: a freeze's).
fn dump(app: &loopback::Client, pid: u32) {
    app.request_dump(&crash_handler::CrashContext {
        exception_pointers: std::ptr::null(),
        process_id: pid,
        thread_id: 0,
        exception_code: 0,
    })
    .unwrap();
}

/// A freeze the app lives through doesn't end the watch: its dump is the first outcome, and
/// what follows still arrives over the same connection: the window answering again, a later
/// crash's dump, the app leaving.
#[test]
fn a_freeze_the_app_lives_through_is_followed_by_what_comes_after() {
    use crate::protocol::kind;
    let dir = tempfile::tempdir().unwrap();
    // The app is a child process: the one the monitor dumps.
    let child = crate::test_child::Idle::start();
    let m = MonitorArgs {
        parent: child.id(),
        ..args(dir.path())
    };
    let (watch, _app_end, app) = watching(&m, child.held(), Duration::from_secs(60));
    let session = crate::protocol::Session {
        version: "0.1.0".into(),
        ..Default::default()
    };
    app.send_message(kind::SESSION, serde_json::to_vec(&session).unwrap())
        .unwrap();
    app.send_message(kind::FREEZE, br#"{"ui_thread":7,"seconds":8}"#)
        .unwrap();
    app.ping().unwrap();
    dump(&app, child.id());
    let Outcome::Dump {
        dump: Some(first),
        kind: Kind::Freeze,
        events,
        ..
    } = watch.join().unwrap()
    else {
        panic!("the freeze's dump wasn't the outcome");
    };
    assert!(first.exists());
    app.send_message(kind::RECOVERED, b"null").unwrap();
    app.ping().unwrap();
    dump(&app, child.id());
    drop(app);
    let next = |what: &str| {
        events
            .recv_timeout(Duration::from_secs(30))
            .unwrap_or_else(|e| panic!("no {what}: {e}"))
    };
    assert!(matches!(next("recovery"), Event::Recovered));
    match next("second dump") {
        Event::Dump { path, kind, .. } => {
            assert_eq!(kind, Kind::Crash);
            assert_ne!(path, first);
            assert!(path.exists());
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(next("leaving"), Event::Gone { clean: false, .. }));
}

/// An app that couldn't be held open is never dumped: the report is made without its dump, and the
/// app still gets its answer.
#[test]
fn an_app_that_isnt_held_is_reported_without_a_dump() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let m = MonitorArgs {
        parent: child.id(),
        ..args(dir.path())
    };
    let (watch, _app_end, app) = watching(&m, None, Duration::from_secs(60));
    dump(&app, child.id());
    let outcome = watch.join().unwrap();
    let Outcome::Dump {
        dump: None,
        kind,
        notes,
        ..
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert!(reports(&m.data).is_empty(), "a dump's file was made");
    let made = report::make(None, kind, *notes, &m.data, &[]);
    assert!(
        made.text
            .contains("\nNo snapshot: the app's process isn't held open\n"),
        "{}",
        made.text
    );
}

/// A dump that fails leaves no file behind, and its report says why.
#[test]
fn a_failed_dump_leaves_no_file_and_its_report_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let m = MonitorArgs {
        parent: child.id(),
        ..args(dir.path())
    };
    let (watch, _app_end, app) = watching(&m, child.held(), Duration::from_secs(60));
    // A process that isn't there to be read any more, only held.
    let pid = child.id();
    drop(child);
    dump(&app, pid);
    let outcome = watch.join().unwrap();
    let Outcome::Dump {
        dump: None,
        kind,
        notes,
        events,
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    let left = reports(&m.data);
    assert!(left.is_empty(), "a failed dump's file stays: {left:?}");
    let made = report::make(None, kind, *notes, &m.data, &[]);
    assert!(made.text.contains("\nNo snapshot: "), "{}", made.text);
    // What comes after doesn't say it again.
    app.send_message(crate::protocol::kind::CLEAN, b"null")
        .unwrap();
    drop(app);
    match events.recv_timeout(Duration::from_secs(30)) {
        Ok(Event::Gone { notes, .. }) => assert_eq!(notes.no_dump, None),
        other => panic!("{other:?}"),
    }
}

/// A crash whose own record can't be read still has its report with every thread's stack: it names
/// the thread that asked, and says what is missing. The next report doesn't.
#[test]
fn a_crash_whose_record_cant_be_read_still_has_its_stacks() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let m = MonitorArgs {
        parent: child.id(),
        ..args(dir.path())
    };
    let (watch, _app_end, app) = watching(&m, child.held(), Duration::from_secs(60));
    // One of its threads, from a dump of its own.
    dump(&app, child.id());
    let Outcome::Dump {
        dump: Some(first),
        events,
        ..
    } = watch.join().unwrap()
    else {
        panic!("the first dump wasn't written");
    };
    let thread = crate::analyze::analyze(&first, &[]).unwrap().threads[0].id;
    app.request_dump(&crash_handler::CrashContext {
        // The first page is never anyone's memory.
        exception_pointers: std::ptr::without_provenance(0x10),
        process_id: child.id(),
        thread_id: thread,
        exception_code: 0,
    })
    .unwrap();
    dump(&app, child.id());
    let next = || match events.recv_timeout(Duration::from_secs(30)) {
        Ok(Event::Dump { path, kind, notes }) => (path, kind, notes),
        other => panic!("{other:?}"),
    };
    let (path, kind, notes) = next();
    let made = report::make(Some(&path), kind, notes, &m.data, &[]);
    assert!(
        made.text.contains("its own record couldn't be read"),
        "{}",
        made.text
    );
    assert_eq!(made.crashed_thread().map(|t| t.id), Some(thread));
    assert!(
        made.text.contains("-- Thread that crashed: "),
        "{}",
        made.text
    );
    assert_eq!(made.signature, "crash without its record");
    // The snapshot read alone, as a developer who is sent it does, doesn't pass for a whole one.
    let alone = report::make(Some(&path), kind, Notes::default(), &m.data, &[]);
    assert!(
        alone
            .text
            .contains("This snapshot has no record of the crash itself"),
        "{}",
        alone.text
    );
    assert!(!alone.text.contains("Crash at 0x0"), "{}", alone.text);
    assert_eq!(alone.signature, made.signature);
    assert_eq!(next().2.exception_lost, None);
}

/// With no file to write a dump in (its folder gone), the report is still asked for, and says so.
#[test]
fn a_dump_without_a_file_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let (key, pid, held) = (loopback::new_key().unwrap(), child.id(), child.held());
    let (tx, rx) = std::sync::mpsc::channel();
    let (told, port) = std::sync::mpsc::channel();
    // A file where the crashes folder should be.
    std::fs::write(crashes_dir(dir.path()), b"").unwrap();
    let data = dir.path().to_path_buf();
    let served = std::thread::spawn(move || {
        serve(key, &data, pid, held, FILES, tx, move |p| {
            told.send(p).map_err(std::io::Error::other)
        })
    });
    let app = connect(port.recv_timeout(Duration::from_secs(10)).unwrap(), &key);
    dump(&app, pid);
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Event::DumpFailed { notes, .. }) => {
            // In plain words, and which path it was in the details (#216).
            let made = report::make(None, Kind::Crash, notes, dir.path(), &[]);
            assert!(
                made.text.contains(
                    "\nNo snapshot: there is a file where the folder for crash reports, or a folder \
                     above it, should be, so no snapshot was kept\nDetails: "
                ),
                "{}",
                made.text
            );
            assert!(
                made.text.contains("crashes is not a folder\n"),
                "{}",
                made.text
            );
        }
        other => panic!("{other:?}"),
    }
    app.send_message(crate::protocol::kind::CLEAN, b"null")
        .unwrap();
    drop(app);
    served.join().unwrap().unwrap();
}

/// The app is held once its key is read, when nothing is left in its pipe: what `hold` asks of the
/// pipe is then an answer.
#[test]
fn the_app_is_held_after_its_key_is_read() {
    use std::sync::Arc;
    struct Line(std::io::Cursor<Vec<u8>>, Arc<AtomicBool>);
    impl Read for Line {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            let all = self.0.position() == self.0.get_ref().len() as u64;
            self.1.store(all, Ordering::Release);
            Ok(n)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let m = args(dir.path());
    let read = Arc::new(AtomicBool::new(false));
    let line = loopback::key_line(&loopback::new_key().unwrap()).into_bytes();
    let pipe = Line(std::io::Cursor::new(line), read.clone());
    let (said, _out) = std::sync::mpsc::channel();
    let (held, when) = std::sync::mpsc::channel();
    let hold = move |_| {
        held.send(read.load(Ordering::Acquire)).unwrap();
        Err(std::io::Error::other("not held, by the test"))
    };
    watch_with(
        &m,
        hold,
        FILES,
        pipe,
        Out(said),
        Duration::ZERO,
        Session::default,
    );
    assert_eq!(when.try_recv(), Ok(true), "held before the key was read");
}

/// With no folder to write in, the monitor doesn't start watching: the app learns there are no
/// reports.
#[test]
fn a_monitor_without_its_folder_says_so_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let m = args(dir.path());
    std::fs::create_dir_all(&m.data).unwrap();
    std::fs::write(crashes_dir(&m.data), b"a file in its place").unwrap();
    let (said, out) = std::sync::mpsc::channel();
    let outcome = watch_with(
        &m,
        holding(None),
        FILES,
        std::io::empty(),
        Out(said),
        Duration::ZERO,
        Session::default,
    );
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    assert!(out.try_recv().is_err(), "a port was said");
}

/// An app that went before it gave its key (its pipe closed at once): the monitor leaves, with
/// no report and nothing listening.
#[test]
fn an_app_gone_before_its_key_ends_the_watch_without_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let m = args(dir.path());
    let (said, out) = std::sync::mpsc::channel();
    let outcome = watch_with(
        &m,
        holding(None),
        FILES,
        std::io::empty(),
        Out(said),
        Duration::from_millis(50),
        Session::default,
    );
    assert!(matches!(outcome, Outcome::Closed));
    assert!(out.try_recv().is_err(), "a port was said with no app");
    assert!(reports(&m.data).is_empty());
}

/// An app that went before it ever connected (its pipe closed, and no connection came within the
/// grace) leaves its report: one that closes normally ends its monitor instead. Not when it had said
/// that Windows ends the session.
#[test]
fn an_app_gone_before_it_connected_is_reported() {
    for (ending, reported) in [(false, true), (true, false)] {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        let (watch, app_end, ..) = listening(&m, None, Duration::from_millis(50));
        if ending {
            app_end.send(crate::protocol::pipe::ENDING).unwrap();
        }
        drop(app_end);
        let outcome = watch.join().unwrap();
        let made = matches!(outcome, Outcome::Exited(_));
        assert_eq!(made, reported, "{ending}: {outcome:?}");
        assert_eq!(reports(&m.data).len(), usize::from(reported));
    }
}

/// The same for one that went before the monitor listened: there is no one left to tell the port.
#[test]
fn an_app_gone_before_the_monitor_listened_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let m = args(dir.path());
    let key = loopback::new_key().unwrap();
    let (said, out) = std::sync::mpsc::channel();
    drop(out);
    let outcome = watch_with(
        &m,
        holding(None),
        FILES,
        std::io::Cursor::new(loopback::key_line(&key).into_bytes()),
        Out(said),
        Duration::from_millis(50),
        Session::default,
    );
    assert!(matches!(outcome, Outcome::Exited(_)), "{outcome:?}");
    assert_eq!(reports(&m.data).len(), 1);
}

/// What the watch comes to when `events` came in this order, and the reports it left. The monitor
/// knows the app as version "0.1.0" on "Windows 7".
fn after(events: impl IntoIterator<Item = Event>) -> (Outcome, usize) {
    let dir = tempfile::tempdir().unwrap();
    let m = args(dir.path());
    crate::place::made(&crashes_dir(&m.data)).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    for event in events {
        tx.send(event).unwrap();
    }
    // A watch that isn't over after them would end as Closed here, not wait for ever.
    drop(tx);
    let about = || Session {
        version: "0.1.0".into(),
        os_version: "Windows 7".into(),
        ..Default::default()
    };
    let outcome = until_over(&m, rx, about);
    let left = reports(&m.data).len();
    (outcome, left)
}

/// An app that ended before it connected, or right after, leaves its report, though the monitor never
/// read a word from it: what it sent can be lost with it. The monitor says the versions in its place,
/// and nothing it can't know.
#[test]
fn an_app_gone_before_a_word_from_it_is_reported() {
    for events in [
        vec![Event::ParentGone],
        vec![Event::Unheard, Event::ParentGone],
    ] {
        let came = format!("{events:?}");
        let (outcome, left) = after(events);
        let Outcome::Exited(made) = outcome else {
            panic!("{came}: its end wasn't reported: {outcome:?}");
        };
        assert_eq!((made.kind, left), (Kind::Exit, 1), "{came}");
        for says in [
            "Description: Mister Cleaner closed unexpectedly",
            "Mister Cleaner: 0.1.0",
            "System: Windows 7",
        ] {
            assert!(made.text.contains(says), "{came}, {says}: {}", made.text);
        }
        for unknown in ["Theme:", "Running for:"] {
            assert!(!made.text.contains(unknown), "{unknown} {}", made.text);
        }
    }
}

/// An app whose first try went unheard and whose next connection closed normally leaves no report.
#[test]
fn an_app_that_closed_normally_after_a_lost_try_is_not_reported() {
    let closed = Event::Gone {
        clean: true,
        notes: Notes::default(),
    };
    let (outcome, left) = after([Event::Unheard, closed]);
    assert!(matches!(outcome, Outcome::Closed), "{outcome:?}");
    assert_eq!(left, 0);
}

/// The pipe's end is an end of file, or an error other than an interruption.
#[test]
fn the_pipe_ends_at_its_end_of_file_or_an_error() {
    wait_for_end(std::io::empty());
    struct Broken(u32);
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => Err(std::io::ErrorKind::Interrupted.into()),
                2 => Ok(3),
                _ => Err(std::io::ErrorKind::BrokenPipe.into()),
            }
        }
    }
    let mut b = Broken(0);
    wait_for_end(&mut b);
    assert_eq!(b.0, 3);
}
