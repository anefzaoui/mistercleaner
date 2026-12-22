//! The built program as its own crash monitor (`mistercleaner --crash-monitor`), started and spoken
//! to as the app does: what `monitor_main` puts together (the hold on its folders, the hold on the
//! app's process) is checked where it runs, beside the tests of each part. No window: the monitor
//! has none, and the program standing for the app is a console one started without its console.
#![cfg(windows)]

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

/// What the crashes folder of `data` has with the extension `ext`.
fn files(data: &Path, ext: &str) -> Vec<PathBuf> {
    std::fs::read_dir(data.join("crashes"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == ext))
        .collect()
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
    let mut monitor = Started(
        Command::new(env!("CARGO_BIN_EXE_mistercleaner"))
            .args([mcl_crash::MONITOR_ARG, "--data"])
            .arg(&data)
            .args(["--parent", &pid.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap(),
    );
    // The key over its standard input, whose other end stays open as long as the app runs; the port
    // back over its standard output.
    let key = loopback::new_key().unwrap();
    let mut pipe = monitor.0.stdin.take().unwrap();
    pipe.write_all(loopback::key_line(&key).as_bytes()).unwrap();
    let mut out = monitor.0.stdout.take().unwrap();
    let (told, port) = mpsc::channel();
    std::thread::spawn(move || told.send(loopback::read_port_line(&mut out)));
    let port = port
        .recv_timeout(Duration::from_secs(60))
        .expect("the monitor never said its port")
        .unwrap();
    let client = Client::connect(port, &key).unwrap();

    for name in ["crashes", "logs"] {
        let moved = std::fs::rename(data.join(name), data.join("moved"));
        assert!(moved.is_err(), "{name} was moved away");
        assert!(data.join(name).is_dir(), "{name} isn't there");
    }

    client
        .request_dump(&mcl_crash::crash_handler::CrashContext {
            exception_pointers: std::ptr::null(),
            process_id: pid,
            thread_id: 0,
            exception_code: 0,
        })
        .unwrap();
    client.send_message(kind::CLEAN, b"null").unwrap();
    drop((client, pipe));
    // It leaves by itself once its report is written.
    let limit = Instant::now() + Duration::from_secs(60);
    let ended = loop {
        if let Some(status) = monitor.0.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < limit, "the monitor stays");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(ended.success(), "{ended}");

    let reports = files(&data, "txt");
    assert_eq!(reports.len(), 1, "{reports:?}");
    let report = std::fs::read_to_string(&reports[0]).unwrap();
    let dumps = files(&data, "dmp");
    assert_eq!(dumps.len(), 1, "no dump: {report}");
    assert!(std::fs::metadata(&dumps[0]).unwrap().len() > 1000);
    assert!(report.contains("\nDump: "), "{report}");
}
