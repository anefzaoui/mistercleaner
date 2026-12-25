//! The built program as its own crash monitor (`mistercleaner --crash-monitor`), started and spoken
//! to as the app does: what `monitor_main` puts together (the hold on its folders, the hold on the
//! app's process) is checked where it runs, beside the tests of each part. No window: the monitor
//! has none, and the program standing for the app is a console one started without its console.
#![cfg(windows)]

mod late;

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use mcl_crash::loopback::{self, Client};
use mcl_crash::protocol::kind;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A process this test started, ended (that one, by its own handle) when dropped.
struct Started(Child);

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The process that stands for the app: it waits for a key that never comes. It has said something
/// by the time this returns, so it is past its start (a process still loading is harder to dump).
fn app() -> Started {
    let mut app = Started(
        Command::new("cmd.exe")
            .args(["/d", "/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    );
    let said = app.0.stdout.as_mut().unwrap().read(&mut [0u8; 1]);
    assert_eq!(said.unwrap(), 1, "the app's process ended at once");
    app
}

/// This program asks two import libraries for one of Windows' (build.rs, `one_spelling`).
#[test]
fn this_tests_first_uses_find_their_functions() {
    let (functions, wrong) = late::functions(&std::env::current_exe().unwrap());
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Rust's own library uses two on Windows 7 and one on a newer Windows.
    let least = if cfg!(target_vendor = "win7") { 2 } else { 1 };
    assert!(functions >= least, "only {functions}");
}

/// What the crashes folder of `data` has with the extension `ext`.
fn files(data: &Path, ext: &str) -> Vec<PathBuf> {
    std::fs::read_dir(data.join("crashes"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == ext))
        .collect()
}

/// The built program as the crash monitor of the process `app`, with `data` as its data folder and
/// its standard input from `input`.
fn monitor(data: &Path, app: u32, input: Stdio) -> Started {
    Started(
        Command::new(env!("CARGO_BIN_EXE_mistercleaner"))
            .args([mcl_crash::MONITOR_ARG, "--data"])
            .arg(data)
            .args(["--parent", &app.to_string()])
            .stdin(input)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    )
}

/// A connection to `monitor`, at the port it says over its standard output.
fn connect(monitor: &mut Started, key: &loopback::Key) -> Client {
    let mut out = monitor.0.stdout.take().unwrap();
    let (told, port) = mpsc::channel();
    std::thread::spawn(move || told.send(loopback::read_port_line(&mut out)));
    let port = port
        .recv_timeout(Duration::from_secs(60))
        .expect("the monitor never said its port")
        .unwrap();
    Client::connect(port, key).unwrap()
}

/// Ask for a dump of the process `app`, as the app does of itself: whether it was written.
fn ask_for_dump(client: &Client, app: u32) -> std::io::Result<()> {
    client.request_dump(&mcl_crash::crash_handler::CrashContext {
        exception_pointers: std::ptr::null(),
        process_id: app,
        thread_id: 0,
        exception_code: 0,
    })
}

/// Wait for `monitor` to leave by itself, once its report is written: the report.
fn report_of(monitor: Started, data: &Path) -> String {
    leaves(monitor);
    let reports = files(data, "txt");
    assert_eq!(reports.len(), 1, "{reports:?}");
    std::fs::read_to_string(&reports[0]).unwrap()
}

/// Wait for `monitor` to leave by itself.
fn leaves(mut monitor: Started) {
    let limit = Instant::now() + Duration::from_secs(60);
    let ended = loop {
        if let Some(status) = monitor.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < limit, "the monitor stays");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(ended.success(), "{ended}");
}

/// An app that Windows ended with the session leaves no report, also when the monitor never read
/// that over its connection; one that said nothing leaves its report.
#[test]
fn the_end_of_the_session_is_no_unexplained_exit() {
    for said in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let app = app();
        let (monitor, mut pipe, client) = watching(&data, app.0.id());
        let session = mcl_crash::protocol::Session::default();
        client
            .send_message(kind::SESSION, serde_json::to_vec(&session).unwrap())
            .unwrap();
        client.ping().unwrap();
        if said {
            pipe.write_all(&[mcl_crash::protocol::pipe::ENDING])
                .unwrap();
        }
        drop((client, pipe));
        if said {
            leaves(monitor);
            assert!(files(&data, "txt").is_empty(), "a report of a sign-out");
        } else {
            report_of(monitor, &data);
        }
    }
}

/// While the monitor runs its folders can't be moved away, for another to take their place; and it
/// holds the app's process, so it writes the dump the app asks for.
#[test]
fn the_monitor_holds_its_folders_and_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let app = app();
    let pid = app.0.id();
    let mut monitor = monitor(&data, pid, Stdio::piped());
    // The key over its standard input, whose other end stays open as long as the app runs.
    let key = loopback::new_key().unwrap();
    let mut pipe = monitor.0.stdin.take().unwrap();
    pipe.write_all(loopback::key_line(&key).as_bytes()).unwrap();
    let client = connect(&mut monitor, &key);

    for name in ["crashes", "logs"] {
        let moved = std::fs::rename(data.join(name), data.join("moved"));
        assert!(moved.is_err(), "{name} was moved away");
        assert!(data.join(name).is_dir(), "{name} isn't there");
    }

    ask_for_dump(&client, pid).unwrap();
    client.send_message(kind::CLEAN, b"null").unwrap();
    drop((client, pipe));
    let report = report_of(monitor, &data);
    let dumps = files(&data, "dmp");
    assert_eq!(dumps.len(), 1, "no dump: {report}");
    assert!(std::fs::metadata(&dumps[0]).unwrap().len() > 1000);
    assert!(report.contains("\nDump: "), "{report}");
}

/// An app that has ended by the time the monitor has its key isn't held, and nothing is dumped: its
/// id may be another program's by now. Here it always is: the pipe's other end is closed before the
/// monitor starts, and the id is that of a program that runs.
#[test]
fn the_monitor_dumps_no_program_once_the_app_has_ended() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let other = app();
    let pid = other.0.id();
    let key = loopback::new_key().unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    writer
        .write_all(loopback::key_line(&key).as_bytes())
        .unwrap();
    drop(writer);
    let mut monitor = monitor(&data, pid, Stdio::from(reader));
    // Within the time the monitor gives a connection still on its way when the app ends.
    let client = connect(&mut monitor, &key);
    // Its answer is the same whether the dump was written or not: what it left tells.
    ask_for_dump(&client, pid).unwrap();
    client.send_message(kind::CLEAN, b"null").unwrap();
    drop(client);
    let report = report_of(monitor, &data);
    let dumps = files(&data, "dmp");
    assert!(dumps.is_empty(), "another program was dumped: {report}");
    assert!(
        report.contains("\nNo snapshot: the app's process isn't held open"),
        "{report}"
    );
}

/// The monitor started for `app` with `data`, its key over the pipe (open while the app runs), and the
/// app's connection to it.
fn watching(data: &Path, app: u32) -> (Started, std::process::ChildStdin, Client) {
    let mut monitor = monitor(data, app, Stdio::piped());
    let key = loopback::new_key().unwrap();
    let mut pipe = monitor.0.stdin.take().unwrap();
    pipe.write_all(loopback::key_line(&key).as_bytes()).unwrap();
    let client = connect(&mut monitor, &key);
    (monitor, pipe, client)
}

/// A monitor ended as soon as its dump's file is there leaves no dump that isn't whole, and the next
/// one removes what an earlier one left unfinished: that, and nothing else.
#[test]
fn a_monitor_ended_while_it_writes_leaves_no_half_dump() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let crashes = data.join("crashes");
    let app = app();
    let pid = app.0.id();
    let (mut monitor, pipe, client) = watching(&data, pid);
    let asking = std::thread::spawn(move || ask_for_dump(&client, pid));
    let limit = Instant::now() + Duration::from_secs(60);
    while std::fs::read_dir(&crashes).unwrap().next().is_none() {
        assert!(Instant::now() < limit, "no dump was begun");
    }
    monitor.0.kill().unwrap();
    monitor.0.wait().unwrap();
    // Its answer never comes, or came just before the end.
    let _ = asking.join().unwrap();
    drop(pipe);
    // Ended a moment too late, it had written it whole.
    for dump in files(&data, "dmp") {
        let read = mcl_crash::analyze::analyze(&dump, &[]);
        assert!(read.is_ok(), "half a dump: {:?}", read.err());
    }

    // What a power cut leaves, and what isn't the monitor's to remove.
    const WHEN: &str = "2026-11-01_04-12-09";
    let ours = [
        format!("{WHEN}-crash.dmp.part"),
        format!("{WHEN}-exit.txt.part"),
    ];
    let others = [format!("{WHEN}-freeze.dmp"), "notes.part".to_owned()];
    for name in ours.iter().chain(&others) {
        std::fs::write(crashes.join(name), "x").unwrap();
    }
    let (_monitor, _pipe, _client) = watching(&data, pid);
    let left = files(&data, "part");
    assert_eq!(left, [crashes.join("notes.part")]);
    assert!(crashes.join(&others[0]).is_file(), "a dump was removed");
}

/// A monitor that panics says why in its log: its standard error goes nowhere.
#[test]
fn a_monitor_that_panics_says_so_in_its_log() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let mut monitor = Started(
        Command::new(env!("CARGO_BIN_EXE_mistercleaner"))
            .args([mcl_crash::MONITOR_ARG, "--data"])
            .arg(&data)
            .args(["--parent", &std::process::id().to_string()])
            .env("MCL_CRASH_TEST", "monitor-panic")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    );
    let limit = Instant::now() + Duration::from_secs(60);
    let ended = loop {
        if let Some(status) = monitor.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < limit, "the monitor didn't panic");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(!ended.success(), "{ended}");
    let log = std::fs::read_to_string(data.join("logs").join("monitor.log")).unwrap();
    let says = "the crash monitor panicked: crash test: the monitor panics on purpose at ";
    assert!(log.contains(says), "{log}");
}
