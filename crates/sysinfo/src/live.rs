//! System Info's live values: what changes while the page is open (memory in use, free space,
//! load, clocks, transfer rates), sampled about once a second off the UI thread while System
//! Info is visible, and how they read.

use crate::cpu::ClockSample;
use crate::fmt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// One sample of everything live. A part Windows didn't give is empty or `None`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Live {
    /// Seconds since Windows started.
    pub uptime_s: Option<u64>,
    /// When it was sampled, in seconds since 1970 (UTC): what ages ("3 hours ago") count to.
    pub now: Option<i64>,
    pub memory: Option<Memory>,
    pub volumes: Vec<Volume>,
    /// Each logical processor's load, % (its `\Processor Information` instance name).
    pub loads: Vec<(String, f64)>,
    /// All processors together, %.
    pub load: Option<f64>,
    /// Each logical processor's clock, as the CPU page reads it at start.
    pub clocks: Vec<ClockSample>,
    pub gpus: Vec<Gpu>,
    pub nets: Vec<Net>,
    pub battery: Option<Battery>,
    /// Memory's finer counts and the processes running (`GetPerformanceInfo`).
    pub perf: Option<Perf>,
    /// Each page file: its size and use now.
    pub page_files: Vec<PageFile>,
    /// The Network page's facts, only while it is on screen.
    pub network: Option<Arc<crate::network::Snapshot>>,
    /// The live values couldn't be read and won't be (their reader failed and was given up):
    /// the rows waiting for them say so instead of "reading...". The other fields are empty.
    pub failed: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    /// Bytes Windows can use, and how many of them are free for programs now.
    pub total: u64,
    pub available: u64,
    /// Memory promised to programs, and the most it can promise (memory plus the page file).
    pub committed: u64,
    pub commit_limit: u64,
}

/// Memory's finer counts and what runs, as `GetPerformanceInfo` gives them (bytes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perf {
    /// The most memory promised to programs since Windows started.
    pub commit_peak: u64,
    /// Files kept in memory (the system cache).
    pub cache: u64,
    /// The kernel's memory, and its paged and non-paged pools.
    pub kernel: u64,
    pub paged: u64,
    pub nonpaged: u64,
    pub handles: u32,
    pub processes: u32,
    pub threads: u32,
}

/// A page file: where it is, and its size, use and peak use now (bytes).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageFile {
    pub path: String,
    pub size: u64,
    pub used: u64,
    pub peak: u64,
}

/// What kind of drive a letter is on, for its icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DriveKind {
    #[default]
    Fixed,
    Removable,
    Cd,
    Network,
    Ram,
}

impl DriveKind {
    /// Its name in an icon key ([`crate::model::icon::volume`]).
    pub fn name(self) -> &'static str {
        match self {
            DriveKind::Fixed => "fixed",
            DriveKind::Removable => "removable",
            DriveKind::Cd => "cd",
            DriveKind::Network => "network",
            DriveKind::Ram => "ram",
        }
    }
}

/// A drive letter, with its space.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    /// "C:".
    pub letter: String,
    pub kind: DriveKind,
    pub label: String,
    /// "NTFS".
    pub file_system: String,
    pub total: u64,
    pub free: u64,
}

/// A graphics adapter's live values (Windows 10 on; its temperature from Windows 10 1803 on,
/// when its driver reports it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// Its busiest engine, %, as Task Manager counts it.
    pub load: Option<f64>,
    pub dedicated_used: Option<u64>,
    pub dedicated_total: Option<u64>,
    pub shared_used: Option<u64>,
    pub shared_total: Option<u64>,
    /// °C.
    pub temperature: Option<f64>,
}

/// A network adapter that is up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    /// Windows' name for the connection ("Ethernet").
    pub alias: String,
    /// The adapter ("Intel(R) Ethernet Controller I225-V").
    pub description: String,
    /// Bits per second.
    pub link_bps: u64,
    /// Bytes per second, since the last sample.
    pub receive: f64,
    pub send: f64,
    /// The adapter's device instance id, for its own icon (none when Windows doesn't say).
    pub device: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub percent: Option<u8>,
    pub charging: bool,
    pub on_ac: bool,
}

/// "3 days 4 h 12 min", "4 h 12 min", "12 min".
pub fn uptime(s: u64) -> String {
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m} min"),
        (1, _) => format!("1 day {h} h {m} min"),
        _ => format!("{d} days {h} h {m} min"),
    }
}

/// A transfer rate: "0 KB/s", "12.5 KB/s", "3.2 MB/s".
pub fn rate(bytes_per_s: f64) -> String {
    let kb = bytes_per_s / 1024.0;
    if kb < 1024.0 {
        format!("{:.1} KB/s", kb).replace(".0 ", " ")
    } else {
        format!("{:.1} MB/s", kb / 1024.0).replace(".0 ", " ")
    }
}

/// A link speed: "1 Gbit/s", "100 Mbit/s", "2.5 Gbit/s".
pub fn link(bps: u64) -> String {
    let g = bps as f64 / 1e9;
    if g >= 1.0 {
        format!("{g:.1} Gbit/s").replace(".0 ", " ")
    } else {
        format!("{:.0} Mbit/s", bps as f64 / 1e6)
    }
}

/// "27.2 GB of 63.7 GB (42 %)" and the share as a fraction for a bar.
pub fn share(used: u64, total: u64) -> (String, f32) {
    let f = if total == 0 {
        0.0
    } else {
        used as f64 / total as f64
    };
    (
        format!(
            "{} of {} ({:.0} %)",
            fmt::bytes(round_tenth(used)),
            fmt::bytes(round_tenth(total)),
            f * 100.0
        ),
        f as f32,
    )
}

/// A volume's line: "476.9 GB, 264.6 GB used (56 %), 212.3 GB free", and its used share.
pub fn volume(v: &Volume) -> (String, f32) {
    let used = v.total.saturating_sub(v.free);
    let f = if v.total == 0 {
        0.0
    } else {
        used as f64 / v.total as f64
    };
    (
        format!(
            "{}, {} used ({:.0} %), {} free",
            fmt::bytes(round_tenth(v.total)),
            fmt::bytes(round_tenth(used)),
            f * 100.0,
            fmt::bytes(round_tenth(v.free))
        ),
        f as f32,
    )
}

/// Bytes rounded to a tenth of their unit, so a size reads "27.2 GB", not "27.23 GB".
pub fn round_tenth(n: u64) -> u64 {
    let mut unit = 1u64;
    while unit < (1 << 40) && n >= unit * 1024 {
        unit *= 1024;
    }
    if unit == 1 {
        return n;
    }
    // In tenths of the unit, exactly: a tenth of 1024^k isn't a whole number of bytes, and
    // rounding with one would land just under the unit (1 GB would read "1024 MB"). A size can
    // come from a driver (an adapter's memory, a counter's sum): never past u64.
    let (n, unit) = (n as u128, unit as u128);
    let tenths = (n * 10 + unit / 2) / unit;
    u64::try_from(tenths * unit / 10).unwrap_or(u64::MAX)
}

/// Drive letters that answered "not ready" (an empty card reader or removable drive): asked
/// again only every [`NotReady::RETRY`], so an empty slot costs nothing on most samples.
#[derive(Debug, Default)]
pub struct NotReady {
    since: HashMap<String, Instant>,
}

impl NotReady {
    /// How long a drive that wasn't ready is left alone.
    pub const RETRY: Duration = Duration::from_secs(10);

    /// Whether drive `root` failed less than [`Self::RETRY`] before `now`: not asked this time.
    pub fn skip(&self, root: &str, now: Instant) -> bool {
        self.since
            .get(root)
            .is_some_and(|t| now.saturating_duration_since(*t) < Self::RETRY)
    }

    /// Drive `root` wasn't ready at `now`.
    pub fn failed(&mut self, root: &str, now: Instant) {
        self.since.insert(root.to_string(), now);
    }

    /// Drive `root` answered: asked every time again.
    pub fn ready(&mut self, root: &str) {
        self.since.remove(root);
    }
}

/// The page files in `NtQuerySystemInformation(SystemPageFileInformation)`'s buffer: entries of
/// next-entry offset, size, use and peak (in pages of `page` bytes), and the file's name as a
/// counted string whose text pointer points into the same buffer, which starts at address
/// `base`. Pointers are `ptr` bytes (8 on 64-bit Windows, 4 on 32-bit). Every offset and pointer
/// is checked against the buffer: what doesn't fit ends the list.
pub fn page_files(buf: &[u8], base: usize, ptr: usize, page: u64) -> Vec<PageFile> {
    use crate::topology::{u16_at, u32_at};
    let mut out = Vec::new();
    let mut at = 0usize;
    // A PC has a page file per drive at most.
    for _ in 0..26 {
        let (Some(next), Some(size), Some(used), Some(peak)) = (
            u32_at(buf, at),
            u32_at(buf, at + 4),
            u32_at(buf, at + 8),
            u32_at(buf, at + 12),
        ) else {
            break;
        };
        // The name's counted string: length in bytes, then (aligned) the text's address.
        let name = (|| {
            let len = u16_at(buf, at + 16)? as usize;
            let p_at = at + 16 + ptr;
            let p = match ptr {
                8 => u64::from_le_bytes(buf.get(p_at..p_at + 8)?.try_into().ok()?) as usize,
                _ => u32_at(buf, p_at)? as usize,
            };
            let start = p.checked_sub(base)?;
            let bytes = buf.get(start..start.checked_add(len)?)?;
            let w: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_le_bytes(c))
                .collect();
            Some(String::from_utf16_lossy(&w))
        })()
        .unwrap_or_default();
        let path = name.strip_prefix(r"\??\").unwrap_or(&name).to_string();
        out.push(PageFile {
            path,
            size: size as u64 * page,
            used: used as u64 * page,
            peak: peak as u64 * page,
        });
        if next == 0 {
            break;
        }
        let Some(n) = at.checked_add(next as usize).filter(|&n| n < buf.len()) else {
            break;
        };
        at = n;
    }
    out
}
