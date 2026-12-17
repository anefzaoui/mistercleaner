//! The monitor: a second Mister Cleaner process (`--crash-monitor`) that waits beside the app.
//! When the app crashes, panics or freezes, it asks; the monitor writes the minidump of every
//! thread from outside (a crashed process can't be trusted to do it), and hands the report window
//! an event. It also watches the app itself: an app that ended without closing normally leaves a
//! report, saved without a window (a shutdown can look the same).
//!
//! Adapted from Mister Download Manager's `crates/crash/src/monitor.rs` and the monitor's start in
//! its `crates/app/src/crashui.rs` (`monitor_main`, up to the report window).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use crate::MonitorArgs;
use crate::protocol::{Kind, Notes};
use crate::report::{self, Made};

/// What the monitor saw, for the report window.
#[derive(Debug)]
pub enum Event {
    /// A dump was written: a crash, a panic or a freeze (the notes say which).
    Dump {
        path: PathBuf,
        kind: Kind,
        notes: Notes,
    },
    /// A dump was asked for but couldn't be written.
    DumpFailed {
        kind: Kind,
        notes: Notes,
        error: String,
    },
    /// The window answers again after a freeze.
    Recovered,
    /// The socket couldn't be opened: the app can never connect, so stop waiting for it.
    ServeFailed(String),
    /// The app's connection is gone: `clean` when it closed normally.
    Gone { clean: bool, notes: Notes },
    /// The app's process is gone, and its connection didn't say how within [`PARENT_GRACE`]: it
    /// went before it ever connected.
    ParentGone,
}

/// The socket the app and its monitor meet on, unique per app process.
pub fn socket_path(app_pid: u32) -> PathBuf {
    std::env::temp_dir().join(format!("mcl-crash-{app_pid}.sock"))
}

/// The folder reports are kept in.
pub fn crashes_dir(data: &Path) -> PathBuf {
    data.join("crashes")
}

/// A new report's file stem: when, and what (`2026-11-01_04-12-09-freeze`).
pub fn stem(kind: Kind) -> String {
    format!(
        "{}-{}",
        chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"),
        kind.word()
    )
}

struct Handler {
    dir: PathBuf,
    notes: Mutex<Notes>,
    events: Mutex<Sender<Event>>,
    /// The app has said something: a connection gone before that was no app leaving.
    heard: AtomicBool,
}

impl Handler {
    fn send(&self, e: Event) {
        if let Ok(tx) = self.events.lock() {
            let _ = tx.send(e);
        }
    }

    fn notes(&self) -> Notes {
        self.notes.lock().map(|n| n.clone()).unwrap_or_default()
    }
}

impl minidumper::ServerHandler for Handler {
    fn create_minidump_file(&self) -> Result<(std::fs::File, PathBuf), std::io::Error> {
        std::fs::create_dir_all(&self.dir)?;
        let kind = self.notes().dump_kind();
        let path = self.dir.join(format!("{}.dmp", stem(kind)));
        let file = std::fs::File::create(&path)?;
        Ok((file, path))
    }

    fn on_minidump_created(
        &self,
        result: Result<minidumper::MinidumpBinary, minidumper::Error>,
    ) -> minidumper::LoopAction {
        let notes = self.notes();
        let kind = notes.dump_kind();
        if let Ok(mut n) = self.notes.lock() {
            n.dump_done();
        }
        match result {
            Ok(mut bin) => {
                use std::io::Write;
                let _ = bin.file.flush();
                tracing::info!(
                    "crash monitor: {} dump at {}",
                    kind.word(),
                    bin.path.display()
                );
                self.send(Event::Dump {
                    path: bin.path,
                    kind,
                    notes,
                });
            }
            Err(e) => {
                tracing::error!("crash monitor: the dump failed: {e:#}");
                self.send(Event::DumpFailed {
                    kind,
                    notes,
                    error: format!("{e:#}"),
                });
            }
        }
        // A frozen app lives on (it may recover); a crashed one disconnects by itself. The lines
        // it sent were this dump's: a later report reads the file again.
        if let Ok(mut n) = self.notes.lock() {
            n.panic = None;
            n.log.clear();
        }
        minidumper::LoopAction::Continue
    }

    fn on_message(&self, kind: u32, buffer: Vec<u8>) {
        self.heard.store(true, Ordering::Release);
        let recovered = kind == crate::protocol::kind::RECOVERED;
        if let Ok(mut n) = self.notes.lock() {
            n.take(kind, &buffer);
            if kind == crate::protocol::kind::LOG {
                tracing::info!(
                    "crash monitor: the app sent its last {} log lines",
                    n.log.len()
                );
            }
        }
        if recovered {
            self.send(Event::Recovered);
        }
    }

    fn on_client_disconnected(&self, num_clients: usize) -> minidumper::LoopAction {
        // A connection that went before saying anything is a try that didn't finish, not the
        // app leaving: the app's next try connects, and leaving here would leave it no one to
        // connect to. (An app that died before it said anything is seen gone by the watch on
        // its process.)
        if num_clients == 0 && !self.heard.load(Ordering::Acquire) {
            tracing::info!("crash monitor: a connection went before it said anything");
            return minidumper::LoopAction::Continue;
        }
        if num_clients == 0 {
            let notes = self.notes();
            self.send(Event::Gone {
                clean: notes.clean,
                notes,
            });
            minidumper::LoopAction::Exit
        } else {
            minidumper::LoopAction::Continue
        }
    }
}

/// Serve the app's socket until it disconnects, sending what happens to `events`. Blocks: run it
/// on a thread of its own. `parent`: the app's process. Where Windows has no Unix domain sockets
/// (Windows 7 and 8.x, Windows 10 before 1803) the app is served on 127.0.0.1 instead
/// (`loopback`), with the same messages.
pub fn serve(socket: &Path, data: &Path, parent: u32, events: Sender<Event>) -> Result<(), String> {
    let handler = Handler {
        dir: crashes_dir(data),
        notes: Mutex::new(Notes::default()),
        events: Mutex::new(events),
        heard: AtomicBool::new(false),
    };
    #[cfg(windows)]
    if crate::loopback::forced() {
        return crate::loopback::serve(socket, Some(parent), Box::new(handler));
    }
    #[cfg(not(windows))]
    let _ = parent;
    // A socket file left by an earlier run of the same pid would refuse the new one.
    let _ = std::fs::remove_file(socket);
    let mut server = match minidumper::Server::with_name(minidumper::SocketName::Path(socket)) {
        Ok(server) => server,
        #[cfg(windows)]
        Err(e) if crate::loopback::unsupported(&e) => {
            return crate::loopback::serve(socket, Some(parent), Box::new(handler));
        }
        Err(e) => return Err(e.to_string()),
    };
    let shutdown = AtomicBool::new(false);
    let result = server
        .run(Box::new(handler), &shutdown, None)
        .map_err(|e| e.to_string());
    let _ = std::fs::remove_file(socket);
    result
}

/// How long the monitor waits, once the app's process is gone, for its connection to say how it
/// ended (a connection closes a moment after its process). Past it the app went before it ever
/// connected, and the monitor leaves without a report.
pub const PARENT_GRACE: Duration = Duration::from_secs(8);

/// How the monitor's watch ended.
#[derive(Debug)]
pub enum Outcome {
    /// A dump was written (`dump`), or asked for and couldn't be (None): the report window's to
    /// make ([`report::make`]) and show. `events` brings what comes after it: the window
    /// answering again, the app leaving.
    Dump {
        dump: Option<PathBuf>,
        kind: Kind,
        notes: Box<Notes>,
        events: Receiver<Event>,
    },
    /// The app ended without closing normally, and without a crash being caught, after it said
    /// who it was: its report (kind Exit) is saved, with no window.
    Exited(Box<Made>),
    /// The app closed normally, or went before it ever connected: nothing to report.
    Closed,
    /// The monitor couldn't listen: the app can never connect.
    Failed(String),
}

/// The monitor's watch, as `--crash-monitor` runs it: serve the app's connection, watch the app's
/// process, and wait for what ends it. The app's process is watched through this process's
/// standard input, a pipe whose other end only the app holds ([`crate::client::Reporter::start`]
/// makes it): Windows closes it when the app's process ends, however it ends, so the monitor
/// learns it at once, with no call into Windows and nothing to poll.
pub fn watch(m: &MonitorArgs) -> Outcome {
    watch_with(m, std::io::stdin(), PARENT_GRACE)
}

/// [`watch`], with the app's end of the pipe read from `parent` and `grace` for
/// [`PARENT_GRACE`].
fn watch_with(m: &MonitorArgs, parent: impl Read + Send + 'static, grace: Duration) -> Outcome {
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let (socket, data, events, failed) =
            (m.socket.clone(), m.data.clone(), tx.clone(), tx.clone());
        let parent = m.parent;
        let spawned = std::thread::Builder::new()
            .name("crash monitor serve".into())
            .spawn(move || {
                if let Err(e) = serve(&socket, &data, parent, events) {
                    // The app can't connect: say so, rather than waiting beside it as a second
                    // process that can never report anything.
                    let _ = failed.send(Event::ServeFailed(e));
                }
            });
        if let Err(e) = spawned {
            return Outcome::Failed(format!("no thread to serve the app: {e}"));
        }
    }
    // An app that died before it connected never disconnects: leave once it is gone.
    let watching = std::thread::Builder::new()
        .name("crash monitor parent".into())
        .spawn(move || {
            wait_for_end(parent);
            std::thread::sleep(grace);
            let _ = tx.send(Event::ParentGone);
        });
    if let Err(e) = watching {
        tracing::warn!("crash monitor: the app's process isn't watched ({e})");
    }
    loop {
        match rx.recv() {
            Ok(Event::Dump { path, kind, notes }) => {
                tracing::warn!("crash monitor: {} report", kind.word());
                return Outcome::Dump {
                    dump: Some(path),
                    kind,
                    notes: Box::new(notes),
                    events: rx,
                };
            }
            Ok(Event::DumpFailed { kind, notes, error }) => {
                tracing::error!("crash monitor: no dump ({error})");
                return Outcome::Dump {
                    dump: None,
                    kind,
                    notes: Box::new(notes),
                    events: rx,
                };
            }
            Ok(Event::Gone { clean, notes }) => {
                if !clean && notes.session.is_some() {
                    let made = report::make(None, Kind::Exit, notes, &m.data, &[]);
                    tracing::warn!("Mister Cleaner ended unexpectedly: {}", made.path.display());
                    return Outcome::Exited(Box::new(made));
                }
                return Outcome::Closed;
            }
            Ok(Event::ParentGone) => {
                tracing::info!("crash monitor: the app went before it connected");
                return Outcome::Closed;
            }
            Ok(Event::Recovered) => {}
            Ok(Event::ServeFailed(e)) => {
                tracing::error!("crash monitor: {e}");
                return Outcome::Failed(e);
            }
            Err(_) => return Outcome::Closed,
        }
    }
}

/// Read `parent` until its other end is closed (an end of file, or an error other than an
/// interruption).
fn wait_for_end(mut parent: impl Read) {
    let mut buf = [0u8; 64];
    loop {
        match parent.read(&mut buf) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn connect(socket: &Path) -> minidumper::Client {
        let limit = Instant::now() + Duration::from_secs(10);
        loop {
            match minidumper::Client::with_name(minidumper::SocketName::Path(socket)) {
                Ok(c) => return c,
                Err(e) if Instant::now() > limit => panic!("the monitor never listened: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    /// A connection that goes before it says anything (a try caught halfway, the monitor still
    /// starting) doesn't end the monitor: the app's next connection is served, and its leaving
    /// is the one that ends it.
    #[test]
    fn a_connection_gone_before_it_said_anything_is_not_the_app_leaving() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("half.sock");
        let data = dir.path().to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let served = {
            let socket = socket.clone();
            std::thread::spawn(move || serve(&socket, &data, std::process::id(), tx))
        };
        // A connection that says nothing and goes; the monitor has seen it go once it answers
        // the next connection's ping.
        drop(connect(&socket));
        let app = connect(&socket);
        app.ping().expect("the monitor still answers");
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

    /// The app's end of the pipe, for a test: open until its sender is dropped.
    struct Pipe(std::sync::mpsc::Receiver<()>);

    impl Read for Pipe {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            // Blocks until the sender is dropped: the pipe's other end is closed then.
            let _ = self.0.recv();
            Ok(0)
        }
    }

    fn args(dir: &Path) -> MonitorArgs {
        MonitorArgs {
            socket: dir.join("watch.sock"),
            data: dir.join("data"),
            parent: std::process::id(),
        }
    }

    fn reports(data: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(crashes_dir(data))
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    }

    /// An app that said who it was and then went without its clean mark (ended from outside,
    /// or a crash nothing caught) leaves an Exit report, with no dump; one that closed normally
    /// leaves nothing.
    #[test]
    fn an_unexplained_exit_becomes_a_report_and_a_clean_one_does_not() {
        for clean in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let m = args(dir.path());
            // The app's process stays (its pipe open) all along: only its connection tells.
            let (_app_end, parent) = std::sync::mpsc::channel::<()>();
            let watching = {
                let m = m.clone();
                std::thread::spawn(move || watch_with(&m, Pipe(parent), Duration::from_secs(60)))
            };
            let app = connect(&m.socket);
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
            match watching.join().unwrap() {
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

    /// An app that went before it ever connected (its pipe closed, and no connection said
    /// anything within the grace): the monitor leaves, with no report.
    #[test]
    fn an_app_gone_before_it_connected_ends_the_watch_without_a_report() {
        let dir = tempfile::tempdir().unwrap();
        let m = args(dir.path());
        let (app_end, parent) = std::sync::mpsc::channel::<()>();
        let watching = {
            let m = m.clone();
            std::thread::spawn(move || watch_with(&m, Pipe(parent), Duration::from_millis(50)))
        };
        drop(app_end);
        assert!(matches!(watching.join().unwrap(), Outcome::Closed));
        assert!(reports(&m.data).is_empty());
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
}
