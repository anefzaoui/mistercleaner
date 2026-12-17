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

fn rows_for(id: &str, b: &Basics, cpu: Option<&CpuFacts>, now: Option<&Live>) -> Vec<Row> {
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
        "cpu" => match cpu {
            Some(f) => cpu::summary(f),
            None => vec![Row::missing("Processor", READING)],
        },
        "ram" => ram_rows(b, cpu, now),
        "motherboard" => vec![
            or("Board", &b.board, "the firmware doesn't say"),
            or("System", &b.system, "the firmware doesn't say"),
            or("BIOS/UEFI", &b.bios, "the firmware doesn't say"),
        ],
        "graphics" if b.gpus.is_empty() => vec![Row::missing("Adapter", "none found")],
        "graphics" => b
            .gpus
            .iter()
            .map(|g| device_row("Adapter", g, icon::DISPLAY))
            .collect(),
        "storage" if b.disks.is_empty() => vec![Row::missing("Drive", "none found")],
        "storage" => b
            .disks
            .iter()
            .map(|d| device_row("Drive", d, icon::DISK))
            .collect(),
        "optical" if b.optical.is_empty() => vec![Row::new("Drives", "none")],
        "optical" => b
            .optical
            .iter()
            .map(|d| device_row("Drive", d, icon::CDROM))
            .collect(),
        _ => vec![Row::missing("Details", LATER)],
    }
}

/// Memory: how much, how much in use now, and the modules.
fn ram_rows(b: &Basics, cpu: Option<&CpuFacts>, now: Option<&Live>) -> Vec<Row> {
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
    v.push(match cpu {
        None => Row::missing("Modules and speed", READING),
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

/// A device's row, with its own icon, else its class's.
fn device_row(label: &str, d: &Device, class: &str) -> Row {
    Row::new(label, d.name.clone()).icon(d.icon.clone().unwrap_or_else(|| class.to_string()))
}

/// Bytes Windows reports as installed memory, rounded to the GB the modules add up to
/// (Windows keeps some for the hardware).
fn round_gb(b: u64) -> u64 {
    let gb = 1u64 << 30;
    b.div_ceil(gb) * gb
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

/// The Summary page; `cpu` is None while the CPU's facts are read.
pub fn page(b: &Basics, cpu: Option<&CpuFacts>, now: Option<&Live>) -> Page {
    let mut sections: Vec<Section> = CATEGORIES
        .iter()
        .map(|(id, title)| Section {
            title: (*title).to_string(),
            icon: Some((*id).to_string()),
            items: rows_for(id, b, cpu, now)
                .into_iter()
                .map(|r| Item::Row(r.link(*id)))
                .collect(),
        })
        .collect();
    Page {
        id: "summary".into(),
        title: "Summary".into(),
        sections,
    }
}

/// A category not built yet: its Summary lines, and what comes next.
pub fn interim_page(id: &str, b: &Basics, cpu: Option<&CpuFacts>, now: Option<&Live>) -> Page {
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
        sections: vec![s],
    }
}
