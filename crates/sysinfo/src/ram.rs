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
            return Some(format!(
                "{}{c}",
                controller.map_or(String::new(), |k| format!("{k}-"))
            ));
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

/// The slots, channels, speed and the arrays' limits.
fn overview(f: &RamFacts) -> Section {
    let why = if f.has_table { NOT_REPORTED } else { NO_TABLE };
    let mut s = Section::new("Slots and channels");
    let filled = f.filled();
    let count = f.slot_count();
    s = s.row(if count == 0 {
        Row::missing("Slots", why)
    } else {
        Row::new("Slots", format!("{} of {} used", filled.len(), count))
            .bar(filled.len() as f32 / count as f32)
            .hint("Memory slots on the board, and how many hold a module.")
    });
    s = s.row(match channels(&filled) {
        Some(n) => Row::new("Channels", format!("{} (inferred from the slot names)", channel_mode(n)))
            .hint("Modules on separate channels work side by side, so memory is faster. Read from the board's names for the slots, which most boards follow."),
        None => Row::missing("Channels", "the board's slot names don't say"),
    });
    let mods: Vec<Module> = filled.iter().map(|m| (*m).clone()).collect();
    s = s.row(summary::modules_row(&mods));
    let arrays = f.system_arrays();
    let max: u64 = arrays.iter().filter_map(|a| a.max_capacity).sum();
    s = s.row(if max > 0 {
        Row::new(
            "Most it takes",
            format!("{} (as the firmware declares it)", fmt::bytes(max)),
        )
        .hint("The most memory the board says it supports; firmware is sometimes wrong here.")
    } else {
        Row::missing("Most it takes", why)
    });
    let ecc: Vec<&str> = arrays.iter().filter_map(|a| a.correction).collect();
    s = s.row(match ecc.first() {
        Some(c) => Row::new("Error correction", (*c).to_string())
            .hint("ECC memory finds and fixes bit errors; most PCs have none."),
        None => Row::missing("Error correction", why),
    });
    let forms: Vec<&str> = {
        let mut v: Vec<&str> = filled.iter().filter_map(|m| m.form).collect();
        v.dedup();
        v
    };
    s = s.row(if forms.is_empty() {
        Row::missing("Form factor", why)
    } else {
        Row::new("Form factor", forms.join(", "))
            .hint("DIMM: desktop modules. SODIMM: the smaller laptop modules.")
    });
    for (n, a) in arrays.iter().enumerate().skip(1) {
        s = s.row(Row::new(
            format!("Memory array {}", n + 1),
            format!(
                "{}, {}",
                a.location.unwrap_or("unknown place"),
                fmt::count(a.slots.unwrap_or(0) as usize, "slot", "slots")
            ),
        ));
    }
    s
}

/// The modules, one table row per slot (filled or not), in two tables: what each is, then its
/// speed and maker. The serial numbers are identifying cells.
fn modules(f: &RamFacts) -> Vec<Section> {
    let slots = f.slots();
    if slots.is_empty() {
        let why = if f.has_table { NOT_REPORTED } else { NO_TABLE };
        return vec![Section::new("Modules").row(Row::missing("Modules", why))];
    }
    let nr = || "not reported".to_string();
    let name = |m: &Module, n: usize| m.slot.clone().unwrap_or_else(|| format!("Slot {}", n + 1));
    let mut what = Vec::new();
    let mut speed = Vec::new();
    let mut icons = Vec::new();
    let mut private = Vec::new();
    for (n, m) in slots.iter().enumerate() {
        icons.push(m.size.is_some().then(|| icon::MEMORY.to_string()));
        if m.size.is_none() {
            what.push(vec![
                name(m, n),
                m.bank.clone().unwrap_or_else(nr),
                "empty".into(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ]);
            speed.push(vec![
                name(m, n),
                "empty".into(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
            ]);
            continue;
        }
        what.push(vec![
            name(m, n),
            m.bank.clone().unwrap_or_else(nr),
            m.size.map(fmt::bytes).unwrap_or_else(nr),
            m.kind.map(String::from).unwrap_or_else(nr),
            m.form.map(String::from).unwrap_or_else(nr),
            m.rank.map(|r| r.to_string()).unwrap_or_else(nr),
            m.voltage.map(volts).unwrap_or_else(nr),
        ]);
        let mts = |v: Option<u32>| v.map(|s| format!("{s} MT/s")).unwrap_or_else(nr);
        if m.serial.is_some() {
            private.push((speed.len(), 5));
        }
        speed.push(vec![
            name(m, n),
            mts(m.configured_speed),
            mts(m.speed),
            maker(m).unwrap_or_else(nr),
            m.part_number.clone().unwrap_or_else(nr),
            m.serial.clone().unwrap_or_else(nr),
        ]);
    }
    // A number per filled slot, for sorting (an empty slot shows none).
    let filled = |key: &dyn Fn(&Module) -> Option<f64>| -> Vec<Option<f64>> {
        slots.iter().map(|m| m.size.and_then(|_| key(m))).collect()
    };
    let mut speed_table = Table::new(
        vec![
            Column::new("Slot"),
            Column::new("Speed")
                .right()
                .hint("The speed it runs at now."),
            Column::new("Rated")
                .right()
                .hint("The speed the module is made for (its standard profile)."),
            Column::new("Maker"),
            Column::new("Part number"),
            Column::new("Serial number"),
        ],
        speed,
    )
    .icons(icons.clone())
    .source(FIRMWARE)
    .column_keys(1, filled(&|m| m.configured_speed.map(f64::from)))
    .column_keys(2, filled(&|m| m.speed.map(f64::from)));
    for (r, c) in private {
        speed_table = speed_table.private_cell(r, c);
    }
    vec![
        Section::new("Modules").table(
            Table::new(
                vec![
                    Column::new("Slot"),
                    Column::new("Bank")
                        .hint("The board's name for the bank or channel the slot is on."),
                    Column::new("Size").right(),
                    Column::new("Type"),
                    Column::new("Form"),
                    Column::new("Ranks")
                        .right()
                        .hint("Sets of chips on the module that work in turn."),
                    Column::new("Voltage").right(),
                ],
                what,
            )
            .icons(icons)
            .source(FIRMWARE)
            .column_keys(2, filled(&|m| m.size.map(|b| b as f64)))
            .column_keys(5, filled(&|m| m.rank.map(f64::from)))
            .column_keys(6, filled(&|m| m.voltage.map(f64::from))),
        ),
        Section::new("Speed and maker").table(speed_table),
    ]
}

/// One filled module's every field.
fn module_section(m: &Module, n: usize) -> Section {
    let title = match &m.slot {
        Some(s) => format!("Module in {s}"),
        None => format!("Module {}", n + 1),
    };
    let row = |label: &str, v: Option<String>| match v {
        Some(v) => Row::new(label, v),
        None => Row::missing(label, NOT_REPORTED),
    };
    let width = match (m.total_width, m.data_width) {
        (Some(t), Some(d)) if t > d => Some(format!(
            "{t} bits ({d} data + {} for error correction)",
            t - d
        )),
        (_, Some(d)) => Some(format!("{d} bits")),
        (Some(t), None) => Some(format!("{t} bits")),
        (None, None) => None,
    };
    let mut s = Section::new(title)
        .row(row("Slot", m.slot.clone()).icon(icon::MEMORY))
        .row(row("Bank", m.bank.clone()))
        .row(row("Size", m.size.map(fmt::bytes)))
        .row(row("Type", m.kind.map(String::from)))
        .row(row(
            "Type detail",
            (!m.detail.is_empty()).then(|| m.detail.join(", ")),
        ).hint("Unbuffered: ordinary PC memory. Registered: server memory with a buffer chip."))
        .row(row("Form factor", m.form.map(String::from)))
        .row(row("Speed now", m.configured_speed.map(|v| speed_text(v, m.kind))).hint(
            "The speed the firmware set: MT/s are transfers per second, two per clock tick.",
        ))
        .row(row("Rated speed", m.speed.map(|v| speed_text(v, m.kind))).hint(
            "The speed the module is made for (a faster profile, XMP or EXPO, may be set in the firmware).",
        ))
        .row(row("Maker", maker(m)))
        .row(row("Part number", m.part_number.clone()))
        .row(match &m.serial {
            Some(v) => Row::new("Serial number", v.clone()).private(),
            None => Row::missing("Serial number", NOT_REPORTED),
        })
        .row(match &m.asset_tag {
            Some(v) => Row::new("Asset tag", v.clone()).private(),
            None => Row::missing("Asset tag", NOT_REPORTED),
        })
        .row(row("Ranks", m.rank.map(rank_text)))
        .row(row("Width", width))
        .row(row("Voltage", m.voltage.map(volts)))
        .row(row(
            "Voltage range",
            match (m.voltage_min, m.voltage_max) {
                (Some(a), Some(b)) if a != b => Some(format!("{} to {}", volts(a), volts(b))),
                (Some(a), _) | (None, Some(a)) => Some(volts(a)),
                (None, None) => None,
            },
        ));
    if let Some(t) = m.technology {
        s = s.row(Row::new("Technology", t));
    }
    if let Some(v) = &m.firmware {
        s = s.row(Row::new("Module firmware", v.clone()));
    }
    if let Some(p) = m.product_id {
        s = s.row(Row::new("Module product id", format!("{p:04X}")));
    }
    if let Some((b, i)) = m.controller_maker {
        s = s.row(Row::new(
            "Memory controller maker",
            jedec::name(None, Some((b, i))).unwrap_or_default(),
        ));
    }
    if let Some(((b, i), rev)) = m.pmic {
        s = s.row(
            Row::new(
                "Power chip (PMIC)",
                format!(
                    "{}, revision {rev:X}",
                    jedec::name(None, Some((b, i))).unwrap_or_default()
                ),
            )
            .hint("DDR5 modules carry their own power management chip."),
        );
    }
    if let Some(((b, i), rev)) = m.rcd {
        s = s.row(Row::new(
            "Clock driver (RCD)",
            format!(
                "{}, revision {rev:X}",
                jedec::name(None, Some((b, i))).unwrap_or_default()
            ),
        ));
    }
    s
}

/// What only a driver can read.
fn timings() -> Section {
    Section::new("Timings")
        .row(Row::missing("Timings", NEEDS_DRIVER).hint(
            "CAS latency, tRCD, tRP and tRAS are on the module's own chip (SPD) or in the memory controller: reading them needs a hardware driver. The firmware's table has none.",
        ))
        .row(Row::missing("XMP / EXPO profiles", NEEDS_DRIVER).hint(
            "Faster profiles stored on the module's chip.",
        ))
        .row(Row::missing("Made in", NEEDS_DRIVER))
        .row(Row::missing("Module temperature", NEEDS_DRIVER))
}

/// The address ranges the memory answers (type 19).
fn address_map(f: &RamFacts) -> Option<Section> {
    if f.mapped.is_empty() {
        return None;
    }
    let rows = f
        .mapped
        .iter()
        .map(|m| {
            vec![
                format!("{:#X}", m.start),
                format!("{:#X}", m.end),
                fmt::bytes(m.end.saturating_sub(m.start).saturating_add(1)),
                m.width.map_or("not reported".into(), |w| w.to_string()),
            ]
        })
        .collect();
    Some(
        Section::new("Address map").table(
            Table::new(
                vec![
                    Column::new("Start").right(),
                    Column::new("End").right(),
                    Column::new("Size").right(),
                    Column::new("Modules per row")
                        .right()
                        .hint("How many modules make up one row of the range (interleaving)."),
                ],
                rows,
            )
            .source(FIRMWARE)
            .column_keys(0, f.mapped.iter().map(|m| Some(m.start as f64)))
            .column_keys(1, f.mapped.iter().map(|m| Some(m.end as f64)))
            .column_keys(
                2,
                f.mapped
                    .iter()
                    .map(|m| Some(m.end.saturating_sub(m.start).saturating_add(1) as f64)),
            )
            .column_keys(3, f.mapped.iter().map(|m| m.width.map(f64::from))),
        ),
    )
}

/// The RAM page: usage live from `now`, the rest from the facts once read.
pub fn page(f: Got<'_, RamFacts>, now: Option<&Live>) -> Page {
    let mut sections = vec![usage(f, now)];
    match f.get() {
        Some(facts) => {
            sections.push(overview(facts));
            sections.extend(modules(facts));
            for (n, m) in facts.filled().iter().enumerate() {
                sections.push(module_section(m, n));
            }
            sections.push(timings());
            sections.extend(address_map(facts));
        }
        None => sections.push(
            Section::new("Slots and channels")
                .row(Row::missing("Slots", f.why()))
                .row(Row::missing("Modules", f.why())),
        ),
    }
    Page {
        id: "ram".into(),
        title: "RAM".into(),
        note: None,
        sections,
    }
}
