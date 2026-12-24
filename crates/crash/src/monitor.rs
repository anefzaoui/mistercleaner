//! The monitor: a second Mister Cleaner process (`--crash-monitor`) that waits beside the app.
//! When the app crashes, panics or freezes, it asks; the monitor writes the minidump of every
//! thread from outside (a crashed process can't be trusted to do it), and hands the report window
//! an event. It also watches the app itself: an app that ended without closing normally leaves a
//! report, saved without a window, unless the app said Windows was ending the session (logging
//! off or shutting down ends it the same way).
//!
//! Adapted from Mister Download Manager's `crates/crash/src/monitor.rs` and the monitor's start in
//! its `crates/app/src/crashui.rs` (`monitor_main`, up to the report window).

use std::io::{Read, Write};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use crate::MonitorArgs;
use crate::dumpfile::{self, ByHandle};
use crate::loopback::{self, Key, LoopAction, NoDump};
use crate::protocol::{Kind, Notes, Session, pipe};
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
    /// The monitor couldn't listen: the app can never connect, so stop waiting for it.
    ServeFailed(String),
    /// The app's connection is gone: `clean` when it closed normally.
    Gone { clean: bool, notes: Notes },
    /// A connection of the app's went before the monitor read a word from it: a try that didn't
    /// finish, unless the app's process turns out to be gone too.
    Unheard,
    /// The app's process is gone, and its connection didn't say how within [`PARENT_GRACE`].
    ParentGone,
}

pub use crate::report::{crashes_dir, stem};

struct Handler {
    dir: PathBuf,
    notes: Mutex<Notes>,
    events: Mutex<Sender<Event>>,
    /// The app has said something: a connection gone before that was no app leaving.
    heard: AtomicBool,
    /// Windows' calls for a dump's file.
    files: ByHandle,
    /// What the app says over its other way, the monitor's standard input ([`watch`]).
    said: Option<Arc<Said>>,
}

/// What the app said over the monitor's standard input after its key ([`pipe`]), and whether that has
/// closed: the app is gone, and says no more.
#[derive(Default)]
struct Said {
    now: Mutex<Words>,
    changed: Condvar,
}

#[derive(Clone, Copy, Default)]
struct Words {
    /// Windows is ending the session (`true`), or called it off; None: nothing was said of it.
    ending: Option<bool>,
    gone: bool,
}

/// How long a connection that went without a clean mark waits for the pipe's end, which comes with
/// it when the app has ended.
const PIPE_WITHIN: Duration = Duration::from_secs(5);

impl Said {
    fn words(&self) -> MutexGuard<'_, Words> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hear `parent` until it closes.
    fn hear(&self, parent: impl Read) {
        read_until_end(parent, |bytes| {
            for b in bytes {
                match *b {
                    pipe::ENDING => self.words().ending = Some(true),
                    pipe::GOES_ON => self.words().ending = Some(false),
                    _ => {}
                }
            }
        });
        self.words().gone = true;
        self.changed.notify_all();
    }

    /// Whether the app left as Windows ended the session. `told`: it said so over its connection.
    /// The pipe's last word is the newer one, once it has closed: a word goes there first, and none
    /// is lost there.
    fn session_ended(&self, told: bool) -> bool {
        let (words, _) = self
            .changed
            .wait_timeout_while(self.words(), PIPE_WITHIN, |w| !w.gone)
            .unwrap_or_else(|e| e.into_inner());
        words.ending.unwrap_or(told)
    }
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

impl loopback::Handler for Handler {
    /// A new file, never one already there, in the crashes folder the monitor holds, under a name no
    /// one takes for a dump's until it is whole ([`dumpfile::stage`]).
    fn create_minidump_file(&self) -> std::io::Result<(std::fs::File, PathBuf)> {
        let kind = self.notes().dump_kind();
        dumpfile::stage(&self.dir, &stem(kind), self.files)
    }

    fn on_minidump_created(&self, result: Result<(std::fs::File, PathBuf), NoDump>) -> LoopAction {
        let mut notes = self.notes();
        let kind = notes.dump_kind();
        if let Ok(mut n) = self.notes.lock() {
            n.dump_done();
            n.exception_lost = None;
        }
        // Written whole: now it gets its `.dmp` name.
        let placed = result.and_then(|(file, staged)| {
            dumpfile::place(file, &staged, self.files).map_err(|e| {
                tracing::warn!("crash monitor: the dump wasn't put in place: {e}");
                format!("the dump couldn't be put in place: {}", loopback::told(&e)).into()
            })
        });
        match placed {
            Ok(path) => {
                tracing::info!("crash monitor: {} dump at {}", kind.word(), path.display());
                self.send(Event::Dump { path, kind, notes });
            }
            Err(error) => {
                tracing::error!("crash monitor: the dump failed: {error}");
                let said = error.to_string();
                notes.no_dump = Some(error.why);
                notes.no_dump_details = error.details;
                self.send(Event::DumpFailed {
                    kind,
                    notes,
                    error: said,
                });
            }
        }
        // A frozen app lives on (it may recover); a crashed one disconnects by itself. The lines
        // it sent were this dump's: a later report reads the file again.
        if let Ok(mut n) = self.notes.lock() {
            n.panic = None;
            n.log.clear();
        }
        LoopAction::Continue
    }

    fn on_exception_unreadable(&self, thread: u32) {
        if let Ok(mut n) = self.notes.lock() {
            n.exception_lost = Some(thread);
        }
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

    fn on_client_disconnected(&self, num_clients: usize) -> LoopAction {
        // A connection that went before saying anything is a try that didn't finish, not the
        // app leaving: the app's next try connects, and leaving here would leave it no one to
        // connect to. (An app that died before it said anything is seen gone by the watch on
        // its process: [`Event::Unheard`], then [`Event::ParentGone`].)
        if num_clients == 0 && !self.heard.load(Ordering::Acquire) {
            tracing::info!("crash monitor: a connection went before it said anything");
            self.send(Event::Unheard);
            return LoopAction::Continue;
        }
        if num_clients == 0 {
            let mut notes = self.notes();
            if !notes.clean
                && let Some(said) = &self.said
            {
                notes.ending = said.session_ended(notes.ending);
            }
            self.send(Event::Gone {
                clean: notes.clean,
                notes,
            });
            LoopAction::Exit
        } else {
            LoopAction::Continue
        }
    }
}

/// Serve the app holding `key` on 127.0.0.1 until it disconnects, sending what happens to
/// `events`; `ready` tells the app the port (the monitor's standard output). Blocks: run it on a
/// thread of its own. `parent`: the app's process, the only one whose dump is written, and `app`
/// that process held open ([`watch`]'s `hold`); with None no dump is written. `files`: [`watch`]'s.
pub fn serve(
    key: Key,
    data: &Path,
    parent: u32,
    app: Option<OwnedHandle>,
    files: ByHandle,
    events: Sender<Event>,
    ready: impl FnOnce(u16) -> std::io::Result<()>,
) -> Result<(), String> {
    serve_hearing(key, data, parent, app, files, events, None, ready)
}

/// [`serve`], with what the app says over the monitor's standard input.
#[allow(clippy::too_many_arguments)]
fn serve_hearing(
    key: Key,
    data: &Path,
    parent: u32,
    app: Option<OwnedHandle>,
    files: ByHandle,
    events: Sender<Event>,
    said: Option<Arc<Said>>,
    ready: impl FnOnce(u16) -> std::io::Result<()>,
) -> Result<(), String> {
    let handler = Handler {
        dir: crashes_dir(data),
        notes: Mutex::new(Notes::default()),
        events: Mutex::new(events),
        heard: AtomicBool::new(false),
        files,
        said,
    };
    loopback::serve(key, parent, app, Box::new(handler), ready)
}

/// How long the monitor waits, once the app's process is gone, for its connection to say how it
/// ended (a connection closes a moment after its process). Past it the app went before it said
/// anything, and leaves a report.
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
    /// The app ended without closing normally, and without a crash being caught, also in its first
    /// moments, before it connected: its report (kind Exit) is saved, with no window.
    Exited(Box<Made>),
    /// The app closed normally, or went before it gave its key: nothing to report.
    Closed,
    /// The monitor couldn't listen, or has no folder to write in: the app can never connect.
    Failed(String),
}

/// The monitor's watch, as `--crash-monitor` runs it: take the app's key, serve the app's
/// connection, watch the app's process, and wait for what ends it. The app's process is watched
/// through this process's standard input, a pipe whose other end only the app holds
/// ([`crate::client::Reporter::start`] makes it): the key comes over it first, and Windows closes
/// it when the app's process ends, however it ends, so the monitor learns it at once, with no
/// call into Windows and nothing to poll. Until then the app says there when Windows ends the session
/// ([`pipe`]), once it knows the port. The port goes back over the standard output.
///
/// `hold` opens the app's process, given its id, with the right to read its memory, and only when it
/// really is the app's (the app's Windows layer: it needs a call into Windows). It is called once,
/// as soon as the key is read and before anything else reads the pipe: the pipe is then empty, and
/// `hold` can ask whether the app still has its end of it open. The process is held for the whole
/// watch: every try of every dump is then of that process, whatever becomes of its id. When it
/// can't be held, dumps are refused, and reports are made without one. `files`: the app's calls into
/// Windows for a dump's file. `about`: what this program can say of the app, for the report of one
/// that ended before it said it.
pub fn watch(
    m: &MonitorArgs,
    hold: impl FnOnce(u32) -> std::io::Result<OwnedHandle>,
    files: ByHandle,
    about: impl FnOnce() -> Session,
) -> Outcome {
    watch_with(
        m,
        hold,
        files,
        std::io::stdin(),
        std::io::stdout(),
        PARENT_GRACE,
        about,
    )
}

/// [`watch`], with the app's end of the pipe read from `parent`, the port told to `app`, and
/// `grace` for [`PARENT_GRACE`].
fn watch_with(
    m: &MonitorArgs,
    hold: impl FnOnce(u32) -> std::io::Result<OwnedHandle>,
    files: ByHandle,
    mut parent: impl Read + Send + 'static,
    mut app: impl Write + Send + 'static,
    grace: Duration,
    about: impl FnOnce() -> Session,
) -> Outcome {
    // Where the reports go, held from now on: with nowhere to write there is nothing to watch for.
    match crate::place::made(&crashes_dir(&m.data)) {
        Ok(dir) => dumpfile::sweep(&dir),
        Err(e) => return Outcome::Failed(format!("the crashes folder can't be used: {e}")),
    }
    // Then the key: an app gone before it gave it had no crash to report.
    let key = match loopback::read_key_line(&mut parent) {
        Ok(key) => key,
        Err(e) => {
            tracing::info!("crash monitor: no key from the app ({e})");
            return Outcome::Closed;
        }
    };
    let held = hold(m.parent)
        .inspect_err(|e| tracing::error!("crash monitor: no dumps, the app isn't held ({e})"))
        .ok();
    let (tx, rx) = std::sync::mpsc::channel();
    let said = Arc::new(Said::default());
    {
        let hears = Some(Arc::clone(&said));
        let (data, events, failed) = (m.data.clone(), tx.clone(), tx.clone());
        let parent = m.parent;
        let ready = move |port: u16| {
            let told = app
                .write_all(loopback::port_line(port).as_bytes())
                .and_then(|()| app.flush());
            // Its end of the pipe is closed: it is gone, which the watch on its process tells. (One
            // that still runs and can't read the port ends this monitor itself.)
            if let Err(e) = told {
                tracing::warn!("crash monitor: the app wasn't told the port ({e})");
            }
            Ok(())
        };
        let spawned = std::thread::Builder::new()
            .name("crash monitor serve".into())
            .spawn(move || {
                if let Err(e) = serve_hearing(key, &data, parent, held, files, events, hears, ready)
                {
                    // The app can't connect: say so, rather than waiting beside it as a second
                    // process that can never report anything.
                    let _ = failed.send(Event::ServeFailed(e));
                }
            });
        if let Err(e) = spawned {
            return Outcome::Failed(format!("no thread to serve the app: {e}"));
        }
    }
    // An app that died before it connected never disconnects: its end is seen here.
    let watching = std::thread::Builder::new()
        .name("crash monitor parent".into())
        .spawn(move || {
            said.hear(parent);
            std::thread::sleep(grace);
            // One that said Windows ends the session left for that, heard over its connection or not.
            let _ = tx.send(if said.words().ending == Some(true) {
                let notes = Notes {
                    ending: true,
                    ..Default::default()
                };
                Event::Gone {
                    clean: false,
                    notes,
                }
            } else {
                Event::ParentGone
            });
        });
    if let Err(e) = watching {
        tracing::warn!("crash monitor: the app's process isn't watched ({e})");
    }
    until_over(m, rx, about)
}

/// What the watch comes to, from its events in the order they came. `about` as [`watch`]'s.
fn until_over(m: &MonitorArgs, rx: Receiver<Event>, about: impl FnOnce() -> Session) -> Outcome {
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
                if !clean && notes.ending {
                    tracing::info!("crash monitor: the app left as Windows ended the session");
                    return Outcome::Closed;
                }
                if !clean && notes.session.is_some() {
                    let made = report::make(None, Kind::Exit, notes, &m.data, &[]);
                    tracing::warn!("Mister Cleaner ended unexpectedly: {}", made.path.display());
                    return Outcome::Exited(Box::new(made));
                }
                return Outcome::Closed;
            }
            // It ended before it connected, or right after: Windows may drop what a process that ends
            // has sent and the other side hasn't read yet. Neither is a normal end: an app that closes
            // before it connected ends this monitor itself ([`crate::client::Reporter::clean`]).
            Ok(Event::ParentGone) => {
                let notes = Notes {
                    session: Some(about()),
                    ..Default::default()
                };
                let made = report::make(None, Kind::Exit, notes, &m.data, &[]);
                tracing::warn!(
                    "Mister Cleaner ended before a word from it was read: {}",
                    made.path.display()
                );
                return Outcome::Exited(Box::new(made));
            }
            Ok(Event::Unheard | Event::Recovered) => {}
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
pub(crate) fn wait_for_end(parent: impl Read) {
    read_until_end(parent, |_| {});
}

/// [`wait_for_end`], what comes before it going to `heard`.
fn read_until_end(mut parent: impl Read, mut heard: impl FnMut(&[u8])) {
    let mut buf = [0u8; 64];
    loop {
        match parent.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => heard(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests;
