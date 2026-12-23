//! The log Mister Cleaner keeps in release builds too: `<data>/logs/mcl.log`, rolled over at a
//! size into `mcl.1.log` … `mcl.3.log` (the crash monitor will keep `monitor.log` the same way).
//! Each line is handed to the log's own thread, which writes it at once. A report takes the last
//! lines of MCL's: [`flush`] first, so the file has them all, or, when the disk didn't let them
//! through in time, the last lines the app kept in memory ([`recent`], sent with a panic or a
//! freeze).
//!
//! The thread that logs never writes the file itself, nor waits for it: while Windows held every
//! write on C: for a shadow copy, or a disk didn't answer for seconds, a line logged on the
//! window's thread kept the window from answering until the write was let go. The lines wait in
//! a queue of [`QUEUE`] at most; a line logged while it is full (the disk stuck that long) is
//! dropped instead, counted, and the count is written in the file once the disk answers.
//!
//! **Nothing Mister Cleaner cleans is logged by name.** A cleaner handles what people keep
//! private (browser history, cookies, recent documents, registry lists), and the log goes into
//! crash reports. Log counts, sizes and categories ("Edge cache: 312 files, 48 MB"), never the
//! paths, file names, URLs or registry values of the items found or cleaned. As a second line,
//! every line is scrubbed as it is logged ([`Homes`]): this account's home folder shows as `~`,
//! in its long or short (8.3) form and by its real path (links resolved: a moved profile), and
//! another account's folder name as `<user>`, in the file and in memory alike.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

mod scrub;
pub use scrub::{Homes, OTHER};

/// A log file grows to this, then rolls over.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Rolled-over files kept (`mcl.1.log` newest).
pub const KEEP: usize = 3;
/// Lines waiting for the log's thread at most; a line logged while this many wait is dropped.
pub const QUEUE: usize = 10_000;
/// A piece of a line waits for its end up to this size; past it, it is written as a line of its
/// own (a writer that never ends its line doesn't fill the memory).
pub const PIECE: usize = 64 * 1024;
/// The last lines kept in memory, for a report made while the disk holds the file's.
pub const RECENT: usize = 150;

/// The variable that overrides the log's filter, as an `EnvFilter` (`MCL_LOG=debug`).
pub const FILTER_VAR: &str = "MCL_LOG";

/// What is logged when [`FILTER_VAR`] isn't set (or doesn't parse): Mister Cleaner's own crates
/// at `info`, everything else (egui, winit, the GL drivers' wrappers) at `warn`.
pub const DEFAULT_FILTER: &str = "warn,mcl=info,mcl_app=info,mistercleaner=info,mcl_crash=info";

/// The log of a data folder.
pub fn dir(data: &Path) -> PathBuf {
    data.join("logs")
}

/// The app's log; the monitor's is "monitor".
pub const APP: &str = "mcl";
pub const MONITOR: &str = "monitor";

fn current(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.log"))
}

fn rolled(dir: &Path, name: &str, n: usize) -> PathBuf {
    dir.join(format!("{name}.{n}.log"))
}

/// What the log's thread is handed.
enum Msg {
    /// A line, logged after `dropped` lines that found the queue full.
    Line { dropped: u64, line: Vec<u8> },
    /// Only a count of dropped lines (a flush with no line after them).
    Dropped(u64),
}

/// The writer behind the log: hands each line to the log's thread, which appends it to
/// `mcl.log`, rolling it over past [`MAX_BYTES`]. Writing never waits for the disk.
#[derive(Clone)]
pub struct Rolling {
    shared: Arc<Shared>,
}

struct Shared {
    /// Held by a thread that logs only while it hands its line over (never across the disk):
    /// the queue's order is the order the lines were logged in, and `queued` counts it exactly.
    hand: Mutex<Hand>,
    done: Arc<Done>,
    /// The account folders hidden in every line.
    homes: Homes,
}

thread_local! {
    /// This thread holds a log's [`Shared::hand`].
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// [`Shared::hand`], held; the thread is marked as [`INSIDE`] until it is dropped.
struct Held<'a>(MutexGuard<'a, Hand>);

impl std::ops::Deref for Held<'_> {
    type Target = Hand;
    fn deref(&self) -> &Hand {
        &self.0
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Hand {
        &mut self.0
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        INSIDE.set(false);
    }
}

struct Hand {
    tx: mpsc::SyncSender<Msg>,
    /// Messages handed over so far.
    queued: u64,
    /// Lines dropped since the last one handed over.
    dropped: u64,
    /// The last [`RECENT`] lines logged, written or not.
    recent: VecDeque<String>,
    /// The start of a line written in pieces: it is handed over once it ends, so the line is
    /// scrubbed whole (a path is never split between two pieces).
    partial: Vec<u8>,
}

/// How many messages the log's thread is done with (written, or failed to be).
#[derive(Default)]
struct Done {
    count: Mutex<u64>,
    changed: Condvar,
}

impl Done {
    fn one_more(&self) {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.changed.notify_all();
    }

    /// Wait, until `deadline`, for `target` messages done.
    fn wait_for(&self, target: u64, deadline: Instant) -> bool {
        let mut count = self.count.lock().unwrap_or_else(|e| e.into_inner());
        while *count < target {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            count = self
                .changed
                .wait_timeout(count, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }
}

struct Inner {
    dir: PathBuf,
    name: &'static str,
    /// The open log file (another writer in a test).
    file: Option<Box<dyn Write + Send>>,
    size: u64,
}

impl Rolling {
    /// The log `<dir>/<name>.log` ([`APP`] or [`MONITOR`]), its lines scrubbed of the account
    /// folders of this process's account ([`Homes::of_this_account`]).
    pub fn new(dir: PathBuf, name: &'static str) -> io::Result<Rolling> {
        Rolling::with_homes(dir, name, Homes::of_this_account())
    }

    /// The same, hiding `homes` instead.
    fn with_homes(dir: PathBuf, name: &'static str, homes: Homes) -> io::Result<Rolling> {
        fs::create_dir_all(&dir)?;
        let path = current(&dir, name);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Rolling::over(
            Inner {
                dir,
                name,
                file: Some(Box::new(file)),
                size,
            },
            QUEUE,
            homes,
        )
    }

    /// The log's thread, writing into `inner`, with up to `queue` lines waiting for it.
    fn over(mut inner: Inner, queue: usize, homes: Homes) -> io::Result<Rolling> {
        let name = inner.name;
        let (tx, rx) = mpsc::sync_channel(queue);
        let done = Arc::new(Done::default());
        let thread_done = done.clone();
        std::thread::Builder::new()
            .name(format!("{name} log"))
            .spawn(move || {
                // Ends once every `Rolling` is gone.
                while let Ok(msg) = rx.recv() {
                    match msg {
                        Msg::Line { dropped, line } => {
                            inner.dropped(dropped);
                            inner.append(&line);
                        }
                        Msg::Dropped(n) => inner.dropped(n),
                    }
                    if let Some(f) = inner.file.as_mut() {
                        let _ = f.flush();
                    }
                    thread_done.one_more();
                }
            })?;
        Ok(Rolling {
            shared: Arc::new(Shared {
                hand: Mutex::new(Hand {
                    tx,
                    queued: 0,
                    dropped: 0,
                    recent: VecDeque::with_capacity(RECENT),
                    partial: Vec::new(),
                }),
                done,
                homes,
            }),
        })
    }

    /// None when this thread is inside the log already: a panic in there runs the panic hook,
    /// which logs too, and would wait for its own thread for ever.
    fn enter(&self) -> Option<Held<'_>> {
        if INSIDE.get() {
            return None;
        }
        let hand = self.shared.hand.lock().unwrap_or_else(|e| e.into_inner());
        INSIDE.set(true);
        Some(Held(hand))
    }

    #[cfg(test)]
    fn hand(&self) -> Held<'_> {
        self.enter().expect("the test isn't inside the log")
    }

    /// Wait, up to `within`, until every line handed over so far is written (and the count of
    /// those dropped). False when it wasn't (the disk held, the log's thread gone, or this thread
    /// inside the log already).
    pub fn flush_within(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        loop {
            if Instant::now() >= deadline {
                return false;
            }
            let (target, count_waits) = {
                let Some(mut h) = self.enter() else {
                    return false;
                };
                // A piece with no end yet is written as it is: nothing logged is held back.
                if !h.partial.is_empty() {
                    let piece = std::mem::take(&mut h.partial);
                    let _ = self.hand_over(&mut h, piece);
                }
                if h.dropped > 0 && h.tx.try_send(Msg::Dropped(h.dropped)).is_ok() {
                    h.queued += 1;
                    h.dropped = 0;
                }
                (h.queued, h.dropped > 0)
            };
            if !self.shared.done.wait_for(target, deadline) {
                return false;
            }
            // The queue was still full for the count: there's room now.
            if !count_waits {
                return true;
            }
            // The dropped count is still waiting for room: don't spin on a full queue.
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The last [`RECENT`] lines logged, oldest first, whether the disk took them or not (none for a
    /// thread inside the log already).
    pub fn recent(&self) -> Vec<String> {
        self.enter()
            .map(|h| h.recent.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Scrub `lines` ([`Homes::scrub`]), keep them among the recent ones, and hand them to the
    /// log's thread, or count them dropped when its queue is full.
    fn hand_over(&self, h: &mut Hand, lines: Vec<u8>) -> io::Result<()> {
        let homes = &self.shared.homes;
        let line = if homes.is_empty() {
            lines
        } else {
            homes.scrub(&String::from_utf8_lossy(&lines)).into_bytes()
        };
        h.remember(&line);
        let dropped = h.dropped;
        match h.tx.try_send(Msg::Line { dropped, line }) {
            Ok(()) => {
                h.queued += 1;
                h.dropped = 0;
            }
            // The disk hasn't taken the last QUEUE lines: this one waits for none of them.
            Err(TrySendError::Full(_)) => h.dropped += 1,
            Err(TrySendError::Disconnected(_)) => {
                return Err(io::Error::other("the log's thread is gone"));
            }
        }
        Ok(())
    }
}

impl Hand {
    /// Keep the lines of `buf` among the recent ones (whole lines, or a piece a flush wrote).
    fn remember(&mut self, buf: &[u8]) {
        for line in String::from_utf8_lossy(buf).lines() {
            if self.recent.len() == RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back(line.to_owned());
        }
    }
}

impl Inner {
    fn roll(&mut self) {
        self.file = None;
        let (dir, name) = (&self.dir, self.name);
        for n in (1..KEEP).rev() {
            let _ = fs::rename(rolled(dir, name, n), rolled(dir, name, n + 1));
        }
        let _ = fs::rename(current(dir, name), rolled(dir, name, 1));
        self.file = self.open();
        self.size = 0;
    }

    /// The current file, to write the next lines to, or None if the disk didn't take it.
    fn open(&self) -> Option<Box<dyn Write + Send>> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(current(&self.dir, self.name))
            .ok()
            .map(|f| Box::new(f) as Box<dyn Write + Send>)
    }

    fn append(&mut self, line: &[u8]) {
        if self.size + line.len() as u64 > MAX_BYTES {
            self.roll();
        }
        // A roll whose open failed (the disk full, a read-only folder) is tried again with each
        // line, not given up on for the rest of the process.
        if self.file.is_none() {
            self.file = self.open();
        }
        if let Some(f) = self.file.as_mut()
            && f.write_all(line).is_ok()
        {
            self.size += line.len() as u64;
        }
    }

    /// Say in the file that `n` lines were dropped (the queue was full), as the log's own lines
    /// read (time, level, thread, target).
    fn dropped(&mut self, n: u64) {
        if n == 0 {
            return;
        }
        let lines = if n == 1 {
            "1 log line was dropped".to_owned()
        } else {
            format!("{n} log lines were dropped")
        };
        let line = format!(
            "{}  WARN {} log mcl_crash::logs: {lines} while the disk didn't answer\n",
            chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ"),
            self.name,
        );
        self.append(line.as_bytes());
    }
}

impl Write for Rolling {
    /// Hands the lines `buf` ends over, scrubbed of account folders; a piece of a line waits for
    /// the rest of it (up to [`PIECE`]). tracing's formatter writes an event at once, so a line
    /// is handed over with its own write, and a line dropped is a whole one.
    ///
    /// A `write!` whose formatting panics half way leaves the pieces it wrote waiting: they start
    /// the next line, or a flush writes them. tracing formats an event before it writes it, so
    /// its lines are never cut that way.
    ///
    /// A line from inside the log itself (a panic's, in there) is left out.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(mut h) = self.enter() else {
            return Ok(buf.len());
        };
        h.partial.extend_from_slice(buf);
        if let Some(end) = h.partial.iter().rposition(|&b| b == b'\n') {
            let lines: Vec<u8> = h.partial.drain(..=end).collect();
            self.hand_over(&mut h, lines)?;
        } else if h.partial.len() >= PIECE {
            let piece = std::mem::take(&mut h.partial);
            self.hand_over(&mut h, piece)?;
        }
        Ok(buf.len())
    }

    /// Waits, a while at most, for the log's thread to have written everything (tests).
    fn flush(&mut self) -> io::Result<()> {
        if self.flush_within(Duration::from_secs(5)) {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the log wasn't written in time",
            ))
        }
    }
}

/// The log [`init`] started in this process.
static LOG: std::sync::OnceLock<Rolling> = std::sync::OnceLock::new();

/// Wait, up to `within`, until every line logged so far is in the file: before a report reads
/// the log's end, and as MCL ends (lines still on their way would be lost with the process).
/// True when they are, or when there is no log.
pub fn flush(within: Duration) -> bool {
    LOG.get().is_none_or(|log| log.flush_within(within))
}

/// The last [`RECENT`] lines this process logged, from memory: a report's log while the disk
/// holds the file's (none before [`init`]).
pub fn recent() -> Vec<String> {
    LOG.get().map(Rolling::recent).unwrap_or_default()
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Rolling {
    type Writer = Rolling;
    fn make_writer(&'a self) -> Rolling {
        self.clone()
    }
}

/// The filter a log starts with: `var` ([`FILTER_VAR`]'s value) when it parses, else
/// [`DEFAULT_FILTER`].
fn filter(var: Option<&str>) -> tracing_subscriber::EnvFilter {
    use tracing_subscriber::EnvFilter;
    var.and_then(|f| EnvFilter::try_new(f).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT_FILTER))
}

/// Start logging into `<data>/logs/<name>.log` ([`APP`], or [`MONITOR`] in the crash monitor),
/// filtered by [`DEFAULT_FILTER`] unless `MCL_LOG` overrides it with an `EnvFilter` (e.g.
/// `MCL_LOG=debug`). Returns false when the folder can't be written (MCL runs on without a
/// log) or a log was already started in this process.
pub fn init(data: &Path, name: &'static str) -> bool {
    init_in(dir(data), name)
}

/// [`init`] for the crash monitor: its log's folder is taken first as the data folder is, and held
/// until the monitor ends (`place.rs`). False when it can't be: the monitor runs on without a log.
pub fn init_monitor(data: &Path) -> bool {
    crate::place::made(&dir(data)).is_ok_and(|dir| init_in(dir, MONITOR))
}

/// [`init`] in the log folder `dir`.
fn init_in(dir: PathBuf, name: &'static str) -> bool {
    let Ok(writer) = Rolling::new(dir, name) else {
        return false;
    };
    let _ = LOG.set(writer.clone());
    let filter = filter(std::env::var(FILTER_VAR).ok().as_deref());
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .with_thread_names(true)
        .with_env_filter(filter)
        .try_init()
        .is_ok()
}

/// The last `n` lines of the log (across the roll-over: the end of `mcl.1.log` when `mcl.log`
/// is short). Its folder is the one the monitor holds, and a link in a log's place isn't followed:
/// the lines go into a report.
pub fn tail(data: &Path, n: usize) -> Vec<String> {
    let dir = match crate::place::taken(&dir(data)) {
        Ok(dir) => dir,
        Err(e) => {
            tracing::warn!("crash report: the log isn't read: {e}");
            return Vec::new();
        }
    };
    let mut lines: Vec<String> = Vec::new();
    for path in [current(&dir, APP), rolled(&dir, APP, 1)] {
        let Ok(text) = crate::place::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&text);
        let mut these: Vec<String> = text.lines().map(str::to_owned).collect();
        these.append(&mut lines);
        lines = these;
        if lines.len() >= n {
            break;
        }
    }
    let skip = lines.len().saturating_sub(n);
    lines.split_off(skip)
}

/// A report's log: the file's last `n` lines, or the last lines the app had in memory
/// (`recent`, sent with its panic or freeze) when the file doesn't have the newest of them yet
/// (the disk held them past the app's flush). The file's are taken when it has caught up: it
/// may hold lines logged since.
pub fn tail_or_recent(data: &Path, n: usize, recent: &[String]) -> Vec<String> {
    let file = tail(data, n);
    match recent.last() {
        Some(newest) if !file.contains(newest) => recent[recent.len().saturating_sub(n)..].to_vec(),
        _ => file,
    }
}

#[cfg(test)]
mod tests;
