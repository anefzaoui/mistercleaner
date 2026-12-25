//! The app and its monitor over a TCP connection on 127.0.0.1, each proving itself to the other
//! with a key only the two of them hold.
//!
//! - **The key:** 32 random bytes the app makes and hands its monitor over the monitor's standard
//!   input, a pipe whose other end only the app holds ([`key_line`], [`read_key_line`]). It is
//!   never written to a file, a command line or the connection.
//! - **Where:** the monitor listens on 127.0.0.1 (never another address: nothing outside the
//!   computer can reach it, and Windows' firewall never asks) on a port the system picks, and
//!   tells the app which over its standard output, the other pipe only the two hold
//!   ([`port_line`], [`read_port_line`]). Nothing is read from a file anyone could put in place.
//! - **Who:** each connection starts with a challenge both ways ([`hello`]): the monitor answers
//!   the app's random challenge with an HMAC-SHA256 of it under the key before the app says
//!   anything, and the app answers the monitor's the same way before the monitor hears a
//!   message. A program that isn't the monitor can't make the app talk to it; one that isn't the
//!   app (any program can connect to 127.0.0.1, an unelevated one beside an elevated monitor
//!   too) is closed unheard, and the key never crosses the connection.
//! - **What:** a dump is written only of the app the monitor watches (`--parent`), and never of
//!   the monitor's own process (writing a dump stops every other thread of the process it dumps):
//!   a request naming another process is answered, and nothing is opened or written.
//! - **How much:** a few connections at a time may be proving themselves ([`MAX_PENDING`]; more
//!   are closed at once), each within [`HELLO_WITHIN`]; a message is at most [`MAX_MESSAGE`],
//!   checked before anything is allocated for it; the app waits for an answer at most
//!   [`PING_WITHIN`], [`DUMP_WITHIN`] for a dump, or [`AT_SESSION_END`] when Windows ends the
//!   session.
//!
//! This is the only way the two meet, on every Windows from 7 on. (Mister Download Manager, which
//! this is adapted from, uses minidumper's Unix domain socket where Windows has one; a socket's
//! client can't be told from another program of the same account, and a socket path can be too
//! long to open.) Adapted from Mister Download Manager's `crates/crash/src/loopback.rs` (its
//! #2649).
//!
//! The messages after the hello are minidumper's (a kind and a length, then the body; the answer to a
//! ping or a dump has its number for its length, and no body; a dump
//! request is the crashed thread's `EXCEPTION_POINTERS` address, process, thread and exception
//! code, then the dump's number, and the monitor writes the dump with minidump-writer as minidumper's server does). A
//! connection that asked for a dump stays open, as the app may live on after it (a freeze).
//!
//! The app runs on while its dump is written: a dump that failed because it loaded or unloaded a
//! DLL meanwhile is tried again, a few times at most (`DUMP_TRIES`), as long as its connection is
//! open. Every try is of the same process: the monitor holds the app's process open for the
//! session, and Windows gives the id of a process held open to no other.

use std::fs::File;
use std::io::{self, IoSlice, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use sha2::Digest;

/// minidumper's message kinds (its `ipc.rs`): the same numbers, so the messages read the same.
const CRASH: u32 = 0;
const CRASH_ACK: u32 = 1;
const PING: u32 = 2;
const PONG: u32 = 3;
/// The app's own kinds (`send_message`) come after minidumper's.
const USER: u32 = 4;

/// What a connection sends first: this, then its challenge.
const MAGIC: &[u8; 8] = b"MCLCRSH2";
/// The key's length, and a challenge's, and a proof's (an HMAC-SHA256).
pub const KEY: usize = 32;
/// The key the app and its monitor share.
pub type Key = [u8; KEY];
/// The monitor's answer once the app has proved itself.
const WELCOME: u8 = 1;
/// What each side's proof is made of, besides the two challenges: never the same for both.
const MONITOR_PROOF: &[u8] = b"Mister Cleaner crash monitor";
const APP_PROOF: &[u8] = b"Mister Cleaner app";
/// How long a connection may take to prove itself, and the app to hear the monitor's proof: the
/// whole hello, however many pieces it comes in.
pub const HELLO_WITHIN: Duration = Duration::from_secs(3);
/// The limit that is used: longer in this crate's tests, so that a computer that stops for a few seconds
/// fails none of them. The tests about the limit ask for [`HELLO_WITHIN`] themselves.
const HELLO_HERE: Duration = if cfg!(test) {
    Duration::from_secs(120)
} else {
    HELLO_WITHIN
};
/// The most connections proving themselves at once. The app makes one at a time; more are
/// another program's, closed at once rather than given a thread each.
pub const MAX_PENDING: usize = 4;
/// The largest message read: the app's are a few kB (its log's last lines, 24 kB; a panic's
/// backtrace); more is no message of the app's.
pub const MAX_MESSAGE: u32 = 1 << 20;
/// How long the app waits for the monitor to answer a ping (longer in this crate's tests: one that
/// looks for a wait that shouldn't be there has a limit well below it).
pub const PING_WITHIN: Duration = Duration::from_secs(if cfg!(test) { 120 } else { 10 });
/// How long it waits when Windows is ending the session, at the question before it and at the end
/// itself: Windows gives a window five seconds for each of the two, and the settings are saved in them
/// too. A monitor that hasn't read the word by then still finds it
/// on its standard input ([`crate::protocol::pipe`]).
pub const AT_SESSION_END: Duration = Duration::from_secs(1);
/// How long the app waits for its dump to be written. A dump of every thread takes a second or
/// two; a monitor that takes longer is stuck, and the crashed app ends without its report
/// rather than hanging.
pub const DUMP_WITHIN: Duration = Duration::from_secs(60);
/// How many times a dump is tried before its failure is told. Windows reads the app's list of
/// modules while the app runs on: a DLL loaded or unloaded meanwhile fails the dump, and the next
/// try is taken after the change (#100). A few tries are seconds at most, well within
/// [`DUMP_WITHIN`].
const DUMP_TRIES: u32 = 5;
/// A dump request: `EXCEPTION_POINTERS` (as 64 bits on both processors), process, thread, code, and
/// the dump's number.
const DUMP_REQUEST: usize = 8 + 4 + 4 + 4 + 4;
/// What the monitor's port line starts with.
const PORT_WORD: &str = "MCLPORT";

/// A new key, from the system's random numbers.
pub fn new_key() -> io::Result<Key> {
    let mut key = [0u8; KEY];
    getrandom::fill(&mut key).map_err(|e| io::Error::other(format!("no random key: {e}")))?;
    Ok(key)
}

/// The key as the app writes it to its monitor's standard input: hex, one line.
pub fn key_line(key: &Key) -> String {
    let mut s: String = key.iter().map(|b| format!("{b:02x}")).collect();
    s.push('\n');
    s
}

/// Read the key line from the monitor's standard input, a byte at a time so nothing after it is
/// taken (the pipe's end is watched after it). Anything but a key's line is refused.
pub fn read_key_line(from: &mut impl Read) -> io::Result<Key> {
    let line = read_line(from, KEY * 2 + 1)?;
    let hex = line.trim_end_matches('\r').as_bytes();
    if hex.len() != KEY * 2 {
        return Err(bad("the app's key"));
    }
    let mut key = [0u8; KEY];
    for (i, pair) in hex.chunks(2).enumerate() {
        let s = std::str::from_utf8(pair).map_err(|_| bad("the app's key"))?;
        key[i] = u8::from_str_radix(s, 16).map_err(|_| bad("the app's key"))?;
    }
    Ok(key)
}

/// The port as the monitor writes it to its standard output: one line.
pub fn port_line(port: u16) -> String {
    format!("{PORT_WORD} {port}\n")
}

/// Read the monitor's port line from its standard output.
pub fn read_port_line(from: &mut impl Read) -> io::Result<u16> {
    let line = read_line(from, 32)?;
    line.trim_end_matches('\r')
        .strip_prefix(PORT_WORD)
        .and_then(|rest| rest.strip_prefix(' '))
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .ok_or_else(|| bad("the monitor's port"))
}

/// One line of at most `max` bytes before its `\n`, read a byte at a time. An end before the
/// line's end is `UnexpectedEof`: the other side went before it said it.
fn read_line(from: &mut impl Read, max: usize) -> io::Result<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match from.read(&mut byte) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) if line.len() >= max => return Err(bad("a line too long")),
            Ok(_) => line.push(byte[0]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    String::from_utf8(line).map_err(|_| bad("a line that isn't text"))
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("unexpected {what}"))
}

/// HMAC-SHA256 (RFC 2104) of `parts`, one after the other, under `key` (at most a block long).
fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    const BLOCK: usize = 64;
    debug_assert!(key.len() <= BLOCK);
    let mut padded = [0u8; BLOCK];
    padded[..key.len()].copy_from_slice(key);
    let pad = |with: u8| padded.map(|b| b ^ with);
    let mut inner = sha2::Sha256::new();
    inner.update(pad(0x36));
    for p in parts {
        inner.update(p);
    }
    let mut outer = sha2::Sha256::new();
    outer.update(pad(0x5c));
    outer.update(inner.finalize());
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

/// Compared without stopping at the first difference.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn header(kind: u32, size: u32) -> [u8; 8] {
    let mut h = [0u8; 8];
    h[..4].copy_from_slice(&kind.to_ne_bytes());
    h[4..].copy_from_slice(&size.to_ne_bytes());
    h
}

fn read_header(stream: &mut impl Read) -> io::Result<(u32, u32)> {
    let mut h = [0u8; 8];
    stream.read_exact(&mut h)?;
    let word = |i: usize| u32::from_ne_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
    Ok((word(0), word(4)))
}

/// Fill `buf` from `stream` before `deadline`, however many pieces it comes in (a read's own time
/// limit starts again with each piece).
fn read_by(stream: &mut TcpStream, buf: &mut [u8], deadline: Instant) -> io::Result<()> {
    let mut got = 0;
    while got < buf.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(&mut buf[got..]) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Why a dump wasn't written: in plain words, and what the computer itself says of it, if that adds
/// something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoDump {
    pub why: String,
    pub details: Option<String>,
}

impl From<String> for NoDump {
    fn from(why: String) -> NoDump {
        NoDump { why, details: None }
    }
}

/// For the log: both.
impl std::fmt::Display for NoDump {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)?;
        match &self.details {
            Some(details) => write!(f, " ({details})"),
            None => Ok(()),
        }
    }
}

/// What the monitor does with what the app sends: minidumper's `ServerHandler`, the parts this
/// connection uses.
pub trait Handler: Send + Sync {
    /// A new file for a dump, and its path.
    fn create_minidump_file(&self) -> io::Result<(File, PathBuf)>;
    /// The dump asked for was written to the file (or failed: why).
    fn on_minidump_created(&self, result: Result<(File, PathBuf), NoDump>) -> LoopAction;
    /// The dump about to be told of was written without the crash's own record, which couldn't be
    /// read in the app's memory; `thread` asked for the dump.
    fn on_exception_unreadable(&self, _thread: u32) {}
    /// One of the app's messages.
    fn on_message(&self, kind: u32, buffer: Vec<u8>);
    /// A connection proved itself; `clients` are open now.
    fn on_client_connected(&self, _clients: usize) -> LoopAction {
        LoopAction::Continue
    }
    /// A proved connection closed; `clients` are still open.
    fn on_client_disconnected(&self, _clients: usize) -> LoopAction {
        LoopAction::Continue
    }
}

/// Whether the monitor goes on serving after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopAction {
    Continue,
    Exit,
}

/// The app's side of the connection.
pub struct Client {
    stream: TcpStream,
    /// How long a dump's answer is waited for ([`DUMP_WITHIN`]; shorter in tests).
    dump_within: Duration,
    /// The number of the last ping sent, of the last one answered, and of the last one given up.
    pings: AtomicU32,
    answered: AtomicU32,
    given_up: AtomicU32,
    /// The number of the last dump asked for, and a bit for each that was answered ([`dump_bit`]).
    /// Not the last number answered, as for the pings: two threads may ask at once (a freeze and a
    /// crash), and the later number may reach the monitor first.
    dumps: AtomicU32,
    dumped: AtomicU32,
}

impl Client {
    /// Connect to the monitor on `port` and prove it is the one holding `key`, and this the
    /// app. Nothing listening yet is the monitor starting (`ConnectionRefused`: the app tries
    /// again). A listener that can't prove itself is `PermissionDenied`, and is told nothing.
    pub fn connect(port: u16, key: &Key) -> io::Result<Client> {
        Self::connect_within(port, key, HELLO_HERE)
    }

    /// The same with its own limit for the connection, and again for the whole hello.
    fn connect_within(port: u16, key: &Key, within: Duration) -> io::Result<Client> {
        let mut stream =
            TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), within)?;
        let _ = stream.set_nodelay(true);
        stream.set_write_timeout(Some(within))?;
        let deadline = Instant::now() + within;
        let ours = new_key()?;
        let mut hello = [0u8; MAGIC.len() + KEY];
        hello[..MAGIC.len()].copy_from_slice(MAGIC);
        hello[MAGIC.len()..].copy_from_slice(&ours);
        stream.write_all(&hello)?;
        // The monitor's challenge and its proof.
        let mut answer = [0u8; KEY * 2];
        read_by(&mut stream, &mut answer, deadline)?;
        let (theirs, proof) = answer.split_at(KEY);
        if !same(proof, &hmac(key, &[MONITOR_PROOF, &ours, theirs])) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the listener on the monitor's port didn't prove it is the monitor",
            ));
        }
        stream.write_all(&hmac(key, &[APP_PROOF, &ours, theirs]))?;
        let mut welcome = [0u8; 1];
        read_by(&mut stream, &mut welcome, deadline)?;
        if welcome[0] != WELCOME {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the monitor didn't take the connection",
            ));
        }
        // A send that can't go out in this long is a monitor that stopped reading.
        stream.set_write_timeout(Some(PING_WITHIN))?;
        Ok(Client {
            stream,
            dump_within: DUMP_WITHIN,
            pings: AtomicU32::new(0),
            answered: AtomicU32::new(0),
            given_up: AtomicU32::new(0),
            dumps: AtomicU32::new(0),
            dumped: AtomicU32::new(0),
        })
    }

    /// One message: its header and body in one send, as minidumper sends its own (messages
    /// from several threads don't mix).
    fn send(&self, kind: u32, body: &[u8]) -> io::Result<()> {
        let size = u32::try_from(body.len())
            .ok()
            .filter(|s| *s <= MAX_MESSAGE)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "message too large"))?;
        let h = header(kind, size);
        let mut bufs = [IoSlice::new(&h), IoSlice::new(body)];
        let mut bufs = &mut bufs[..];
        let mut stream = &self.stream;
        while !bufs.is_empty() {
            let n = stream.write_vectored(bufs)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            IoSlice::advance_slices(&mut bufs, n);
        }
        Ok(())
    }

    /// Wait until `done`, at most until `deadline`, reading the monitor's answers meanwhile. An answer
    /// is noted for whoever waits for it, not only for the thread that happened to read it.
    fn wait(&self, done: impl Fn() -> bool, deadline: Instant) -> io::Result<()> {
        // Another thread may read what this one waits for: it looks again this often.
        const LOOK: Duration = Duration::from_millis(50);
        let mut stream = &self.stream;
        loop {
            if done() {
                return Ok(());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            stream.set_read_timeout(Some(left.min(LOOK)))?;
            // Looked at first: a wait that ends meanwhile takes nothing.
            let read = match stream.peek(&mut [0u8; 1]) {
                Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(_) => read_header(&mut stream),
                Err(e) => Err(e),
            };
            match read {
                // An answer has no body: it has its number where a message has its length.
                Ok((PONG, number)) => {
                    self.answered.fetch_max(number, Ordering::AcqRel);
                }
                Ok((CRASH_ACK, number)) => {
                    self.dumped.fetch_or(dump_bit(number), Ordering::AcqRel);
                }
                Ok(_) => return Err(bad("answer from the monitor")),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// minidumper's `send_message`.
    pub fn send_message(&self, kind: u32, buf: impl AsRef<[u8]>) -> io::Result<()> {
        let kind = kind
            .checked_add(USER)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "message kind"))?;
        self.send(kind, buf.as_ref())
    }

    /// minidumper's `ping`: answered once the monitor has read everything sent before it, within
    /// [`PING_WITHIN`].
    pub fn ping(&self) -> io::Result<()> {
        self.ping_for(PING_WITHIN)
    }

    /// [`Self::ping`], sent and answered within `within`. Each ping has a number, which the monitor
    /// gives back: a late answer is known for an earlier ping's, and one that was lost costs only its
    /// own. The answer to a later ping does too, as the monitor reads in order.
    pub(crate) fn ping_for(&self, within: Duration) -> io::Result<()> {
        let deadline = Instant::now() + within;
        let number = self.pings.fetch_add(1, Ordering::AcqRel) + 1;
        self.send(PING, &number.to_ne_bytes())?;
        self.wait(|| self.answered.load(Ordering::Acquire) >= number, deadline)
            .inspect_err(|_| {
                self.given_up.fetch_max(number, Ordering::AcqRel);
            })
    }

    /// Whether the monitor hasn't answered a ping that was given up, nor any since.
    fn owes(&self) -> bool {
        self.answered.load(Ordering::Acquire) < self.given_up.load(Ordering::Acquire)
    }

    /// A message as Windows ends the session: sent and answered within [`AT_SESSION_END`] in all,
    /// or an error. A monitor that still owes an answer is sent the message and not waited for again.
    pub fn tell_at_session_end(&self, kind: u32, buf: impl AsRef<[u8]>) -> io::Result<()> {
        let deadline = Instant::now() + AT_SESSION_END;
        // What is left of it for the next send (never zero, which is no limit to Windows).
        let left = || {
            let left = deadline.saturating_duration_since(Instant::now());
            left.max(Duration::from_millis(1))
        };
        self.stream.set_write_timeout(Some(left()))?;
        let told = self.send_message(kind, buf).and_then(|()| {
            if self.owes() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.stream.set_write_timeout(Some(left()))?;
            self.ping_for(left())
        });
        // The session may go on after all.
        self.stream.set_write_timeout(Some(PING_WITHIN))?;
        told
    }

    /// minidumper's `request_dump`: the monitor writes this process's dump at `context`, and
    /// answers when it is done (an error past [`DUMP_WITHIN`]). Each dump has a number, which the
    /// monitor gives back: the late answer of one that was given up is not this one's. Nothing
    /// allocated and no lock taken: a crash handler calls it.
    pub fn request_dump(&self, context: &crash_handler::CrashContext) -> io::Result<()> {
        let mut req = [0u8; DUMP_REQUEST];
        req[..8].copy_from_slice(&(context.exception_pointers as usize as u64).to_le_bytes());
        req[8..12].copy_from_slice(&context.process_id.to_le_bytes());
        req[12..16].copy_from_slice(&context.thread_id.to_le_bytes());
        req[16..20].copy_from_slice(&context.exception_code.to_le_bytes());
        let deadline = Instant::now() + self.dump_within;
        let number = self.dumps.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        req[20..].copy_from_slice(&number.to_le_bytes());
        let bit = dump_bit(number);
        // It was another dump's, 32 before this one.
        self.dumped.fetch_and(!bit, Ordering::AcqRel);
        self.send(CRASH, &req)?;
        self.wait(|| self.dumped.load(Ordering::Acquire) & bit != 0, deadline)
    }
}

/// The bit that stands for the dump `number` in [`Client::dumped`].
fn dump_bit(number: u32) -> u32 {
    1 << (number % u32::BITS)
}

/// A dump request as the app sent it.
#[derive(Debug, PartialEq, Eq)]
struct DumpRequest {
    exception_pointers: u64,
    process_id: u32,
    thread_id: u32,
    exception_code: i32,
    number: u32,
}

impl DumpRequest {
    fn read(b: &[u8]) -> Option<DumpRequest> {
        let b: &[u8; DUMP_REQUEST] = b.try_into().ok()?;
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let mut ptr = [0u8; 8];
        ptr.copy_from_slice(&b[..8]);
        Some(DumpRequest {
            exception_pointers: u64::from_le_bytes(ptr),
            process_id: u32_at(8),
            thread_id: u32_at(12),
            exception_code: u32_at(16) as i32,
            number: u32_at(20),
        })
    }
}

/// What the connections share.
struct Shared {
    handler: Box<dyn Handler>,
    key: Key,
    /// How long a connection may take to prove itself.
    hello_within: Duration,
    /// The app's process: the only one whose dump is written.
    parent: u32,
    /// That process, held open: while it is, its id names no other. None: no dump is written.
    app: Option<OwnedHandle>,
    /// Proved connections open.
    clients: AtomicUsize,
    /// Connections still proving themselves.
    pending: AtomicUsize,
    done: AtomicBool,
    exit: mpsc::Sender<()>,
}

impl Shared {
    fn exit(&self) {
        self.done.store(true, Ordering::Release);
        let _ = self.exit.send(());
    }
}

/// One connection proving itself, counted until it is dropped.
struct Pending(Arc<Shared>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.pending.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Listen on 127.0.0.1 for the app holding `key`, tell it the port through `ready` (the
/// monitor's standard output), and serve it with `handler` until the handler says to stop, as
/// minidumper's `Server::run` does. Only `parent`'s dumps are written (never this process's), and
/// only when `app` holds that process open (with the right to read its memory).
pub fn serve(
    key: Key,
    parent: u32,
    app: Option<OwnedHandle>,
    handler: Box<dyn Handler>,
    ready: impl FnOnce(u16) -> io::Result<()>,
) -> Result<(), String> {
    serve_within(key, parent, app, handler, HELLO_HERE, ready)
}

/// [`serve`] with its own limit for a connection's hello.
fn serve_within(
    key: Key,
    parent: u32,
    app: Option<OwnedHandle>,
    handler: Box<dyn Handler>,
    hello_within: Duration,
    ready: impl FnOnce(u16) -> io::Result<()>,
) -> Result<(), String> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|e| format!("no port on 127.0.0.1: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    ready(port).map_err(|e| format!("the app wasn't told the port: {e}"))?;
    tracing::info!("crash monitor: listening on 127.0.0.1");
    let (exit, exited) = mpsc::channel();
    let shared = Arc::new(Shared {
        handler,
        key,
        hello_within,
        parent,
        app,
        clients: AtomicUsize::new(0),
        pending: AtomicUsize::new(0),
        done: AtomicBool::new(false),
        exit,
    });
    let accepting = {
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("crash monitor accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if shared.done.load(Ordering::Acquire) {
                        return;
                    }
                    match conn {
                        Ok(stream) => accept(stream, &shared),
                        Err(e) => tracing::warn!("crash monitor: a connection failed: {e}"),
                    }
                }
            })
            .map_err(|e| e.to_string())
    };
    match accepting {
        Ok(_) => {
            let _ = exited.recv();
            // The accepting thread waits for a connection: one wakes it, and it ends.
            let _ = TcpStream::connect_timeout(
                &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                Duration::from_secs(1),
            );
            Ok(())
        }
        Err(e) => Err(e),
    }
}

/// Take a new connection: a thread of its own, unless [`MAX_PENDING`] are already proving
/// themselves (then it is closed at once, unheard).
fn accept(stream: TcpStream, shared: &Arc<Shared>) {
    if shared.pending.fetch_add(1, Ordering::AcqRel) >= MAX_PENDING {
        shared.pending.fetch_sub(1, Ordering::AcqRel);
        tracing::warn!("crash monitor: too many connections proving themselves; one was closed");
        return;
    }
    let pending = Pending(shared.clone());
    let spawned = std::thread::Builder::new()
        .name("crash monitor connection".into())
        .spawn(move || connection(stream, pending));
    // A thread that couldn't start dropped its closure, and the count with it.
    if let Err(e) = spawned {
        tracing::error!("crash monitor: no thread for a connection: {e}");
    }
}

/// The monitor's side of the hello: the app's challenge, the monitor's challenge and proof, the
/// app's proof. True when the app proved itself.
fn hello(stream: &mut TcpStream, key: &Key, within: Duration) -> io::Result<bool> {
    let deadline = Instant::now() + within;
    stream.set_write_timeout(Some(within))?;
    let mut first = [0u8; MAGIC.len() + KEY];
    read_by(stream, &mut first, deadline)?;
    if !same(&first[..MAGIC.len()], MAGIC) {
        return Ok(false);
    }
    let theirs = &first[MAGIC.len()..];
    let ours = new_key()?;
    let mut answer = [0u8; KEY * 2];
    answer[..KEY].copy_from_slice(&ours);
    answer[KEY..].copy_from_slice(&hmac(key, &[MONITOR_PROOF, theirs, &ours]));
    stream.write_all(&answer)?;
    let mut proof = [0u8; KEY];
    read_by(stream, &mut proof, deadline)?;
    Ok(same(&proof, &hmac(key, &[APP_PROOF, theirs, &ours])))
}

/// Serve one connection: its hello first, then its messages until it closes.
fn connection(mut stream: TcpStream, pending: Pending) {
    let shared = pending.0.clone();
    let _ = stream.set_nodelay(true);
    let proved = matches!(
        hello(&mut stream, &shared.key, shared.hello_within),
        Ok(true)
    );
    drop(pending);
    if !proved {
        tracing::warn!("crash monitor: a connection that didn't prove itself was closed");
        return;
    }
    if stream.write_all(&[WELCOME]).is_err()
        || stream.set_read_timeout(None).is_err()
        || stream.set_write_timeout(None).is_err()
    {
        return;
    }
    let handler = shared.handler.as_ref();
    let clients = shared.clients.fetch_add(1, Ordering::AcqRel) + 1;
    if handler.on_client_connected(clients) == LoopAction::Exit {
        shared.exit();
        return;
    }
    while let Ok((kind, size)) = read_header(&mut stream) {
        // Checked before anything is allocated for it.
        if size > MAX_MESSAGE {
            tracing::warn!("crash monitor: a message of {size} bytes: the connection is closed");
            break;
        }
        let mut body = vec![0u8; size as usize];
        if stream.read_exact(&mut body).is_err() {
            break;
        }
        match kind {
            CRASH => {
                let req = DumpRequest::read(&body);
                // Its number, given back.
                let number = req.as_ref().map_or(0, |r| r.number);
                let action = match req {
                    Some(req) => dump(&req, &shared, &stream),
                    None => {
                        tracing::error!("crash monitor: a dump request of {size} bytes");
                        LoopAction::Continue
                    }
                };
                if stream.write_all(&header(CRASH_ACK, number)).is_err() {
                    tracing::error!("crash monitor: the dump's answer wasn't sent");
                }
                if action == LoopAction::Exit {
                    shared.exit();
                    return;
                }
                // The connection goes on (unlike minidumper's server, which drops it): a frozen
                // app that asked for its dump lives on, and its recovery, its later crash or
                // panic and its clean close still come over it. A crashed app's connection
                // closes as its process ends.
            }
            PING => {
                // Its number, given back.
                let number = body.try_into().map_or(0, u32::from_ne_bytes);
                if stream.write_all(&header(PONG, number)).is_err() {
                    break;
                }
            }
            PONG => {}
            k if k >= USER => handler.on_message(k - USER, body),
            _ => {}
        }
    }
    drop(stream);
    let clients = shared.clients.fetch_sub(1, Ordering::AcqRel) - 1;
    if handler.on_client_disconnected(clients) == LoopAction::Exit {
        shared.exit();
    }
}

/// Write the dump a request asks for, as minidumper's server does, and tell the handler. A
/// request for any other process than the app's is refused before anything is opened. `stream`:
/// the connection it came over.
fn dump(req: &DumpRequest, shared: &Shared, stream: &TcpStream) -> LoopAction {
    if req.process_id != shared.parent {
        tracing::error!(
            "crash monitor: a dump of process {} was asked for, not of the app's: refused",
            req.process_id
        );
        return LoopAction::Continue;
    }
    // Writing a dump stops every other thread of the process it dumps while it works: a dump is
    // written from outside, never of the monitor's own process (a monitor told it watches
    // itself, as a test's may be).
    if req.process_id == std::process::id() {
        tracing::error!(
            "crash monitor: a dump of the monitor's own process was asked for: refused"
        );
        return LoopAction::Continue;
    }
    let handler = shared.handler.as_ref();
    let Some(app) = &shared.app else {
        return handler.on_minidump_created(Err(NoDump::from(
            "the app's process isn't held open".to_owned(),
        )));
    };
    let (file, path) = match handler.create_minidump_file() {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!("crash monitor: no file for the dump: {e}");
            return handler.on_minidump_created(Err(no_file(&e)));
        }
    };
    let written = write_dump(req, app, stream, file);
    if written.is_err() {
        // What a failed dump leaves (an empty file, or half a dump on a disk that filled up) is of no
        // use to anyone. The file is closed by now, and gone with that when it was marked to go
        // (`dumpfile`); its folder is the one the monitor holds, so its path still leads to it.
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("crash monitor: the failed dump's file stays: {e}");
        }
    }
    if let Ok((_, false)) = written {
        handler.on_exception_unreadable(req.thread_id);
    }
    handler.on_minidump_created(written.map(|(file, _)| (file, path)).map_err(NoDump::from))
}

/// Whether a dump failed only because the app changed while it was read: worth another try.
/// MiniDumpWriteDump gives these as `HRESULT_FROM_WIN32` codes (0x8007xxxx); the plain codes are
/// taken too.
/// - `ERROR_BAD_LENGTH` (24): the app's list of modules changed while it was read (a DLL loaded or
///   unloaded). Seen in 197 of 1000 dumps of a process loading and unloading a DLL, and in 10 of
///   2000 dumps of a process a few milliseconds old, still loading its DLLs.
/// - `ERROR_PARTIAL_COPY` (299): memory the dump was reading went away. Seen in 6 of those 2000
///   young processes' dumps.
///
/// Each of those dumps was written within four tries (#100).
fn transient(e: &io::Error) -> bool {
    const BAD_LENGTH: i32 = 24;
    is_code(e, BAD_LENGTH) || partial_copy(e)
}

/// `ERROR_PARTIAL_COPY`: some of the memory asked for couldn't be read.
fn partial_copy(e: &io::Error) -> bool {
    is_code(e, 299)
}

/// Whether `e` is Windows' error `code`, plain or as an HRESULT.
fn is_code(e: &io::Error, code: i32) -> bool {
    let hresult = (0x8007_0000_u32 | code as u32) as i32;
    e.raw_os_error().is_some_and(|c| c == code || c == hresult)
}

/// What a report says of `e`: a report is in English, and Windows' own words for an error are in the
/// language of the computer, so its code stands for them (the words go to the log).
pub(crate) fn told(e: &io::Error) -> String {
    match e.raw_os_error() {
        // An HRESULT, as MiniDumpWriteDump gives.
        Some(code) if code < 0 => format!("Windows error {code:#010x}"),
        Some(code) => format!("Windows error {code}"),
        None => e.to_string(),
    }
}

/// Why there is no file to write a dump in, for its report: a refused folder's reason in plain
/// words ([`crate::place::words`]), its own `why`, with Windows' words and number, in the details.
pub(crate) fn no_file(e: &io::Error) -> NoDump {
    if let Some(refused) = crate::place::refusal(e) {
        return NoDump {
            why: crate::place::words(refused.cause),
            details: Some(refused.why.clone()),
        };
    }
    format!("no file for the dump: {}", told(e)).into()
}

/// A dump, tried again while it fails for a [`transient`] reason, at most [`DUMP_TRIES`] times in
/// all, the file emptied before each new try; each failed try is logged. Any other failure, or
/// the last try's, is the dump's, as [`told`]; so is one for which `stop` says why another try is no
/// use.
fn tried(
    mut file: File,
    mut once: impl FnMut(&mut File) -> io::Result<()>,
    stop: impl Fn(&io::Error) -> Option<&'static str>,
) -> Result<File, String> {
    let mut tries = 0;
    loop {
        tries += 1;
        let e = match once(&mut file) {
            Ok(()) => {
                if tries > 1 {
                    tracing::info!("crash monitor: the dump was written at try {tries}");
                }
                return Ok(file);
            }
            Err(e) => e,
        };
        tracing::warn!("crash monitor: try {tries} of the dump failed: {e}");
        let failed = told(&e);
        if tries >= DUMP_TRIES || !transient(&e) {
            return Err(if tries > 1 {
                format!("{failed} (after {tries} tries)")
            } else {
                failed
            });
        }
        if let Some(why) = stop(&e) {
            return Err(format!("{failed} ({why})"));
        }
        let emptied = file.set_len(0).and_then(|()| file.seek(SeekFrom::Start(0)));
        if let Err(empty) = emptied {
            return Err(format!(
                "{failed}, and the file couldn't be emptied for another try: {}",
                told(&empty)
            ));
        }
    }
}

/// The dump itself. The pointers are the app's, read by MiniDumpWriteDump from its memory (the
/// app waits for the answer, so they stay valid meanwhile), as with minidumper's own requests.
/// minidump-writer opens the app's process by its id for each try: `app` holds that process open
/// all along, so the id leads to it and to no other, even once it has ended. Tried again when the
/// app changed while it was read ([`tried`]), unless the app has left `stream`. An exception that
/// can't be read fails the whole dump every time: it is then left out, as every thread's stack is
/// worth having without it. Returns the file, and whether the exception is in it as asked.
fn write_dump(
    req: &DumpRequest,
    app: &OwnedHandle,
    stream: &TcpStream,
    file: File,
) -> Result<(File, bool), String> {
    use minidump_writer::errors::Error;
    use minidump_writer::minidump_writer::MinidumpWriter;
    let exception = std::cell::Cell::new(req.exception_pointers);
    let context = || crash_handler::CrashContext {
        exception_pointers: exception.get() as usize as *const _,
        process_id: req.process_id,
        thread_id: req.thread_id,
        exception_code: req.exception_code,
    };
    let once = |file: &mut File| {
        MinidumpWriter::dump_crash_context(&context(), None, file).map_err(|e| match e {
            // Windows' own error, its code kept for `transient`.
            Error::Io(e) => e,
            other => io::Error::other(format!("{other:#}")),
        })
    };
    let file = tried(file, once, |e| {
        if !open(stream) {
            return Some("the app is gone");
        }
        if partial_copy(e) && !exception_readable(app, exception.get()) {
            tracing::warn!("crash monitor: the crash's own record can't be read: left out");
            exception.set(0);
        }
        None
    })?;
    Ok((file, exception.get() == req.exception_pointers))
}

/// Whether the other side still has `stream` open. Nothing is taken from it.
fn open(stream: &TcpStream) -> bool {
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let open = match stream.peek(&mut [0u8; 1]) {
        Ok(n) => n > 0,
        Err(e) => e.kind() == io::ErrorKind::WouldBlock,
    };
    stream.set_nonblocking(false).is_ok() && open
}

/// Whether the exception a dump was asked for with (`EXCEPTION_POINTERS` at `at` in the memory of
/// `app`, and the record and processor state it leads to) can be read; none (0) can.
fn exception_readable(app: &OwnedHandle, at: u64) -> bool {
    use minidump_writer::crash_context::{CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD};
    use minidump_writer::process_reader::ProcessReader;
    const WORD: usize = size_of::<usize>();
    let memory = ProcessReader::new(app.as_raw_handle() as isize);
    let whole = |at: usize, into: &mut [u8]| memory.read(at, into).is_ok_and(|n| n == into.len());
    if at == 0 {
        return true;
    }
    // Two addresses: the record's, then the processor state's.
    let mut pointers = [0u8; size_of::<EXCEPTION_POINTERS>()];
    if !whole(at as usize, &mut pointers) {
        return false;
    }
    let address = |i: usize| {
        let mut word = [0u8; WORD];
        word.copy_from_slice(&pointers[i * WORD..(i + 1) * WORD]);
        usize::from_ne_bytes(word)
    };
    whole(address(0), &mut [0u8; size_of::<EXCEPTION_RECORD>()])
        && whole(address(1), &mut [0u8; size_of::<CONTEXT>()])
}

#[cfg(test)]
mod tests;
