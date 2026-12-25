use super::*;
use std::os::windows::io::AsHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// What the handler heard, for the tests.
#[derive(Default)]
struct Heard {
    messages: Vec<(u32, Vec<u8>)>,
    connected: usize,
    disconnected: usize,
    dumps: usize,
    files: usize,
    /// Why each dump that failed did (a failure then says why, #100).
    failed: Vec<String>,
    /// The threads whose exception wasn't in their dump.
    exceptions_lost: Vec<u32>,
}

struct Record(Arc<Mutex<Heard>>, PathBuf);

impl Handler for Record {
    /// A new file for each dump (`test-1.dmp`, `test-2.dmp`...): a file just written may still
    /// be held open by another program (an antivirus scanning it), so it isn't written over.
    fn create_minidump_file(&self) -> io::Result<(File, PathBuf)> {
        let n = {
            let mut h = self.0.lock().unwrap();
            h.files += 1;
            h.files
        };
        let path = self.1.join(format!("test-{n}.dmp"));
        Ok((File::create(&path)?, path))
    }
    fn on_minidump_created(&self, result: Result<(File, PathBuf), NoDump>) -> LoopAction {
        let mut h = self.0.lock().unwrap();
        match result {
            Ok(_) => h.dumps += 1,
            Err(e) => h.failed.push(e.to_string()),
        }
        LoopAction::Continue
    }
    fn on_exception_unreadable(&self, thread: u32) {
        self.0.lock().unwrap().exceptions_lost.push(thread);
    }
    fn on_message(&self, kind: u32, buffer: Vec<u8>) {
        self.0.lock().unwrap().messages.push((kind, buffer));
    }
    fn on_client_connected(&self, _: usize) -> LoopAction {
        self.0.lock().unwrap().connected += 1;
        LoopAction::Continue
    }
    fn on_client_disconnected(&self, n: usize) -> LoopAction {
        self.0.lock().unwrap().disconnected += 1;
        if n == 0 {
            LoopAction::Exit
        } else {
            LoopAction::Continue
        }
    }
}

/// A monitor serving this test's process on a thread of its own, its key, and its port once it
/// listens.
struct Monitor {
    heard: Arc<Mutex<Heard>>,
    key: Key,
    port: u16,
    served: std::thread::JoinHandle<Result<(), String>>,
}

/// A monitor watching this test's process as the app's: it hears its messages, and refuses its
/// dumps (never of the monitor's own process).
fn monitor(dir: &Path) -> Monitor {
    monitor_of(dir, std::process::id(), None)
}

/// A monitor watching the app `app`, another process held as `held`, whose dumps it writes.
fn monitor_of(dir: &Path, app: u32, held: Option<OwnedHandle>) -> Monitor {
    monitor_within(dir, app, held, HELLO_HERE)
}

/// The same, with its own limit for a connection's hello.
fn monitor_within(dir: &Path, app: u32, held: Option<OwnedHandle>, hello: Duration) -> Monitor {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let key = new_key().unwrap();
    let (told, port) = mpsc::channel();
    let served = {
        let handler = Box::new(Record(heard.clone(), dir.to_path_buf()));
        std::thread::spawn(move || {
            serve_within(key, app, held, handler, hello, move |p| {
                told.send(p).map_err(io::Error::other)
            })
        })
    };
    let port = port
        .recv_timeout(Duration::from_secs(10))
        .expect("the monitor never said its port");
    Monitor {
        heard,
        key,
        port,
        served,
    }
}

impl Monitor {
    fn client(&self) -> Client {
        Client::connect(self.port, &self.key).expect("the app's connection")
    }

    /// The app has left: the monitor ends.
    fn ended(self) -> Arc<Mutex<Heard>> {
        self.served.join().unwrap().unwrap();
        self.heard
    }
}

fn context(pid: u32) -> crash_handler::CrashContext {
    crash_handler::CrashContext {
        exception_pointers: std::ptr::null(),
        process_id: pid,
        thread_id: 0,
        exception_code: 0,
    }
}

/// HMAC-SHA256 as RFC 4231 gives it (its test case 2).
#[test]
fn hmac_is_rfc_4231s() {
    let mac = hmac(b"Jefe", &[b"what do ya want ", b"for nothing?"]);
    let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

/// The key goes over the monitor's standard input as one line, read a byte at a time so what
/// follows it in the pipe stays there; anything else is refused.
#[test]
fn the_key_line_reads_back_and_nothing_else_does() {
    let key: Key = std::array::from_fn(|i| i as u8 * 7);
    let mut pipe = io::Cursor::new(format!("{}rest", key_line(&key)).into_bytes());
    assert_eq!(read_key_line(&mut pipe).unwrap(), key);
    let mut rest = String::new();
    pipe.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "rest");
    for bad in [
        "",
        "\n",
        "00ff\n",
        &format!("{}00\n", key_line(&key).trim()),
        &"zz".repeat(KEY).to_string(),
        &format!("{}\n", "zz".repeat(KEY)),
        &"0".repeat(10_000),
    ] {
        assert!(
            read_key_line(&mut io::Cursor::new(bad.as_bytes())).is_err(),
            "{bad:?}"
        );
    }
    // The app gone before its key: the pipe's end.
    let e = read_key_line(&mut io::empty()).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn the_port_line_reads_back_and_nothing_else_does() {
    assert_eq!(
        read_port_line(&mut io::Cursor::new(port_line(51234))).unwrap(),
        51234
    );
    for bad in [
        "",
        "\n",
        "MCLPORT\n",
        "MCLPORT 0\n",
        "MCLPORT x\n",
        "51234\n",
        "PORT 1\n",
    ] {
        assert!(
            read_port_line(&mut io::Cursor::new(bad.as_bytes())).is_err(),
            "{bad:?}"
        );
    }
}

#[test]
fn a_dump_request_reads_back() {
    let req = DumpRequest {
        exception_pointers: 0x1234_5678_9abc,
        process_id: 42,
        thread_id: 7,
        exception_code: 0xC000_0005_u32 as i32,
        number: 9,
    };
    let mut b = [0u8; DUMP_REQUEST];
    b[..8].copy_from_slice(&req.exception_pointers.to_le_bytes());
    b[8..12].copy_from_slice(&req.process_id.to_le_bytes());
    b[12..16].copy_from_slice(&req.thread_id.to_le_bytes());
    b[16..20].copy_from_slice(&req.exception_code.to_le_bytes());
    b[20..].copy_from_slice(&req.number.to_le_bytes());
    assert_eq!(DumpRequest::read(&b), Some(req));
    assert_eq!(DumpRequest::read(&b[..DUMP_REQUEST - 1]), None);
}

/// The app's messages reach the handler in order, a ping waits for them, and the app's leaving
/// ends the monitor.
#[test]
fn messages_and_leaving_go_through() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor(dir.path());
    let app = m.client();
    app.send_message(1, b"{\"a\":1}").unwrap();
    app.send_message(7, vec![b'x'; 30_000]).unwrap();
    app.ping().unwrap();
    {
        let h = m.heard.lock().unwrap();
        assert_eq!(h.connected, 1);
        assert_eq!(h.messages.len(), 2);
        assert_eq!(h.messages[0], (1, b"{\"a\":1}".to_vec()));
        assert_eq!(h.messages[1].0, 7);
        assert_eq!(h.messages[1].1.len(), 30_000);
    }
    drop(app);
    assert_eq!(m.ended().lock().unwrap().disconnected, 1);
}

/// A program without the key (any program can connect to 127.0.0.1, an unelevated one beside
/// an elevated monitor too) is closed unheard: its messages and dump requests go nowhere. The
/// app's own connection is served after it.
#[test]
fn a_client_without_the_key_is_closed_unheard() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor(dir.path());
    // With a wrong key, the monitor's proof doesn't check out: the client says nothing more.
    let mut wrong = m.key;
    wrong[0] ^= 1;
    let e = Client::connect(m.port, &wrong)
        .err()
        .expect("a wrong key connected");
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    // One that answers the monitor's challenge with anything is closed before a message.
    let mut stranger = TcpStream::connect((Ipv4Addr::LOCALHOST, m.port)).unwrap();
    stranger.write_all(MAGIC).unwrap();
    stranger.write_all(&[7u8; KEY]).unwrap();
    let mut answer = [0u8; KEY * 2];
    stranger.read_exact(&mut answer).unwrap();
    stranger.write_all(&[0u8; KEY]).unwrap();
    // A dump request and a message as if welcomed; the monitor closes the connection instead.
    let mut req = [0u8; DUMP_REQUEST];
    req[8..12].copy_from_slice(&std::process::id().to_le_bytes());
    let _ = stranger.write_all(&header(CRASH, DUMP_REQUEST as u32));
    let _ = stranger.write_all(&req);
    let _ = stranger.write_all(&header(USER + 1, 2));
    let _ = stranger.write_all(b"{}");
    stranger
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut welcome = [0u8; 1];
    assert!(
        !matches!(stranger.read(&mut welcome), Ok(1)),
        "the monitor welcomed a client without the key"
    );
    let app = m.client();
    app.ping().unwrap();
    {
        let h = m.heard.lock().unwrap();
        assert!(h.messages.is_empty(), "a stranger's message was heard");
        assert_eq!(h.files, 0, "a stranger's dump request was acted on");
        assert_eq!(h.connected, 1, "a stranger was counted as the app");
    }
    drop(app);
    m.ended();
}

/// A listener on the monitor's port that isn't the monitor (it doesn't hold the key) can't make
/// the app talk to it: the app sends its challenge, sees no proof, and sends nothing else, its
/// own proof included.
#[test]
fn a_listener_without_the_key_is_told_nothing() {
    let impostor = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = impostor.local_addr().unwrap().port();
    let heard = std::thread::spawn(move || {
        let (mut s, _) = impostor.accept().unwrap();
        let mut first = [0u8; MAGIC.len() + KEY];
        s.read_exact(&mut first).unwrap();
        // Anything for a proof, then whatever the app says next.
        s.write_all(&[9u8; KEY * 2]).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut rest = Vec::new();
        let _ = s.read_to_end(&mut rest);
        rest
    });
    let key = new_key().unwrap();
    let e = Client::connect(port, &key)
        .err()
        .expect("connected to an impostor");
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    assert!(
        heard.join().unwrap().is_empty(),
        "the app said more to a listener that didn't prove itself"
    );
}

/// A dump asked for another process than the app's is refused before a file is made: no dump,
/// and the answer still comes (the asking thread doesn't hang).
#[test]
fn a_dump_of_another_process_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor(dir.path());
    let app = m.client();
    app.request_dump(&context(std::process::id().wrapping_add(4)))
        .unwrap();
    {
        let h = m.heard.lock().unwrap();
        assert_eq!(h.dumps, 0);
        assert_eq!(h.files, 0, "a file was made for another process's dump");
    }
    drop(app);
    m.ended();
}

/// A monitor never writes a dump of its own process, even told it is the app's: writing one
/// would stop its every other thread while it works. The answer still comes, and nothing is
/// opened or written.
#[test]
fn a_dump_of_the_monitors_own_process_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // Watching this process as the app: the monitor's own.
    let m = monitor(dir.path());
    let app = m.client();
    app.request_dump(&context(std::process::id())).unwrap();
    {
        let h = m.heard.lock().unwrap();
        assert_eq!(h.dumps, 0, "the monitor dumped its own process");
        assert_eq!(h.files, 0, "a file was made for the monitor's own dump");
    }
    drop(app);
    m.ended();
}

/// Set in the app's process that [`a_dump_of_the_app_is_written`] starts.
const DUMPED_APP: &str = "MCL_TEST_DUMPED_APP";

/// The test that process runs.
const APP_TEST: &str = "loopback::tests::the_app_asks_for_a_dump_of_itself";

/// The app's part of [`a_dump_of_the_app_is_written`], in a process of its own (it does nothing
/// in a normal run, where [`DUMPED_APP`] isn't set): told the monitor's key and port on its
/// standard input, it asks for a dump of itself.
#[test]
fn the_app_asks_for_a_dump_of_itself() {
    if std::env::var_os(DUMPED_APP).is_none() {
        return;
    }
    let mut told = io::stdin().lock();
    let key = read_key_line(&mut told).expect("the monitor's key");
    let port = read_port_line(&mut told).expect("the monitor's port");
    let app = Client::connect(port, &key).expect("the app's connection");
    app.request_dump(&context(std::process::id()))
        .expect("the dump");
}

/// A dump of the app (with no exception) is written, from outside as the monitor writes it: the
/// app is a process of its own, this test program again running the test above. Writing a dump
/// stops every other thread of the process it dumps for as long as it takes; a dump of this test
/// program once took 9 s on a CI runner, the tests running beside it stopped with it, and a log
/// test ran out of time (#94).
#[test]
fn a_dump_of_the_app_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", APP_TEST, "--test-threads=1", "--nocapture"])
        .env(DUMPED_APP, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // A console program: no console window of its own.
        .creation_flags(0x0800_0000)
        .spawn()
        .expect("the app's process starts");
    let app_id = app.id();
    let m = monitor_of(
        dir.path(),
        app_id,
        app.as_handle().try_clone_to_owned().ok(),
    );
    let mut told = app.stdin.take().unwrap();
    told.write_all((key_line(&m.key) + &port_line(m.port)).as_bytes())
        .unwrap();
    drop(told);
    let out = app.wait_with_output().unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(
        said.contains(&format!("test {APP_TEST} ... ok")),
        "the app ran: {said}"
    );
    let h = m.ended();
    let (dumps, failed) = {
        let h = h.lock().unwrap();
        (h.dumps, h.failed.clone())
    };
    assert_eq!(dumps, 1, "the app's dump wasn't written: {failed:?}");
    let size = std::fs::metadata(dir.path().join("test-1.dmp"))
        .unwrap()
        .len();
    assert!(size > 1000, "a dump of {size} bytes");
    // Of the app, never of this test program.
    let dumped = dumped_process(&dir.path().join("test-1.dmp"));
    assert_ne!(
        dumped,
        Some(std::process::id()),
        "the test program dumped itself"
    );
    assert_eq!(dumped, Some(app_id), "a dump of the app's process");
}

/// The process a dump was written of, as its own record says.
fn dumped_process(dump: &Path) -> Option<u32> {
    let dump = minidump::Minidump::read_path(dump).expect("a dump that reads");
    let misc = dump.get_stream::<minidump::MinidumpMiscInfo>().ok()?;
    misc.raw.process_id().copied()
}

/// The connection lives on after a dump: a frozen app that asked for one goes on, and what it
/// says next (its recovery), a second dump (a later crash) and its leaving all still arrive.
/// (Its child runs before it is dumped, as an app that asks does: one Windows was still setting up
/// lost its dumps now and then, all of them on a busy computer, #100.)
#[test]
fn the_connection_lives_on_after_a_dump() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let m = monitor_of(dir.path(), child.id(), child.held());
    let app = m.client();
    app.request_dump(&context(child.id())).unwrap();
    app.send_message(7, b"after the first dump").unwrap();
    app.ping().unwrap();
    app.request_dump(&context(child.id())).unwrap();
    // Read, then checked with the lock released (a failed check doesn't poison it).
    let (files, dumps, failed, messages, disconnected) = {
        let h = m.heard.lock().unwrap();
        (
            h.files,
            h.dumps,
            h.failed.clone(),
            h.messages.clone(),
            h.disconnected,
        )
    };
    assert_eq!((files, dumps), (2, 2), "a dump wasn't written: {failed:?}");
    assert_eq!(messages, vec![(7, b"after the first dump".to_vec())]);
    assert_eq!(disconnected, 0, "the connection closed after its dump");
    drop(app);
    let h = m.ended();
    let h = h.lock().unwrap();
    assert_eq!((h.connected, h.disconnected), (1, 1));
}

/// A monitor that takes the dump request and never answers (stuck, or gone without closing)
/// doesn't hold the crashed app for ever: the wait ends with an error.
#[test]
fn a_dump_never_answered_is_given_up() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = new_key().unwrap();
    let stuck = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        assert!(hello(&mut s, &key, HELLO_HERE).unwrap());
        s.write_all(&[WELCOME]).unwrap();
        s.set_read_timeout(None).unwrap();
        let (kind, size) = read_header(&mut s).unwrap();
        assert_eq!((kind, size), (CRASH, DUMP_REQUEST as u32));
        // Never answered; held open until the app has given up.
        let mut rest = Vec::new();
        let _ = s.read_to_end(&mut rest);
    });
    let mut app = Client::connect(port, &key).unwrap();
    app.dump_within = Duration::from_millis(300);
    let started = Instant::now();
    assert!(app.request_dump(&context(std::process::id())).is_err());
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "waited {:?} for a dump that never came",
        started.elapsed()
    );
    drop(app);
    stuck.join().unwrap();
}

/// Later than any limit here, on a slow computer too: what is still going on by then would have gone on
/// for ever.
const NEVER: Duration = Duration::from_secs(60);

/// Connections that say nothing take a thread each while they may still prove themselves: past
/// [`MAX_PENDING`] of them, a new one is closed at once. Once they are gone, the app connects.
#[test]
fn too_many_silent_connections_are_closed_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor(dir.path());
    let silent: Vec<TcpStream> = (0..MAX_PENDING)
        .map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, m.port)).unwrap())
        .collect();
    // Each is taken in turn: a ping-less wait until all have their thread.
    let limit = Instant::now() + NEVER;
    loop {
        let more = TcpStream::connect((Ipv4Addr::LOCALHOST, m.port)).unwrap();
        more.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let started = Instant::now();
        let closed = matches!((&more).read(&mut [0u8; 1]), Ok(0) | Err(_));
        if closed && started.elapsed() < Duration::from_secs(1) {
            break;
        }
        assert!(
            Instant::now() < limit,
            "a connection past the limit was given a thread"
        );
    }
    drop(silent);
    // The silent ones' threads end as their connections are gone; the app then connects.
    let limit = Instant::now() + NEVER;
    let app = loop {
        match Client::connect(m.port, &m.key) {
            Ok(c) => break c,
            Err(e) if Instant::now() > limit => panic!("the app never connected: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    app.ping().unwrap();
    drop(app);
    m.ended();
}

/// The hello has one time limit, not one for each piece of it: a connection that sends a byte
/// now and then is closed when the limit is up.
#[test]
fn a_hello_sent_a_byte_at_a_time_is_closed_at_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor_within(dir.path(), std::process::id(), None, HELLO_WITHIN);
    let slow = TcpStream::connect((Ipv4Addr::LOCALHOST, m.port)).unwrap();
    slow.set_read_timeout(Some(HELLO_WITHIN / 6)).unwrap();
    let started = Instant::now();
    // The first bytes are right, so only the time can close it.
    let mut hello = MAGIC.iter().copied().chain(std::iter::repeat(0));
    let closed = loop {
        let _ = (&slow).write_all(&[hello.next().unwrap()]);
        match (&slow).read(&mut [0u8; 1]) {
            Err(e) if [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut].contains(&e.kind()) => {}
            // Every piece came in time, the whole did not.
            Ok(1) => panic!("answered after {:?}", started.elapsed()),
            _ => break started.elapsed(),
        }
        if started.elapsed() > NEVER {
            break started.elapsed();
        }
    };
    assert!(closed < NEVER, "held its place for {closed:?}");
}

/// The app's side has the same one limit: a listener that answers a byte now and then doesn't keep
/// the app waiting past it.
#[test]
fn an_answer_sent_a_byte_at_a_time_is_given_up_at_the_limit() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let slow = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.read_exact(&mut [0u8; MAGIC.len() + KEY]).unwrap();
        let limit = Instant::now() + NEVER;
        // Until the app has gone (its end closed: the send fails), or long past its limit.
        while Instant::now() < limit && s.write_all(&[0]).is_ok() {
            std::thread::sleep(HELLO_WITHIN / 6);
        }
    });
    let started = Instant::now();
    let e = Client::connect_within(port, &new_key().unwrap(), HELLO_WITHIN)
        .err()
        .expect("connected to a listener that never answered");
    let waited = started.elapsed();
    assert!(waited < NEVER, "waited {waited:?}: {e}");
    assert!(
        [io::ErrorKind::WouldBlock, io::ErrorKind::TimedOut].contains(&e.kind()),
        "{e:?}"
    );
    slow.join().unwrap();
}

/// A dump whose exception can't be read in the app's memory would fail every time: it is written
/// without the exception, and says so.
#[test]
fn a_dump_with_an_unreadable_exception_is_written_without_it() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let m = monitor_of(dir.path(), child.id(), child.held());
    let app = m.client();
    let mut context = context(child.id());
    // The first page is never anyone's memory.
    context.exception_pointers = std::ptr::without_provenance(0x10);
    context.thread_id = 7;
    app.request_dump(&context).unwrap();
    let (dumps, failed, lost) = {
        let h = m.heard.lock().unwrap();
        (h.dumps, h.failed.clone(), h.exceptions_lost.clone())
    };
    assert_eq!((dumps, lost), (1, vec![7]), "{failed:?}");
    let written = dir.path().join("test-1.dmp");
    assert_eq!(dumped_process(&written), Some(child.id()));
    // A dump with nothing left out says nothing.
    app.request_dump(&self::context(child.id())).unwrap();
    let h = m.heard.lock().unwrap();
    assert_eq!((h.dumps, h.exceptions_lost.len()), (2, 1));
    drop(h);
    drop(app);
    m.ended();
}

/// A message larger than the app ever sends closes its connection before anything is allocated
/// for it; the app's side refuses to send one.
#[test]
fn a_message_past_the_limit_closes_the_connection() {
    let dir = tempfile::tempdir().unwrap();
    let m = monitor(dir.path());
    let app = m.client();
    assert!(
        app.send_message(1, vec![0u8; MAX_MESSAGE as usize + 1])
            .is_err()
    );
    // Its header alone, as another program would send it.
    (&app.stream)
        .write_all(&header(USER + 1, MAX_MESSAGE + 1))
        .unwrap();
    assert!(app.ping().is_err(), "the connection stayed open");
    assert!(m.heard.lock().unwrap().messages.is_empty());
    drop(app);
    m.ended();
}

/// `ERROR_BAD_LENGTH` as MiniDumpWriteDump gives it (`HRESULT_FROM_WIN32`): the app's modules
/// changed while its dump was read.
const DUMP_BAD_LENGTH: i32 = 0x8007_0018_u32 as i32;

/// A dump that failed once because the app changed while it was read (a DLL loaded meanwhile) is
/// tried again, from an emptied file: the file holds the second try's dump only (#100).
#[test]
fn a_dump_the_app_changed_under_is_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dump.dmp");
    let mut calls = 0;
    let file = tried(
        File::create(&path).unwrap(),
        |f| {
            calls += 1;
            if calls == 1 {
                f.write_all(b"the first try's half dump")?;
                return Err(io::Error::from_raw_os_error(DUMP_BAD_LENGTH));
            }
            f.write_all(b"the dump")
        },
        |_| None,
    )
    .unwrap();
    drop(file);
    assert_eq!(calls, 2);
    assert_eq!(std::fs::read(&path).unwrap(), b"the dump");
}

/// A dump that fails every time for that reason is given up after [`DUMP_TRIES`] tries, and its
/// error says so (the crashed app isn't held for ever).
#[test]
fn a_dump_that_keeps_failing_is_given_up() {
    let dir = tempfile::tempdir().unwrap();
    let mut calls = 0;
    let e = tried(
        File::create(dir.path().join("dump.dmp")).unwrap(),
        |_| {
            calls += 1;
            Err(io::Error::from_raw_os_error(DUMP_BAD_LENGTH))
        },
        |_| None,
    )
    .unwrap_err();
    assert_eq!(calls, DUMP_TRIES);
    // The code, not Windows' words for it, which are in the computer's language.
    assert_eq!(
        e,
        format!("Windows error 0x80070018 (after {DUMP_TRIES} tries)")
    );
}

/// What a report says of an error: Windows' code for it, never its words, which are in the computer's
/// language; the reasons written here are said as they are.
#[test]
fn a_windows_error_is_told_by_its_code() {
    let told = |code| super::told(&io::Error::from_raw_os_error(code));
    assert_eq!(told(5), "Windows error 5");
    assert_eq!(told(DUMP_BAD_LENGTH), "Windows error 0x80070018");
    assert_eq!(super::told(&io::Error::other("our words")), "our words");
}

/// A dump is tried again only while the app's connection is open: an app that left meanwhile (the
/// person ended it) is not dumped again.
#[test]
fn a_dump_isnt_tried_again_once_the_app_left() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let app = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, _) = listener.accept().unwrap();
    assert!(open(&stream), "a silent app is still there");
    (&app).write_all(b"x").unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.peek(&mut [0u8; 1]).unwrap();
    assert!(open(&stream), "an app that said more is still there");
    (&stream).read_exact(&mut [0u8; 1]).unwrap();
    let mut app = Some(app);
    let mut calls = 0;
    let e = tried(
        File::create(dir.path().join("dump.dmp")).unwrap(),
        |_| {
            calls += 1;
            if calls == 2 {
                drop(app.take());
                // Its end has arrived once a read says so.
                assert_eq!(stream.peek(&mut [0u8; 1]).unwrap(), 0);
            }
            Err(io::Error::from_raw_os_error(DUMP_BAD_LENGTH))
        },
        |_| (!open(&stream)).then_some("the app is gone"),
    )
    .unwrap_err();
    assert_eq!(calls, 2);
    assert!(e.ends_with("(the app is gone)"), "{e}");
}

/// The dump itself ([`write_dump`]) asks whether the app is still connected before another try: one
/// that failed for a reason worth another (here its exception can't be read) is given up because the
/// app is gone, once it is.
#[test]
fn the_dump_is_given_up_once_the_app_left() {
    let dir = tempfile::tempdir().unwrap();
    let child = crate::test_child::Idle::start();
    let held = child.held().unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let app = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, _) = listener.accept().unwrap();
    let request = DumpRequest {
        // The first page is never anyone's memory.
        exception_pointers: 0x10,
        process_id: child.id(),
        thread_id: 0,
        exception_code: 0,
        number: 1,
    };
    let dump = |name: &str| {
        let file = File::create(dir.path().join(name)).unwrap();
        write_dump(&request, &held, &stream, file).map(|(_, whole)| whole)
    };
    assert_eq!(dump("connected.dmp"), Ok(false), "while the app is there");
    drop(app);
    // Its end has arrived once a read says so.
    assert_eq!(stream.peek(&mut [0u8; 1]).unwrap(), 0);
    let gone = dump("gone.dmp").expect_err("a dump was written");
    assert!(gone.ends_with("(the app is gone)"), "{gone}");
}

/// Any other failure (the app's process can't be opened, the disk is full) is the dump's at once:
/// another try wouldn't do better.
#[test]
fn a_dump_that_failed_for_another_reason_isnt_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut calls = 0;
    let e = tried(
        File::create(dir.path().join("dump.dmp")).unwrap(),
        |_| {
            calls += 1;
            // ERROR_ACCESS_DENIED.
            Err(io::Error::from_raw_os_error(5))
        },
        |_| None,
    )
    .unwrap_err();
    assert_eq!(calls, 1);
    assert!(!e.contains("tries"), "{e}");
}

/// The two reasons a dump is tried again, as MiniDumpWriteDump gives them and plain; nothing else.
#[test]
fn only_the_app_changing_is_a_reason_to_try_again() {
    let code = |c: u32| io::Error::from_raw_os_error(c as i32);
    for again in [0x8007_0018, 0x8007_012B, 24, 299] {
        assert!(transient(&code(again)), "{again:#x}");
    }
    // Access denied, a bad parameter, a full disk (plain and HRESULT).
    for not in [5, 87, 112, 0x8007_0005, 0x8007_0057, 0x8007_0070] {
        assert!(!transient(&code(not)), "{not:#x}");
    }
    assert!(!transient(&io::Error::other("no code")));
}

/// A monitor's side that hangs on each message until the test lets it go on.
struct Hangs(Mutex<mpsc::Receiver<()>>);

impl Handler for Hangs {
    fn create_minidump_file(&self) -> io::Result<(File, PathBuf)> {
        Err(io::Error::other("no dumps are written here"))
    }
    fn on_minidump_created(&self, _: Result<(File, PathBuf), NoDump>) -> LoopAction {
        LoopAction::Continue
    }
    fn on_message(&self, _: u32, _: Vec<u8>) {
        let _ = self.0.lock().unwrap().recv();
    }
}

/// A connection to a monitor that hangs on each message, and what lets it go on.
fn hanging() -> (Client, mpsc::Sender<()>) {
    let key = new_key().unwrap();
    let (go, held) = mpsc::channel();
    let (told, port) = mpsc::channel();
    std::thread::spawn(move || {
        serve(
            key,
            std::process::id(),
            None,
            Box::new(Hangs(Mutex::new(held))),
            move |p| told.send(p).map_err(io::Error::other),
        )
    });
    let port = port.recv_timeout(Duration::from_secs(30)).unwrap();
    (Client::connect(port, &key).unwrap(), go)
}

const BRIEF: Duration = Duration::from_millis(300);

/// The answer of a ping that was given up comes late: it is no later ping's (what was sent since
/// isn't read yet), nor a dump's, which would end a crashed app before its dump is written.
#[test]
fn a_late_answer_is_taken_for_no_other() {
    let (client, go) = hanging();
    client.send_message(1, b"").unwrap();
    assert!(client.ping_for(BRIEF).is_err(), "answered while it hangs");
    // Told of the session's end meanwhile, it isn't waited for again: no other ping is sent.
    assert!(client.owes());
    assert!(client.tell_at_session_end(3, b"").is_err());
    assert_eq!(client.pings.load(Ordering::Acquire), 1);
    // The first ping's answer comes now, and the monitor hangs on the next message.
    client.send_message(2, b"").unwrap();
    go.send(()).unwrap();
    assert!(
        client.ping_for(BRIEF).is_err(),
        "an earlier ping's answer was taken for this one's"
    );
    go.send(()).unwrap();
    go.send(()).unwrap();
    // Another process's dump is refused, and answered: after both late answers.
    client.request_dump(&context(0)).unwrap();
    client.ping().unwrap();
    assert!(!client.owes());
}

/// The answer of a dump that was given up (a freeze's, on a disk that hung) comes late: it is not the
/// next dump's. A crashed app that took it for its own would end before its dump is written.
#[test]
fn a_late_dumps_answer_is_not_the_next_dumps() {
    let (mut client, go) = hanging();
    client.dump_within = BRIEF;
    // Another process's dump is refused, and answered.
    client.send_message(1, b"").unwrap();
    assert!(client.request_dump(&context(0)).is_err(), "answered early");
    // The first dump's answer comes now, and the monitor hangs on the next message.
    client.send_message(2, b"").unwrap();
    go.send(()).unwrap();
    assert!(
        client.request_dump(&context(0)).is_err(),
        "the first dump's answer was taken for the second's"
    );
    go.send(()).unwrap();
    client.dump_within = Duration::from_secs(60);
    client.request_dump(&context(0)).unwrap();
}

/// An answer that never comes to the ping that asked for it (it was lost, or another thread that waits
/// read it) costs that ping only: the next one's is still known for its own.
#[test]
fn a_lost_answer_costs_no_later_ping() {
    let (client, go) = hanging();
    client.send_message(1, b"").unwrap();
    assert!(client.ping_for(BRIEF).is_err(), "answered while it hangs");
    go.send(()).unwrap();
    let mut lost = [0u8; 8];
    let mut stream = &client.stream;
    stream.set_read_timeout(None).unwrap();
    stream.read_exact(&mut lost).unwrap();
    assert_eq!(lost[..4], PONG.to_ne_bytes());
    for _ in 0..2 {
        client.ping_for(Duration::from_secs(60)).unwrap();
    }
}

/// Two threads that wait at once each get their own answer, whichever of them reads it: one waits for
/// a ping's, the other for a dump's.
#[test]
fn threads_that_wait_at_once_each_get_their_answer() {
    const WITHIN: Duration = Duration::from_secs(20);
    let (mut client, go) = hanging();
    client.dump_within = WITHIN;
    for _ in 0..20 {
        client.send_message(1, b"").unwrap();
        std::thread::scope(|s| {
            let ping = s.spawn(|| client.ping_for(WITHIN));
            let dump = s.spawn(|| client.request_dump(&context(0)));
            // Both wait by now, or will: either way the answers come one after the other.
            std::thread::sleep(Duration::from_millis(20));
            go.send(()).unwrap();
            ping.join().unwrap().unwrap();
            dump.join().unwrap().unwrap();
        });
    }
}

/// A thread that waits for its own answer notes another's that comes first, for whoever waits for it:
/// the ping's answer reaches the thread that waits for a dump, and the dump's the one that waits for a
/// ping. The answers come in the order they were asked for, so this one always reads both.
#[test]
fn an_answer_read_by_another_thread_is_kept_for_its_own() {
    const WITHIN: Duration = Duration::from_secs(60);
    let (mut client, go) = hanging();
    client.dump_within = WITHIN;
    let number = client.pings.fetch_add(1, Ordering::AcqRel) + 1;
    client.send_message(1, b"").unwrap();
    client.send(PING, &number.to_ne_bytes()).unwrap();
    std::thread::scope(|s| {
        let dump = s.spawn(|| client.request_dump(&context(0)));
        go.send(()).unwrap();
        dump.join().unwrap().unwrap();
    });
    // Nothing is left to read: what was noted is all there is.
    let noted = || client.answered.load(Ordering::Acquire) >= number;
    assert!(noted(), "the ping's answer was lost to the other thread");

    let number = client.dumps.fetch_add(1, Ordering::AcqRel) + 1;
    let mut asked = [0u8; DUMP_REQUEST];
    asked[20..].copy_from_slice(&number.to_le_bytes());
    client.send(CRASH, &asked).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| client.ping_for(WITHIN)).join().unwrap().unwrap();
    });
    let noted = client.dumped.load(Ordering::Acquire) & dump_bit(number) != 0;
    assert!(noted, "the dump's answer was lost to the other thread");
}
