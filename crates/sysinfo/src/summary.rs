//! The Summary page: one block per category, enough to answer "what is this PC" at a glance,
//! each line a link to its category's page. And, until each category gets its own readers
//! (#77's next steps), that category's page from the same few facts.

use crate::cpu::{self, CpuFacts};
use crate::fmt;
use crate::live::{self, Live};
use crate::model::*;

/// The quick facts other categories give the Summary (registry and one system call each).
#[derive(Clone, Debug, Default)]
pub struct Basics {
    /// "Windows 11 Pro 64-bit (24H2, build 26100)".
    pub os: String,
    pub ram_total: Option<u64>,
    pub ram_free: Option<u64>,
    /// The board's maker and model.
    pub board: String,
    /// The PC's maker and model (the system, not the board).
    pub system: String,
    /// The firmware's vendor, version and date.
    pub bios: String,
    pub gpus: Vec<Device>,
    pub disks: Vec<Device>,
    pub optical: Vec<Device>,
}

/// A device the Summary lists, with its own icon's key ([`crate::model::icon`]).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub name: String,
    pub icon: Option<String>,
}

impl Device {
    pub fn new(name: impl Into<String>, icon: Option<String>) -> Device {
        Device {
            name: name.into(),
            icon,
        }
    }
}

/// What a category not built yet says in its place.
pub const LATER: &str = "read in a later step of System Info";
/// What the CPU's rows say while its facts are read.
pub const READING: &str = "reading...";
/// What they say when its reader failed.
pub const NOT_READ: &str = "couldn't be read (the log says why)";

/// What rows waiting for a slow reader (WMI) say when Windows didn't answer in time.
pub const TIMED_OUT: &str = "Windows didn't answer in time";

/// A category's facts as its pages have them: still being read, read, not read (its reader
/// failed, and the log says why), or not answered in time.
#[derive(Debug)]
pub enum Got<'a, T> {
    Reading,
    Read(&'a T),
    Failed,
    TimedOut,
}

impl<T> Clone for Got<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Got<'_, T> {}

impl<'a, T> Got<'a, T> {
    pub fn get(self) -> Option<&'a T> {
        match self {
            Got::Read(f) => Some(f),
            _ => None,
        }
    }

    /// What a row these facts fill says without them.
    pub fn why(self) -> &'static str {
        match self {
            Got::Failed => NOT_READ,
            Got::TimedOut => TIMED_OUT,
            Got::Reading | Got::Read(_) => READING,
        }
    }
}

/// The CPU's facts as the pages have them: still being read, read, or not read (its reader
/// failed, and the log says why).
#[derive(Clone, Copy, Debug)]
pub enum Cpu<'a> {
    Reading,
    Read(&'a CpuFacts),
    Failed,
}

impl<'a> Cpu<'a> {
    pub fn facts(self) -> Option<&'a CpuFacts> {
        match self {
            Cpu::Read(f) => Some(f),
            Cpu::Reading | Cpu::Failed => None,
        }
    }

    /// What a row the CPU's facts fill says without them.
    pub fn missing(self) -> &'static str {
        match self {
            Cpu::Failed => NOT_READ,
            Cpu::Reading | Cpu::Read(_) => READING,
        }
    }
}

fn rows_for(id: &str, b: &Basics, cpu: Cpu<'_>, now: Option<&Live>) -> Vec<Row> {
    // Live values that failed are none, except to the rows that would wait for them.
    let failed = now.is_some_and(|l| l.failed);
    let now = now.filter(|l| !l.failed);
    let or = |label: &str, v: &str, why: &str| {
        if v.is_empty() {
            Row::missing(label, why)
        } else {
            Row::new(label, v)
        }
    };
    match id {
        "os" => {
            let mut v = vec![or("Windows", &b.os, "not read")];
            if let Some(up) = now.and_then(|l| l.uptime_s) {
                v.push(Row::new("Running for", live::uptime(up)));
            }
            v
        }
        "cpu" => match cpu.facts() {
            Some(f) => cpu::summary(f),
            None => vec![Row::missing("Processor", cpu.missing())],
        },
        "ram" => ram_rows(b, cpu, now),
        "motherboard" => vec![
            or("Board", &b.board, "the firmware doesn't say"),
            or("System", &b.system, "the firmware doesn't say"),
            or("BIOS/UEFI", &b.bios, "the firmware doesn't say"),
        ],
        "graphics" => graphics_rows(b, now),
        "storage" => {
            let mut v: Vec<Row> = b
                .disks
                .iter()
                .map(|d| device_row("Drive", d, icon::DISK))
                .collect();
            if v.is_empty() {
                v.push(Row::missing("Drive", "none found"));
            }
            for vol in now.map_or(&[][..], |l| &l.volumes[..]) {
                let icon = icon::volume(&vol.letter, vol.kind);
                if let Some(why) = vol.missing {
                    v.push(Row::missing(vol.letter.clone(), why.text()).icon(icon));
                    continue;
                }
                let (text, used) = live::volume(vol);
                let label = match (vol.label.is_empty(), vol.file_system.is_empty()) {
                    (true, true) => vol.letter.clone(),
                    (true, false) => format!("{} ({})", vol.letter, vol.file_system),
                    (false, true) => format!("{} {}", vol.letter, vol.label),
                    (false, false) => format!("{} {} ({})", vol.letter, vol.label, vol.file_system),
                };
                v.push(Row::new(label, text).bar(used).icon(icon));
            }
            v
        }
        "optical" if b.optical.is_empty() => vec![Row::new("Drives", "none")],
        "optical" => b
            .optical
            .iter()
            .map(|d| device_row("Drive", d, icon::CDROM))
            .collect(),
        "network" => match now {
            Some(l) if !l.nets.is_empty() => l
                .nets
                .iter()
                .map(|n| {
                    Row::new(
                        n.alias.clone(),
                        format!(
                            "{}: {} link, receiving {}, sending {}",
                            n.description,
                            live::link(n.link_bps),
                            live::rate(n.receive),
                            live::rate(n.send)
                        ),
                    )
                    // The adapter's own icon; its class's when the device isn't known.
                    .icon(
                        n.device
                            .as_deref()
                            .map_or(icon::NET.to_string(), icon::device),
                    )
                })
                .collect(),
            Some(_) => vec![Row::new("Connections", "none is up")],
            None => vec![Row::missing(
                "Connections",
                if failed { NOT_READ } else { READING },
            )],
        },
        _ => vec![Row::missing("Details", LATER)],
    }
}

/// Memory: how much, how much in use now, and the modules.
fn ram_rows(b: &Basics, cpu: Cpu<'_>, now: Option<&Live>) -> Vec<Row> {
    let mut v = vec![match b.ram_total {
        Some(t) => Row::new("Installed", fmt::bytes(round_gb(t))),
        None => Row::missing("Installed", "not read"),
    }];
    match now.and_then(|l| l.memory) {
        Some(m) => {
            let (text, f) = live::share(m.total.saturating_sub(m.available), m.total);
            v.push(Row::new("In use", text).bar(f).hint(
                "Memory programs and Windows use now, of what Windows can use (some is kept by the hardware).",
            ));
            v.push(Row::new(
                "Available",
                fmt::bytes(live::round_tenth(m.available)),
            ));
            let (text, f) = live::share(m.committed, m.commit_limit);
            v.push(Row::new("Committed", text).bar(f).hint(
                "Memory promised to programs, of the most Windows can promise: memory plus the page file.",
            ));
        }
        None => {
            if let (Some(t), Some(free)) = (b.ram_total, b.ram_free) {
                let (text, f) = live::share(t.saturating_sub(free), t);
                v.push(Row::new("In use", text).bar(f));
            }
        }
    }
    v.push(match cpu.facts() {
        None => Row::missing("Modules and speed", cpu.missing()),
        Some(c) => modules_row(&c.modules),
    });
    v
}

/// "2 x 32 GB DDR5, 4800 MT/s (rated 5600 MT/s)", from the firmware's modules.
pub fn modules_row(modules: &[crate::smbios::Module]) -> Row {
    let filled: Vec<_> = modules.iter().filter(|m| m.size.is_some()).collect();
    if filled.is_empty() {
        return Row::missing("Modules and speed", "the firmware doesn't say");
    }
    let mut sizes: Vec<(u64, Option<&str>, usize)> = Vec::new();
    for m in &filled {
        let size = m.size.unwrap_or(0);
        match sizes
            .iter_mut()
            .find(|(s, k, _)| *s == size && *k == m.kind)
        {
            Some(e) => e.2 += 1,
            None => sizes.push((size, m.kind, 1)),
        }
    }
    let mut parts: Vec<String> = sizes
        .iter()
        .map(|(s, k, n)| {
            let k = k.map_or(String::new(), |k| format!(" {k}"));
            format!("{n} x {}{k}", fmt::bytes(*s))
        })
        .collect();
    let speed = filled.iter().filter_map(|m| m.configured_speed).max();
    let rated = filled.iter().filter_map(|m| m.speed).max();
    match (speed, rated) {
        (Some(s), Some(r)) if r > s => parts.push(format!("{s} MT/s (rated {r} MT/s)")),
        (Some(s), _) | (None, Some(s)) => parts.push(format!("{s} MT/s")),
        (None, None) => {}
    }
    Row::new("Modules and speed", parts.join(", "))
        .hint("From the firmware's table of memory slots (SMBIOS). MT/s: transfers per second.")
}

/// Each display adapter, with its load and memory while System Info watches them.
fn graphics_rows(b: &Basics, now: Option<&Live>) -> Vec<Row> {
    let gpus = now.map_or(&[][..], |l| &l.gpus[..]);
    let mut v = Vec::new();
    for d in &b.gpus {
        v.push(device_row("Adapter", d, icon::DISPLAY));
        // The live values of the adapter of that name (Windows 10 on).
        if let Some(g) = gpus.iter().find(|g| g.name == d.name) {
            v.extend(gpu_rows(g));
        }
    }
    // Adapters only the live sample knows by name.
    for g in gpus
        .iter()
        .filter(|g| !b.gpus.iter().any(|d| d.name == g.name))
    {
        v.push(Row::new("Adapter", g.name.clone()).icon(icon::DISPLAY));
        v.extend(gpu_rows(g));
    }
    if v.is_empty() {
        v.push(Row::missing("Adapter", "none found"));
    }
    v
}

pub(crate) fn gpu_rows(g: &live::Gpu) -> Vec<Row> {
    let mut v = Vec::new();
    if let Some(l) = g.load {
        v.push(
            Row::new("Load", format!("{l:.0} %"))
                .bar(l as f32 / 100.0)
                .hint("Its busiest engine (3D, video, copy...), over the last second."),
        );
    }
    match (g.dedicated_used, g.dedicated_total) {
        (Some(u), Some(t)) if t > 0 => {
            let (text, f) = live::share(u, t);
            v.push(
                Row::new("Dedicated memory", text)
                    .bar(f)
                    .hint("The adapter's own memory."),
            );
        }
        (None, Some(t)) if t > 0 => {
            v.push(Row::new(
                "Dedicated memory",
                fmt::bytes(live::round_tenth(t)),
            ));
        }
        _ => {}
    }
    match (g.shared_used, g.shared_total) {
        (Some(u), Some(t)) if t > 0 => {
            let (text, f) = live::share(u, t);
            v.push(
                Row::new("Shared memory", text)
                    .bar(f)
                    .hint("The PC's memory the adapter may borrow."),
            );
        }
        (Some(u), _) => v.push(Row::new(
            "Shared memory",
            format!("{} in use", fmt::bytes(live::round_tenth(u))),
        )),
        _ => {}
    }
    v.push(match g.temperature {
        Some(c) => Row::new("Temperature", format!("{c:.0} °C")),
        None => Row::missing("Temperature", "not reported by its driver"),
    });
    v
}

/// A device's row, with its own icon, else its class's.
fn device_row(label: &str, d: &Device, class: &str) -> Row {
    Row::new(label, d.name.clone()).icon(d.icon.clone().unwrap_or_else(|| class.to_string()))
}

/// Bytes Windows reports as installed memory, rounded to the GB the modules add up to
/// (Windows keeps some for the hardware).
pub(crate) fn round_gb(b: u64) -> u64 {
    let gb = 1u64 << 30;
    b.div_ceil(gb).saturating_mul(gb)
}

/// The categories, by id and title, in the page list's order (nav.rs).
pub const CATEGORIES: &[(&str, &str)] = &[
    ("os", "Operating System"),
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("motherboard", "Motherboard"),
    ("graphics", "Graphics"),
    ("storage", "Storage"),
    ("optical", "Optical Drives"),
    ("audio", "Audio"),
    ("peripherals", "Peripherals"),
    ("network", "Network"),
];

/// The Summary page, with the CPU's facts as far as they are read.
pub fn page(b: &Basics, cpu: Cpu<'_>, now: Option<&Live>) -> Page {
    let mut sections: Vec<Section> = CATEGORIES
        .iter()
        .map(|(id, title)| Section {
            title: (*title).to_string(),
            icon: Some((*id).to_string()),
            items: rows_for(id, b, cpu, now)
                .into_iter()
                .map(|r| Item::Row(r.link(*id)))
                .collect(),
            ..Section::default()
        })
        .collect();
    // A laptop's battery: no category of its own yet.
    if let Some(bat) = now.and_then(|l| l.battery)
        && let Some(p) = bat.percent
    {
        let state = match (bat.charging, bat.on_ac) {
            (true, _) => "charging",
            (false, true) => "plugged in",
            (false, false) => "on battery",
        };
        sections.push(
            Section::new("Battery")
                .row(Row::new("Charge", format!("{p} % ({state})")).bar(p as f32 / 100.0))
                .row(Row::missing("Wear", LATER)),
        );
    }
    Page {
        id: "summary".into(),
        title: "Summary".into(),
        note: None,
        sections,
    }
}

/// A category not built yet: its Summary lines, and what comes next.
pub fn interim_page(id: &str, b: &Basics, cpu: Cpu<'_>, now: Option<&Live>) -> Page {
    let title = CATEGORIES
        .iter()
        .find(|(i, _)| *i == id)
        .map_or(id, |(_, t)| t);
    let mut s = Section::new("Overview");
    for r in rows_for(id, b, cpu, now) {
        s = s.row(r);
    }
    s = s.row(Row::missing("Every detail", LATER));
    Page {
        id: id.into(),
        title: title.to_string(),
        note: None,
        sections: vec![s],
    }
}
