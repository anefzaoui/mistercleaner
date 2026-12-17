//! Crash and freeze reports, the app's side (mcl-crash has the rest), as Mister Download
//! Manager's `crates/app/src/crash.rs` does it, cut to what Mister Cleaner needs. At start the
//! running copy starts its monitor (itself with `--crash-monitor`, [`start`]), which writes a
//! minidump of every thread from outside when Mister Cleaner:
//! - crashes natively (win32.rs attaches crash-handler),
//! - panics (the hook here sends the message, then asks for the dump),
//! - or freezes: a watchdog thread sees a stretch of a frame run past [`FREEZE_AFTER`] and asks
//!   for a dump while the window is still stuck. A frame is two timed stretches, its logic and
//!   its drawing; the waits between frames aren't timed.
//!
//! The monitor writes the report beside the dump and leaves ([`monitor_main`]); the next start
//! offers it (crashui.rs). Nothing is ever sent by itself. Without a monitor (it couldn't start)
//! Mister Cleaner runs on without crash reports.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use mcl_crash::client::Reporter;
use mcl_crash::protocol::{AppState, Busy, Freeze, Kind, Notes, Panic, Session};

/// A stretch of a frame running this long is a freeze (Windows calls a window "Not responding"
/// after 5 s).
pub const FREEZE_AFTER: Duration = Duration::from_secs(8);

/// How often the watchdog looks.
const TICK: Duration = Duration::from_millis(500);

/// A watchdog tick this much later than asked is the computer waking from sleep (Windows'
/// monotonic clock counts the sleep): a stretch's time is counted from the wake, not from before.
const SLEPT: Duration = Duration::from_secs(5);

/// A stretch this long is logged: the window answered, but slowly enough to be felt.
const SLOW: Duration = Duration::from_millis(1000);

/// How long a report waits for the log's last lines to be in the file (the log writes on its own
/// thread); the monitor also gets them from memory, sent with a panic or a freeze.
const LOG_FOR_A_REPORT: Duration = Duration::from_secs(1);

static REPORTER: OnceLock<Arc<Reporter>> = OnceLock::new();
static EPOCH: OnceLock<Instant> = OnceLock::new();
/// When the window thread's current stretch began (ms since [`EPOCH`], + 1); 0 between them.
static STRETCH: AtomicU64 = AtomicU64::new(0);
/// Which part of the frame the stretch is ([`LOGIC`] or [`DRAWING`]).
static PART: AtomicU8 = AtomicU8::new(DRAWING);
const LOGIC: u8 = 0;
const DRAWING: u8 = 1;
/// A freeze was reported and the window hasn't answered since.
static FROZEN: AtomicBool = AtomicBool::new(false);
/// A panic was reported: one dump per run (a panic while the first unwinds adds nothing).
static PANICKED: AtomicBool = AtomicBool::new(false);
/// The window thread's id as Windows knows it.
static UI_THREAD: OnceLock<u32> = OnceLock::new();

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64
}
