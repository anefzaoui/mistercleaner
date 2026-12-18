//! The RAM category: how much memory there is and how it is used now (live), the slots and
//! channels, and every module as the firmware describes it (SMBIOS types 16, 17 and 19).
//!
//! # Without a driver
//!
//! A module's timings (CAS latency, tRCD, tRP, tRAS), its SPD contents (XMP/EXPO profiles, the
//! week it was made) and its temperature are on the module's own chip, read over the SMBus,
//! which needs a hardware driver: the page says so. SMBIOS has no timings.
//!
//! # Windows 7
//!
//! Everything here reads on Windows 7 SP1: `GetPhysicallyInstalledSystemMemory` (Vista SP1),
//! `GlobalMemoryStatusEx`, `GetPerformanceInfo` (as `K32GetPerformanceInfo`, Windows 7) and
//! `GetSystemFirmwareTable` (Vista).

use crate::smbios::{self, Array, Mapped, Module};

/// What the RAM page asks Windows. Every method only reads.
pub trait RamSystem {
    /// `GetSystemFirmwareTable('RSMB', 0)`'s buffer.
    fn smbios(&self) -> Option<Vec<u8>>;
    /// The memory installed, as the firmware tells Windows (`GetPhysicallyInstalledSystemMemory`),
    /// in bytes.
    fn installed(&self) -> Option<u64>;
}

/// Everything read for the RAM page (the live values come from the live sample).
#[derive(Clone, Debug, Default)]
pub struct RamFacts {
    pub has_table: bool,
    pub arrays: Vec<Array>,
    pub modules: Vec<Module>,
    pub mapped: Vec<Mapped>,
    pub installed: Option<u64>,
}

/// The most module records kept: a large server has a few dozen slots.
pub const MAX_MODULES: usize = 256;

pub fn read(sys: &impl RamSystem) -> RamFacts {
    let table = sys.smbios().and_then(|b| smbios::parse(&b));
    let mut modules = table.as_ref().map(smbios::modules).unwrap_or_default();
    modules.truncate(MAX_MODULES);
    let mut mapped = table.as_ref().map(smbios::mapped).unwrap_or_default();
    mapped.truncate(MAX_MODULES);
    RamFacts {
        has_table: table.is_some(),
        arrays: table.as_ref().map(smbios::arrays).unwrap_or_default(),
        modules,
        mapped,
        installed: sys.installed().filter(|&b| b > 0),
    }
}

impl RamFacts {
    /// The arrays that hold the PC's own memory (not a graphics card's or a cache).
    pub fn system_arrays(&self) -> Vec<&Array> {
        self.arrays.iter().filter(|a| a.system_memory).collect()
    }

    /// The slots of the PC's memory: modules of a system memory array (every module when the
    /// firmware lists no array, or doesn't link its modules to one).
    pub fn slots(&self) -> Vec<&Module> {
        let sys: Vec<u16> = self
            .system_arrays()
            .iter()
            .filter_map(|a| a.handle)
            .collect();
        let linked: Vec<&Module> = self
            .modules
            .iter()
            .filter(|m| m.array.is_some_and(|h| sys.contains(&h)))
            .collect();
        if linked.is_empty() {
            self.modules.iter().collect()
        } else {
            linked
        }
    }

    /// The slots with a module in them.
    pub fn filled(&self) -> Vec<&Module> {
        self.slots()
            .into_iter()
            .filter(|m| m.size.is_some())
            .collect()
    }

    /// How many slots: as the arrays declare them, else the module records.
    pub fn slot_count(&self) -> usize {
        let declared: usize = self
            .system_arrays()
            .iter()
            .filter_map(|a| a.slots)
            .map(|n| n as usize)
            .sum();
        declared.max(self.slots().len())
    }
}

/// The channel a module sits on, from the board's names for its slot and bank ("ChannelA-DIMM0",
/// "DIMM_A1", "P0 CHANNEL A", "Controller1-ChannelB"): the controller and the channel, as one
/// key. None when the names don't say.
pub fn channel(m: &Module) -> Option<String> {
    let names = [m.bank.as_deref(), m.slot.as_deref()];
    let controller = names.iter().flatten().find_map(|s| after(s, "CONTROLLER"));
    for s in names.into_iter().flatten() {
        if let Some(c) = after(s, "CHANNEL") {
            return Some(format!("{}{c}", controller.map_or(String::new(), |k| format!("{k}-"))));
        }
    }
    // "DIMM_A1", "DIMMB2", "A1": a letter followed by a digit.
    let slot = m.slot.as_deref()?.to_ascii_uppercase();
    let rest = slot
        .rfind("DIMM")
        .map_or(slot.as_str(), |i| &slot[i + 4..])
        .trim_start_matches(['_', '-', ' ']);
    let mut ch = rest.chars();
    match (ch.next(), ch.next()) {
        (Some(l @ 'A'..='H'), Some(d)) if d.is_ascii_digit() => Some(l.to_string()),
        _ => None,
    }
}

/// The letter or number right after `word` in `s` (any case; spaces, `_` and `-` skipped).
fn after(s: &str, word: &str) -> Option<char> {
    let up = s.to_ascii_uppercase();
    let i = up.find(word)? + word.len();
    up[i..]
        .trim_start_matches([' ', '_', '-'])
        .chars()
        .next()
        .filter(|c| c.is_ascii_alphanumeric())
}

/// How many channels the filled slots use, from their names: none when the names don't say
/// for every filled slot.
pub fn channels(filled: &[&Module]) -> Option<usize> {
    let mut keys: Vec<String> = Vec::new();
    for m in filled {
        let k = channel(m)?;
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    (!keys.is_empty()).then_some(keys.len())
}

use crate::fmt;
use crate::jedec;
use crate::live::{self, Live};
use crate::model::*;
use crate::summary::{self, Got};

/// What a module field the firmware left empty says.
const NOT_REPORTED: &str = "not reported by this firmware";
const NO_TABLE: &str = "the firmware's table (SMBIOS) couldn't be read";

/// "3200 MT/s (DDR4-3200, 1600 MHz)": transfers per second, the module's usual name and its
/// clock (half the transfers: two per clock).
pub fn speed_text(mts: u32, kind: Option<&str>) -> String {
    match kind.filter(|k| k.starts_with("DDR") || k.starts_with("LPDDR")) {
        Some(k) => format!("{mts} MT/s ({k}-{mts}, {} MHz)", mts / 2),
        None => format!("{mts} MT/s"),
    }
}

/// Millivolts as volts: "1.2 V", "1.35 V".
pub fn volts(mv: u16) -> String {
    let s = format!("{:.3}", mv as f64 / 1000.0);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{s} V")
}

/// "2 (dual rank)".
pub fn rank_text(r: u8) -> String {
    match r {
        1 => "1 (single rank)".into(),
        2 => "2 (dual rank)".into(),
        4 => "4 (quad rank)".into(),
        8 => "8 (octal rank)".into(),
        n => n.to_string(),
    }
}

/// "Single channel", "Dual channel"...
pub fn channel_mode(n: usize) -> String {
    match n {
        1 => "Single channel".into(),
        2 => "Dual channel".into(),
        3 => "Triple channel".into(),
        4 => "Quad channel".into(),
        6 => "Six channels".into(),
        8 => "Eight channels".into(),
        n => format!("{n} channels"),
    }
}

/// A module's maker as the page shows it.
fn maker(m: &Module) -> Option<String> {
    jedec::name(m.maker.as_deref(), m.maker_id)
}

/// The usage rows, from the live sample.
fn usage(f: Got<'_, RamFacts>, now: Option<&Live>) -> Section {
    let mut s = Section::new("Usage");
    let installed = f.get().and_then(|f| f.installed);
    let mem = now.and_then(|l| l.memory);
    s = s.row(match installed {
        Some(b) => Row::new("Installed", fmt::bytes(b))
            .hint("The memory in the slots, as the firmware tells Windows."),
        None => match f {
            Got::Read(_) => Row::missing("Installed", "Windows doesn't say"),
            other => Row::missing("Installed", other.why()),
        },
    });
    let why = if now.is_some_and(|l| l.failed) {
        summary::NOT_READ
    } else {
        summary::READING
    };
    let Some(m) = mem else {
        return s
            .row(Row::missing("Usable by Windows", why))
            .row(Row::missing("In use", why))
            .row(Row::missing("Available", why))
            .row(Row::missing("Committed", why));
    };
    s = s.row(
        Row::new("Usable by Windows", fmt::bytes(live::round_tenth(m.total)))
            .hint("What Windows can use: the installed memory less what the hardware keeps."),
    );
    if let Some(b) = installed {
        s = s.row(
            Row::new(
                "Reserved for hardware",
                fmt::bytes(live::round_tenth(b.saturating_sub(m.total))),
            )
            .hint("Kept by the firmware and devices (built-in graphics, for one) before Windows starts."),
        );
    }
    let (text, share) = live::share(m.total.saturating_sub(m.available), m.total);
    s = s
        .row(
            Row::new("In use", text)
                .bar(share)
                .hint("Memory programs and Windows use now."),
        )
        .row(
            Row::new("Available", fmt::bytes(live::round_tenth(m.available)))
                .hint("Free for programs now, cached files included (Windows hands those back)."),
        );
    let (text, share) = live::share(m.committed, m.commit_limit);
    s = s.row(Row::new("Committed", text).bar(share).hint(
        "Memory promised to programs, of the most Windows can promise: memory plus the page files.",
    ));
    match now.and_then(|l| l.perf) {
        Some(p) => {
            let b = |n: u64| fmt::bytes(live::round_tenth(n));
            s = s
                .row(Row::new("Commit peak", b(p.commit_peak)).hint(
                    "The most memory promised at once since Windows started.",
                ))
                .row(Row::new("Cached", b(p.cache)).hint(
                    "Files Windows keeps in memory so they open faster; given back when programs need it.",
                ))
                .row(Row::new("Kernel", b(p.kernel)).hint("Windows' own core memory."))
                .row(Row::new("Paged pool", b(p.paged)).hint(
                    "Kernel memory that may move to the page file.",
                ))
                .row(Row::new("Non-paged pool", b(p.nonpaged)).hint(
                    "Kernel memory that always stays in RAM; drivers use it.",
                ));
        }
        None => {
            for l in ["Commit peak", "Cached", "Paged pool", "Non-paged pool"] {
                s = s.row(Row::missing(l, why));
            }
        }
    }
    s
}
