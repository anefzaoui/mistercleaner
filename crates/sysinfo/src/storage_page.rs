//! The Storage page (#77), from storage.rs's snapshot: an overview of every drive and volume
//! with its space, then a section for each drive (health, temperature, work, what it is, its
//! partitions, its SMART attributes) and for each volume.
//!
//! Identifying values, hidden with "Hide identifying details": serial numbers, disk ids, volume
//! serials and ids, volume labels, mount folders and pools' names. A section's title can't be
//! hidden, so it never holds one.

use crate::live::{self, DriveKind};
use crate::model::*;
use crate::os::{WmiError, bitlocker_text};
use crate::pci;
use crate::storage::*;
use crate::storage_decode::{Attribute, Layout, Partition, PartitionKind, Rotation, Style};
use crate::summary::{Got, TIMED_OUT};
use crate::{fmt, summary};

/// Sizes the page leaves unsaid: the gaps partition tools leave between partitions.
const GAP: u64 = 2 << 20;

fn size(n: u64) -> String {
    fmt::bytes(live::round_tenth(n))
}

/// "1000204886016" as "1,000,204,886,016".
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A row with the fact's text, or why there is none.
fn fact<T>(label: &str, f: &Fact<T>, text: impl FnOnce(&T) -> String) -> Row {
    match f {
        Ok(v) => Row::new(label, text(v)),
        Err(why) => Row::missing(label, why.text()),
    }
}

/// `f`'s own value, where the drive may leave it out.
fn part<T, U>(f: &Fact<T>, get: impl FnOnce(&T) -> Option<U>) -> Fact<U> {
    f.as_ref()
        .map_err(|&w| w)
        .and_then(|v| get(v).ok_or(Why::NotGiven))
}

fn private(r: Row) -> Row {
    if r.missing { r } else { r.private() }
}

/// `STORAGE_BUS_TYPE` in words.
pub fn bus_name(b: u32) -> &'static str {
    match b {
        1 => "SCSI",
        2 => "ATAPI",
        bus::ATA => "ATA (parallel)",
        4 => "FireWire",
        5 => "SSA",
        6 => "Fibre Channel",
        bus::USB => "USB",
        bus::RAID => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        bus::SATA => "SATA",
        12 => "SD card",
        13 => "MMC (built-in flash)",
        bus::VIRTUAL => "virtual",
        bus::VIRTUAL_FILE => "virtual disk file",
        bus::SPACES => "Storage Spaces",
        bus::NVME => "NVMe",
        18 => "storage-class memory",
        19 => "UFS (built-in flash)",
        _ => "unknown",
    }
}

/// "NVMe solid-state drive", "Hard disk", "Virtual disk"...
fn kind(f: &DriveFacts) -> Fact<String> {
    let d = f.descriptor.as_ref().map_err(|&w| w)?;
    let spins = match f.ata.as_ref().ok().and_then(|a| a.rotation) {
        Some(r) => Some(r != Rotation::None),
        None => f.seek_penalty.ok(),
    };
    Ok(match (d.bus, spins) {
        (bus::VIRTUAL | bus::VIRTUAL_FILE, _) => "Virtual disk".into(),
        (bus::SPACES, _) => "Storage Spaces disk".into(),
        (12 | 13 | 19, _) => bus_name(d.bus).into(),
        (bus::NVME, _) => "NVMe solid-state drive".into(),
        (_, _) if d.removable => "Removable drive".into(),
        (bus::USB, Some(true)) => "USB hard disk".into(),
        (bus::USB, Some(false)) => "USB solid-state drive".into(),
        (_, Some(true)) => "Hard disk".into(),
        (_, Some(false)) => "Solid-state drive".into(),
        (b, None) => format!("{} drive", bus_name(b)),
    })
}

/// "Drive 0: ACME NV1 1TB".
fn title(d: &Drive) -> String {
    let name = model(d).unwrap_or_else(|| "unnamed".into());
    match d.facts.number {
        Ok(n) => format!("Drive {n}: {name}"),
        Err(_) => format!("Drive: {name}"),
    }
}

/// The model: the drive's own record of it, else the class driver's, else Windows' name.
fn model(d: &Drive) -> Option<String> {
    let f = &d.facts;
    let own = f.nvme.as_ref().ok().and_then(|i| i.model.clone());
    own.or_else(|| f.ata.as_ref().ok().and_then(|i| i.model.clone()))
        .or_else(|| {
            let i = f.descriptor.as_ref().ok()?;
            match (&i.vendor, &i.model) {
                (Some(v), Some(m)) if !m.starts_with(v.as_str()) && v != "ATA" => {
                    Some(format!("{v} {m}"))
                }
                (_, m) => m.clone(),
            }
        })
        .or_else(|| d.device.name.as_deref().map(crate::board::clean))
        .filter(|s| !s.is_empty())
}

/// A partition type in words.
fn partition_kind(k: PartitionKind) -> String {
    match k {
        PartitionKind::Gpt(g) => match g {
            0xC12A7328_F81F_11D2_BA4B_00A0C93EC93B => "EFI system",
            0xE3C9E316_0B5C_4DB8_817D_F92DF00215AE => "Microsoft reserved",
            0xEBD0A0A2_B9E5_4433_87C0_68B6B72699C7 => "Basic data",
            0xDE94BBA4_06D1_4D40_A16A_BFD50179D6AC => "Windows recovery",
            0x5808C8AA_7E8F_42E0_85D2_E1E90434CFB3 => "Dynamic disk's records",
            0xAF9B60A0_1431_4F62_BC68_3311714A69AD => "Dynamic disk's data",
            0xE75CAF8F_F680_4CEE_AFA3_B001E56EFC2D => "Storage Spaces",
            0x21686148_6449_6E6F_744E_656564454649 => "BIOS boot",
            0x0FC63DAF_8483_4772_8E79_3D69D8477DE4 => "Linux data",
            0x0657FD6D_A4AB_43C4_84E5_0933C84B4F4F => "Linux swap",
            0xE6D6D379_F507_44C2_A23C_238F2A3DF928 => "Linux LVM",
            0xA19D880F_05FC_4D3B_A006_743F0F84911E => "Linux RAID",
            0xCA7D7CCB_63ED_4C53_861C_1742536059CC => "Linux encrypted",
            0x48465300_0000_11AA_AA11_00306543ECAC => "Apple HFS+",
            0x7C3457EF_0000_11AA_AA11_00306543ECAC => "Apple APFS",
            _ => "Another system's",
        }
        .into(),
        PartitionKind::Mbr(t) => match t {
            0x01 | 0x04 | 0x06 | 0x0E => "FAT",
            0x05 | 0x0F => "Extended (holds others)",
            0x07 => "NTFS or exFAT",
            0x0B | 0x0C => "FAT32",
            0x27 => "Windows recovery",
            0x42 => "Dynamic disk",
            0x82 => "Linux swap",
            0x83 => "Linux data",
            0x8E => "Linux LVM",
            0xEE => "Protects a GPT",
            0xEF => "EFI system",
            t => return format!("Type 0x{t:02X}"),
        }
        .into(),
    }
}

/// Whether the partition only holds others, whose sizes count already.
fn container(p: &Partition) -> bool {
    matches!(p.kind, PartitionKind::Mbr(0x05 | 0x0F))
}

fn dynamic(l: &Layout) -> bool {
    l.partitions.iter().any(|p| {
        matches!(
            p.kind,
            PartitionKind::Mbr(0x42)
                | PartitionKind::Gpt(
                    0x5808C8AA_7E8F_42E0_85D2_E1E90434CFB3 | 0xAF9B60A0_1431_4F62_BC68_3311714A69AD
                )
        )
    })
}

/// The volumes with a part in partition `p` of drive `disk`.
fn volumes_in<'a>(volumes: &'a [Volume], disk: u32, p: &Partition) -> Vec<&'a Volume> {
    let end = p.offset.saturating_add(p.length);
    volumes
        .iter()
        .filter(|v| {
            v.extents.as_ref().is_ok_and(|e| {
                e.iter()
                    .any(|x| x.disk == disk && x.offset >= p.offset && x.offset < end)
            })
        })
        .collect()
}

/// The space used and there is in the volumes that are on drive `disk` alone, and whether one
/// of its volumes is on other drives too.
fn drive_space(volumes: &[Volume], disk: u32) -> (Option<(u64, u64)>, bool) {
    let mut sum: Option<(u64, u64)> = None;
    let mut spans = false;
    for v in volumes {
        let here = v
            .extents
            .as_ref()
            .is_ok_and(|e| e.iter().any(|x| x.disk == disk));
        if here && v.drives() > 1 {
            spans = true;
        } else if here && let Ok(s) = v.space {
            let (used, total) = sum.unwrap_or((0, 0));
            sum = Some((used.saturating_add(s.used()), total.saturating_add(s.total)));
        }
    }
    (sum, spans)
}

/// The drive's space in use, of its whole size, with its bar.
fn space_row(d: &Drive, volumes: &[Volume]) -> Row {
    let label = "Space used";
    let (Ok(disk), Ok(capacity)) = (d.facts.number, d.facts.size) else {
        let why = d.facts.size.err().or(d.facts.number.err());
        return Row::missing(label, why.unwrap_or(Why::NotGiven).text());
    };
    let row = match drive_space(volumes, disk) {
        (Some((used, _)), false) => {
            let (text, share) = live::share(used, capacity);
            Row::new(label, text).bar(share)
        }
        (Some((used, _)), true) => Row::new(
            label,
            format!("{}, and a part of a volume on several drives", size(used)),
        ),
        (None, true) => Row::missing(label, "its volume is on several drives: see the volume"),
        (None, false) => Row::missing(label, "no volume on it that Windows has open"),
    };
    row.hint("By the files on the volumes Windows has open. Recovery and other system partitions aren't counted.")
}

/// One word for how the drive is, and what is wrong; or why nobody knows.
pub fn health(f: &DriveFacts) -> Fact<String> {
    let mut failing: Vec<String> = Vec::new();
    let mut watch: Vec<String> = Vec::new();
    let mut known = false;
    if let Ok(h) = &f.health {
        known = true;
        for (bit, what) in [
            (1, "its spare blocks are running out"),
            (4, "it became unreliable after many errors"),
            (8, "it turned read-only to protect its data"),
            (16, "its backup power failed"),
        ] {
            if h.warnings & bit != 0 {
                failing.push(what.into());
            }
        }
        if h.warnings & 2 != 0 {
            watch.push("its temperature is outside its limits".into());
        }
        if h.used >= 100 {
            watch.push("it is past its rated life".into());
        }
        if h.media_errors > 0 {
            watch.push(format!(
                "{} its data couldn't be read back whole",
                times(h.media_errors)
            ));
        }
    }
    if let Ok(s) = &f.smart {
        known = true;
        if s.fails {
            failing.push("it expects to break down soon".into());
        }
        for (id, what) in [
            (5, "sectors replaced"),
            (197, "sectors waiting to be replaced"),
            (198, "sectors that can't be read"),
        ] {
            let n = raw(&s.attributes, id).map_or(0, |r| r & 0xFFFF_FFFF);
            if n > 0 {
                watch.push(format!("{} {what}", grouped(n)));
            }
        }
    }
    if !known {
        // The reason of the record this kind of drive has.
        return Err(match (&f.health, &f.smart) {
            (Err(h), _) if *h != Why::NotGiven => *h,
            (_, Err(s)) => *s,
            _ => Why::NotGiven,
        });
    }
    Ok(if !failing.is_empty() {
        failing.extend(watch);
        format!("Failing: {}. Back up its files now", failing.join(", "))
    } else if !watch.is_empty() {
        format!("Watch it: {}", watch.join(", "))
    } else {
        "Good".into()
    })
}

fn times(n: u64) -> String {
    match n {
        1 => "once".into(),
        n => format!("{} times", grouped(n)),
    }
}

fn raw(a: &[Attribute], id: u8) -> Option<u64> {
    a.iter().find(|a| a.id == id).map(|a| a.raw)
}

/// "6,543 hours (273 days)".
fn hours(h: u64) -> String {
    let days = h / 24;
    match days {
        0 => format!("{} h", grouped(h)),
        1 => format!("{} h (1 day)", grouped(h)),
        d => format!("{} h ({} days)", grouped(h), grouped(d)),
    }
}

/// What the drive said of its temperature: now, else once when the page opened.
fn temperature_row(d: &Drive) -> Row {
    let label = "Temperature";
    let once = |t: i16| Row::new(label, format!("{t} °C when this page opened"));
    let f = &d.facts;
    match &d.temperature {
        Ok(t) => {
            let mut s = format!("{} °C", t.now);
            if !t.others.is_empty() {
                let others: Vec<String> = t.others.iter().map(|o| format!("{o} °C")).collect();
                s.push_str(&format!(" (other sensors: {})", others.join(", ")));
            }
            Row::new(label, s)
        }
        Err(why) => {
            let log = f.health.as_ref().ok().and_then(|h| h.temperature);
            // Attribute 194 (else 190) keeps it in its lowest byte.
            let smart = f.smart.as_ref().ok().and_then(|s| {
                let r = raw(&s.attributes, 194).or(raw(&s.attributes, 190))?;
                Some((r & 0xFF) as i16).filter(|t| (1..=120).contains(t))
            });
            match log.or(smart) {
                Some(t) if *why != Why::Asleep => once(t),
                _ => Row::missing(label, why.text()),
            }
        }
    }
    .hint("As the drive measures it, read again every few seconds; a hard disk's only after it worked, so it can go to sleep.")
}

/// Its limits, when it gives any.
fn limits_row(d: &Drive) -> Option<Row> {
    let nvme = d.facts.nvme.as_ref().ok();
    let t = d.temperature.as_ref().ok();
    let warning = nvme
        .and_then(|n| n.warning)
        .or_else(|| t.and_then(|t| t.warning));
    let critical = nvme
        .and_then(|n| n.critical)
        .or_else(|| t.and_then(|t| t.critical));
    let text = match (warning, critical) {
        (Some(w), Some(c)) => format!("warns at {w} °C, critical at {c} °C"),
        (Some(w), None) => format!("warns at {w} °C"),
        (None, Some(c)) => format!("critical at {c} °C"),
        (None, None) => return None,
    };
    Some(Row::new("Temperature limits", text))
}

/// The link between the drive and the PC.
fn speed_row(d: &Drive) -> Row {
    let label = "Link speed";
    let sata = |g: u8| match g {
        1 => "1.5 Gb/s",
        2 => "3 Gb/s",
        _ => "6 Gb/s",
    };
    let f = &d.facts;
    let b = f.descriptor.as_ref().map_or(0, |i| i.bus);
    if b == bus::NVME {
        let link = |(speed, lanes): (u32, u32)| {
            Some(format!("{} x{}", pci::link_speed(speed)?, lanes.min(64)))
        };
        let now = d.device.link.and_then(link);
        let most = d.device.link_max.filter(|m| Some(*m) != d.device.link);
        return match (now, most.and_then(link)) {
            (Some(n), Some(m)) => Row::new(label, format!("{n}, at most {m}")),
            (Some(n), None) => Row::new(label, n),
            _ => Row::missing(label, "not given by Windows for its controller"),
        }
        .hint("The drive's PCI Express lanes and their speed. Windows may slow the link while the drive rests.");
    }
    if let Ok(a) = &f.ata {
        return match (a.speed, a.speed_max) {
            (Some(n), Some(m)) if m > n => {
                Row::new(label, format!("SATA {}, at most {}", sata(n), sata(m)))
            }
            (Some(n), _) => Row::new(label, format!("SATA {}", sata(n))),
            (None, Some(m)) => Row::new(label, format!("SATA, at most {}", sata(m))),
            (None, None) => Row::missing(label, Why::NotGiven.text()),
        };
    }
    match (&f.descriptor, &f.ata) {
        (Err(w), _) => Row::missing(label, w.text()),
        (Ok(_), Err(w)) if matches!(b, bus::ATA | bus::SATA | bus::RAID) => {
            Row::missing(label, w.text())
        }
        _ => Row::missing(
            label,
            format!("not given by Windows for a {} drive", bus_name(b)),
        ),
    }
}

fn activity_rows(d: &Drive) -> Vec<Row> {
    let mut v = vec![
        fact("Reading", &d.activity, |a| live::rate(a.read)),
        fact("Writing", &d.activity, |a| live::rate(a.written)),
    ];
    let busy = part(&d.activity, |a| a.busy);
    let mut row = fact("Busy", &busy, |b| format!("{b:.0} %"))
        .hint("How much of the last second the drive had something to do.");
    if let Ok(b) = busy {
        row = row.bar((b / 100.0) as f32);
    }
    v.push(row);
    v.push(
        fact("Queue", &part(&d.activity, |a| a.queue), |q| {
            fmt::count(*q as usize, "request", "requests")
        })
        .hint("Reads and writes waiting or in progress now."),
    );
    v
}

/// The health log's counters (NVMe), or the same facts from SMART attributes.
fn wear_rows(f: &DriveFacts) -> Vec<Row> {
    let mut v = Vec::new();
    if let Ok(h) = &f.health {
        let share = |n: u8| f32::from(n) / 100.0;
        v.push(
            Row::new("Rated life used", format!("{} %", h.used))
                .bar(share(h.used))
                .hint("The maker's estimate of the wear so far. A drive can go on past 100 %."),
        );
        v.push(
            Row::new(
                "Spare blocks",
                format!("{} % left (warns below {} %)", h.spare, h.spare_threshold),
            )
            .bar(share(h.spare))
            .hint("Kept to replace blocks that wear out."),
        );
        v.push(Row::new("Powered on for", hours(h.power_on_hours)));
        v.push(Row::new("Power cycles", grouped(h.power_cycles)));
        v.push(Row::new("Read in its life", size(h.read)));
        v.push(Row::new("Written in its life", size(h.written)));
        v.push(
            Row::new("Unsafe shutdowns", grouped(h.unsafe_shutdowns))
                .hint("How often power went away without the drive being told first."),
        );
        v.push(
            Row::new("Data errors", grouped(h.media_errors))
                .hint("How often stored data couldn't be read back whole."),
        );
        return v;
    }
    match &f.smart {
        Ok(s) if !s.attributes.is_empty() => {
            // Some makers keep minutes or more in the upper bytes: the hours are the low four.
            let low = |id| raw(&s.attributes, id).map(|r| r & 0xFFFF_FFFF);
            let or = |label: &str, v: Option<String>| match v {
                Some(v) => Row::new(label, v),
                None => Row::missing(label, Why::NotGiven.text()),
            };
            v.push(or("Powered on for", low(9).map(hours)));
            v.push(or("Power cycles", low(12).map(grouped)));
        }
        other => {
            let why = match (&f.health, other) {
                (Err(h), _) if *h != Why::NotGiven => *h,
                (_, Err(s)) => *s,
                _ => Why::NotGiven,
            };
            v.push(Row::missing("Powered on for", why.text()));
            v.push(Row::missing("Power cycles", why.text()));
        }
    }
    v
}

fn style_rows(f: &DriveFacts) -> Vec<Row> {
    let style = fact("Partition style", &f.layout, |l| {
        let s = match l.style {
            Style::Gpt(_) => "GPT",
            Style::Mbr(_) => "MBR",
            Style::Raw => "none (no partition table)",
        };
        if dynamic(l) {
            format!("{s}, dynamic disk")
        } else {
            s.into()
        }
    })
    .hint("How the drive's list of partitions is kept. GPT is the newer one; MBR ends at 2 TB.");
    let id = part(&f.layout, |l| match &l.style {
        Style::Gpt(id) => Some(id.clone()),
        Style::Mbr(n) => Some(format!("{n:08X}")),
        Style::Raw => None,
    });
    let mut v = vec![style, private(fact("Disk id", &id, String::clone))];
    if let (Ok(l), Ok(capacity)) = (&f.layout, f.size)
        && l.style != Style::Raw
        && !l.cut
    {
        let taken: u64 = l
            .partitions
            .iter()
            .filter(|p| !container(p))
            .fold(0, |a, p| a.saturating_add(p.length));
        let free = capacity.saturating_sub(taken);
        v.push(
            Row::new(
                "Unallocated",
                if free < GAP {
                    "none".into()
                } else {
                    size(free)
                },
            )
            .hint("Space in no partition."),
        );
    }
    v
}

/// The drive's partitions, with the space of the volume in each.
fn partitions(d: &Drive, volumes: &[Volume]) -> Option<Table> {
    let (Ok(l), Ok(disk)) = (&d.facts.layout, d.facts.number) else {
        return None;
    };
    if l.partitions.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    let mut keys: Vec<[Option<f64>; 7]> = Vec::new();
    let mut icons = Vec::new();
    for p in &l.partitions {
        let inside = if container(p) {
            Vec::new()
        } else {
            volumes_in(volumes, disk, p)
        };
        let one = match inside.as_slice() {
            [v] => Some(*v),
            _ => None,
        };
        // Space is a volume's: known here when the volume is in this partition alone.
        let space = match one {
            Some(v) if v.extents.as_ref().is_ok_and(|e| e.len() == 1) => v.space,
            Some(_) => Err(Why::NotGiven),
            None => Err(Why::NotMounted),
        };
        let gap = match (one, space) {
            (_, Ok(_)) => String::new(),
            (Some(v), Err(Why::NotGiven)) if v.extents.as_ref().is_ok_and(|e| e.len() > 1) => {
                "not shown: its volume has more than one part".into()
            }
            (Some(_), Err(why)) => format!("not shown: {}", why.text()),
            (None, Err(_)) => "not a volume Windows uses".into(),
        };
        let cell = |f: &dyn Fn(Space) -> String| space.map_or_else(|_| gap.clone(), f);
        let letters: Vec<&str> = inside.iter().filter_map(|v| v.letter()).collect();
        let share = |s: Space| s.used() as f64 * 100.0 / s.total.max(1) as f64;
        rows.push(vec![
            if p.number == 0 {
                "none".into()
            } else {
                p.number.to_string()
            },
            if p.active {
                format!("{}, active", partition_kind(p.kind))
            } else {
                partition_kind(p.kind)
            },
            if letters.is_empty() {
                "none".into()
            } else {
                letters.join(" ")
            },
            match one.map(|v| &v.info) {
                Some(Ok(i)) if !i.file_system.is_empty() => i.file_system.clone(),
                Some(Ok(_)) => "not recognised by Windows".into(),
                Some(Err(why)) => format!("not shown: {}", why.text()),
                None => "not a volume Windows uses".into(),
            },
            size(p.length),
            cell(&|s| size(s.used())),
            cell(&|s| size(s.free)),
            cell(&|s| format!("{:.0} %", share(s))),
            size(p.offset),
        ]);
        let s = space.ok();
        keys.push([
            (p.number != 0).then_some(f64::from(p.number)),
            Some(p.length as f64),
            s.map(|s| s.used() as f64),
            s.map(|s| s.free as f64),
            s.map(share),
            Some(p.offset as f64),
            None,
        ]);
        icons.push(one.map(volume_icon));
    }
    let mut t = Table::new(
        vec![
            Column::new("Number").right(),
            Column::new("Kind").fill(),
            Column::new("Letter"),
            Column::new("File system"),
            Column::new("Size").right(),
            Column::new("Used").right(),
            Column::new("Free").right(),
            Column::new("Used %").right(),
            Column::new("Starts at")
                .right()
                .hint("How far into the drive it begins."),
        ],
        rows,
    )
    .icons(icons)
    .source("the drive's partition table");
    for (n, c) in [0, 4, 5, 6, 7, 8].into_iter().enumerate() {
        t = t.column_keys(c, keys.iter().map(|k| k[n]).collect::<Vec<_>>());
    }
    Some(t)
}

/// What a SMART attribute counts, by its usual meaning.
fn attribute_name(id: u8) -> &'static str {
    match id {
        1 => "Read errors, raw rate",
        2 => "Throughput",
        3 => "Time to spin up",
        4 => "Starts and stops",
        5 => "Sectors replaced",
        7 => "Seek errors, rate",
        8 => "Seek time",
        9 => "Hours powered on",
        10 => "Spin-up retries",
        11 => "Calibration retries",
        12 => "Power cycles",
        170 => "Spare blocks",
        171 => "Program failures",
        172 => "Erase failures",
        173 => "Wear levelling",
        174 => "Unexpected power losses",
        175 => "Power-loss protection",
        177 => "Wear levelling",
        179 => "Spare blocks used",
        181 => "Program failures",
        182 => "Erase failures",
        183 => "Blocks gone bad while running",
        184 => "End-to-end errors",
        187 => "Errors it couldn't correct",
        188 => "Commands timed out",
        189 => "Head flying too high",
        190 => "Temperature of the air",
        191 => "Shocks",
        192 => "Heads parked by a power loss",
        193 => "Heads parked",
        194 => "Temperature",
        195 => "Errors corrected",
        196 => "Times sectors were replaced",
        197 => "Sectors waiting to be replaced",
        198 => "Sectors that can't be read",
        199 => "Transfer errors (cable)",
        200 => "Write errors",
        202 => "Life used or left",
        206 => "Write errors",
        231 => "Life left",
        232 => "Spare blocks",
        233 => "Wear",
        235 => "Power losses recovered",
        240 => "Hours the heads flew",
        241 => "Written",
        242 => "Read",
        249 => "Written to the flash",
        254 => "Falls",
        _ => "the maker's own",
    }
}

fn attributes(f: &DriveFacts) -> Option<Table> {
    let a = &f.smart.as_ref().ok()?.attributes;
    if a.is_empty() {
        return None;
    }
    let rows = a
        .iter()
        .map(|a| {
            vec![
                a.id.to_string(),
                attribute_name(a.id).into(),
                a.value.to_string(),
                a.worst.to_string(),
                grouped(a.raw),
            ]
        })
        .collect();
    let keys = |get: fn(&Attribute) -> f64| a.iter().map(move |a| Some(get(a)));
    Some(
        Table::new(
            vec![
                Column::new("Id").right(),
                Column::new("SMART attribute")
                    .fill()
                    .hint("What it usually counts; makers may use a number their own way."),
                Column::new("Value")
                    .right()
                    .hint("The maker's score: it starts high (100, 200 or 253) and falls."),
                Column::new("Worst")
                    .right()
                    .hint("The lowest score so far."),
                Column::new("Raw")
                    .right()
                    .hint("The count behind the score. Makers may pack several numbers into one."),
            ],
            rows,
        )
        .source("the drive")
        .column_keys(0, keys(|a| f64::from(a.id)))
        .column_keys(2, keys(|a| f64::from(a.value)))
        .column_keys(3, keys(|a| f64::from(a.worst)))
        .column_keys(4, keys(|a| a.raw as f64)),
    )
}

fn drive_section(d: &Drive, volumes: &[Volume]) -> Section {
    let f = &d.facts;
    let sector = |s: &crate::storage_decode::Sectors| {
        if s.logical == s.physical {
            fmt::bytes(u64::from(s.logical))
        } else {
            format!(
                "{} (stored as {})",
                fmt::bytes(u64::from(s.logical)),
                fmt::bytes(u64::from(s.physical))
            )
        }
    };
    let own = |ata: fn(&crate::storage_decode::AtaIdentity) -> Option<String>,
               nvme: fn(&crate::storage_decode::NvmeIdentity) -> Option<String>,
               driver: fn(&crate::storage_decode::Descriptor) -> Option<String>| {
        let own = f.nvme.as_ref().ok().and_then(nvme);
        match own.or_else(|| f.ata.as_ref().ok().and_then(ata)) {
            Some(v) => Ok(v),
            None => part(&f.descriptor, driver),
        }
    };
    let mut s = Section::new(title(d))
        .row(
            match model(d) {
                Some(m) => Row::new("Model", m),
                None => Row::missing("Model", Why::NotGiven.text()),
            }
            .icon(drive_icon(d)),
        )
        .row(fact("Kind", &kind(f), String::clone))
        .row(fact("Capacity", &f.size, |&n| {
            format!("{} ({} bytes)", size(n), grouped(n))
        }))
        .row(space_row(d, volumes))
        .row(
            fact("Health", &health(f), String::clone)
                .hint("From the drive's own records (SMART, or an NVMe drive's health log), read when this page opened."),
        )
        .row(temperature_row(d));
    if let Some(r) = limits_row(d) {
        s = s.row(r);
    }
    for r in activity_rows(d).into_iter().chain(wear_rows(f)) {
        s = s.row(r);
    }
    s = s
        .row(fact("Interface", &f.descriptor, |i| {
            match f.nvme.as_ref().ok().and_then(|n| n.version.clone()) {
                Some(v) => format!("{} {v}", bus_name(i.bus)),
                None => bus_name(i.bus).into(),
            }
        }))
        .row(speed_row(d))
        .row(match &d.device.controller {
            Some(c) => {
                let key = d.device.controller_instance.as_deref();
                Row::new("Connected to", crate::board::clean(c))
                    .icon(key.map_or(icon::STORAGE.to_string(), icon::device))
            }
            None => Row::missing("Connected to", "not named by Windows"),
        })
        .row(
            match (part(&f.ata, |a| a.rotation), f.seek_penalty) {
                (Ok(Rotation::Rpm(n)), _) => Row::new(
                    "Rotation",
                    format!("{} turns a minute", grouped(u64::from(n))),
                ),
                (Ok(Rotation::None), _) | (_, Ok(false)) => {
                    Row::new("Rotation", "none (no moving parts)")
                }
                (Err(why), _) => Row::missing("Rotation", why.text()),
            }
            .hint("How fast a hard disk's platters spin."),
        )
        .row(fact(
            "Form factor",
            &part(&f.ata, |a| a.form),
            |s| s.to_string(),
        ))
        .row(
            fact("TRIM", &f.trim, |&on| {
                if on { "supported" } else { "not supported" }.into()
            })
            .hint("Windows tells the drive which blocks no file uses any more, which keeps a solid-state drive fast."),
        )
        .row(
            fact("Sector size", &f.sectors, sector)
                .hint("The smallest piece it reads or writes: as programs see it, and as the drive stores it."),
        )
        .row(fact(
            "Firmware",
            &own(
                |a| a.firmware.clone(),
                |n| n.firmware.clone(),
                |i| i.firmware.clone(),
            ),
            String::clone,
        ))
        .row(private(fact(
            "Serial number",
            &own(
                |a| a.serial.clone(),
                |n| n.serial.clone(),
                |i| i.serial.clone(),
            ),
            String::clone,
        )));
    for r in style_rows(f) {
        s = s.row(r);
    }
    match partitions(d, volumes) {
        Some(t) => s = s.table(t),
        None => {
            s = s.row(match &f.layout {
                Ok(_) => Row::new("Partitions", "none"),
                Err(why) => Row::missing("Partitions", why.text()),
            })
        }
    }
    if f.layout.as_ref().is_ok_and(|l| l.cut) {
        s = s.row(Row::missing(
            "More partitions",
            "the drive's list ends before all of them",
        ));
    }
    if let Some(t) = attributes(f) {
        s = s.table(t);
    }
    s
}

fn drive_kind(v: &Volume) -> DriveKind {
    if v.device.removable {
        DriveKind::Removable
    } else {
        DriveKind::Fixed
    }
}

fn volume_icon(v: &Volume) -> String {
    icon::volume(v.letter().unwrap_or(""), drive_kind(v))
}

/// "C:", or what a volume without a letter is: "Windows recovery on drive 0".
fn volume_name(v: &Volume, drives: &[Drive]) -> String {
    if let Some(l) = v.letter() {
        return l.into();
    }
    let Some(e) = v.extents.as_ref().ok().and_then(|e| e.first()) else {
        return "Volume without a letter".into();
    };
    let kind = drives
        .iter()
        .find(|d| d.facts.number == Ok(e.disk))
        .and_then(|d| d.facts.layout.as_ref().ok())
        .and_then(|l| {
            l.partitions.iter().find(|p| {
                !container(p)
                    && e.offset >= p.offset
                    && e.offset < p.offset.saturating_add(p.length)
            })
        })
        .map_or("Volume without a letter".into(), |p| partition_kind(p.kind));
    format!("{kind} on drive {}", e.disk)
}

/// The volume's space in one line with its bar, for the overview.
fn volume_row(v: &Volume, drives: &[Drive]) -> Row {
    let name = volume_name(v, drives);
    // "C: (NTFS)", as the Summary names it; its label is on its own card, where it can hide.
    let label = match v.info.as_ref().map(|i| i.file_system.as_str()) {
        Ok(fs) if !fs.is_empty() => format!("{name} ({fs})"),
        _ => name,
    };
    match v.space {
        Ok(s) => {
            let (text, share) = live::volume(&live::Volume {
                total: s.total,
                free: s.free,
                ..live::Volume::default()
            });
            let asleep = if v.asleep { " (asleep)" } else { "" };
            Row::new(label, format!("{text}{asleep}")).bar(share)
        }
        Err(why) => Row::missing(label, why.text()),
    }
    .icon(volume_icon(v))
}

/// The drive's own icon, as Windows has it.
fn drive_icon(d: &Drive) -> String {
    if d.device.instance.is_empty() {
        icon::DISK.to_string()
    } else {
        icon::device(&d.device.instance)
    }
}

/// The drive in one line, for the overview.
fn drive_row(d: &Drive) -> Row {
    let f = &d.facts;
    let label = f.number.map_or("Drive".into(), |n| format!("Drive {n}"));
    let name = model(d).unwrap_or_else(|| "unnamed".into());
    let text = match (f.quiet, kind(f)) {
        (Some(why), _) | (None, Err(why)) => format!("{name}: {}", why.text()),
        (None, Ok(k)) => {
            let mut parts = vec![name, k];
            parts.extend(f.size.ok().map(size));
            parts.extend(d.temperature.as_ref().ok().map(|t| format!("{} °C", t.now)));
            if let Ok(h) = health(f) {
                let word = h.split(':').next().unwrap_or_default();
                parts.push(format!("health: {}", word.to_lowercase()));
            }
            parts.join(", ")
        }
    };
    Row::new(label, text).icon(drive_icon(d))
}

fn volume_section(v: &Volume, s: &Snapshot, drives: &[Drive]) -> Section {
    let name = volume_name(v, drives);
    let title = match v.letter() {
        Some(l) if v.windows => format!("Volume {l} (Windows)"),
        Some(l) => format!("Volume {l}"),
        None => name,
    };
    let label = part(&v.info, |i| Some(i.label.clone()).filter(|l| !l.is_empty()));
    let mut out = Section::new(title)
        .row(
            match (&v.info, label) {
                (_, Ok(l)) => Row::new("Label", l).private(),
                (Ok(_), Err(_)) => Row::new("Label", "none"),
                (Err(why), _) => Row::missing("Label", why.text()),
            }
            .icon(volume_icon(v)),
        )
        .row(fact("File system", &v.info, |i| {
            if i.file_system.is_empty() {
                "not recognised by Windows".into()
            } else {
                i.file_system.clone()
            }
        }));
    let pct = |s: &Space| s.used() as f64 / s.total.max(1) as f64;
    out = out.row(fact("Size", &v.space, |s| {
        format!("{} ({} bytes)", size(s.total), grouped(s.total))
    }));
    let mut used = fact("Used", &v.space, |s| {
        format!("{} ({:.0} %)", size(s.used()), pct(s) * 100.0)
    });
    if let Ok(s) = &v.space {
        used = used.bar(pct(s) as f32);
    }
    out = out
        .row(used)
        .row(fact("Free", &v.space, |s| {
            format!("{} ({:.0} %)", size(s.free), 100.0 - pct(s) * 100.0)
        }))
        .row(
            fact("Cluster size", &part(&v.space, |s| s.cluster), |&c| {
                fmt::bytes(u64::from(c))
            })
            .hint("The smallest piece of the volume a file takes."),
        );
    let letters: Vec<&str> = v.mounts.iter().map(String::as_str).collect();
    let (letters, folders): (Vec<&str>, Vec<&str>) =
        letters.into_iter().partition(|m| m.len() == 3);
    let trimmed: Vec<&str> = letters.iter().map(|l| l.trim_end_matches('\\')).collect();
    out = out.row(Row::new(
        "Letters",
        if trimmed.is_empty() {
            "none".into()
        } else {
            trimmed.join(", ")
        },
    ));
    out = out.row(
        if folders.is_empty() {
            Row::new("Mount folders", "none")
        } else {
            Row::new("Mount folders", folders.join(", ")).private_as(format!(
                "{} {}",
                folders.len(),
                crate::copy::HIDDEN
            ))
        }
        .hint("Folders of other volumes that open this one."),
    );
    out = out.row(fact("On", &v.extents, |e| {
        if e.is_empty() {
            return "no drive".into();
        }
        let mut n: Vec<u32> = e.iter().map(|x| x.disk).collect();
        n.sort_unstable();
        n.dedup();
        let (one, list) = (n.len() == 1, fmt::ranges(n));
        if one {
            format!("drive {list}")
        } else {
            format!("drives {list} (one volume over several drives)")
        }
    }));
    out = out.row(match (&s.bitlocker, v.letter()) {
        _ if !s.elevated => Row::missing("BitLocker", Why::NeedsAdmin.text()),
        (None, _) => Row::missing("BitLocker", summary::READING),
        (Some(Err(WmiError::Missing)), _) => {
            Row::missing("BitLocker", "not available on this edition of Windows")
        }
        (Some(Err(e)), _) => Row::missing("BitLocker", e.why()),
        (Some(Ok(all)), letter) => match all
            .iter()
            .find(|e| letter.is_some() && e.letter.as_deref() == letter)
        {
            Some(e) => Row::new("BitLocker", bitlocker_text(e)),
            None => Row::new("BitLocker", "can't be used on this volume"),
        },
    });
    out = out.row(
        fact("Needs a check", &v.dirty, |&d| {
            if d {
                "yes: Windows checks it at the next start"
            } else {
                "no"
            }
            .into()
        })
        .hint("Windows marks a volume when it wasn't closed properly (the \"dirty bit\")."),
    );
    if let Ok(i) = &v.info {
        const COMPRESSED: u32 = 0x8000;
        const READ_ONLY: u32 = 0x8_0000;
        let has = |bit: u32| i.flags & bit != 0;
        let mut chips = vec![
            Chip::on_off("File compression", has(0x10)),
            Chip::on_off("File encryption", has(0x2_0000)),
            Chip::on_off("Permissions", has(0x8)),
            Chip::on_off("Links", has(0x80)),
            Chip::on_off("Sparse files", has(0x40)),
        ];
        if has(READ_ONLY) {
            chips.push(Chip::on_off("Read-only", true));
        }
        if has(COMPRESSED) {
            chips.push(Chip::on_off("Compressed volume", true));
        }
        out = out
            .chips("Features", chips)
            .chips_hint("What its file system can do; the greyed ones it can't.");
    }
    out.row(private(fact("Volume serial number", &v.info, |i| {
        format!("{:04X}-{:04X}", i.serial >> 16, i.serial & 0xFFFF)
    })))
    .row(Row::new("Volume id", v.id.clone()).private())
}

fn health_word(h: Option<i64>) -> String {
    match h {
        Some(0) => "healthy",
        Some(1) => "warning",
        Some(2) => "unhealthy",
        Some(5) => "unknown",
        _ => "not reported",
    }
    .into()
}

/// Storage Spaces' pools and the drives in them (Windows lists those nowhere else).
fn spaces_section(s: &Result<Spaces, WmiError>) -> Section {
    let mut out = Section::new("Storage Spaces");
    let s = match s {
        Ok(s) => s,
        Err(e) => return out.row(Row::missing("Pools", e.why())),
    };
    for p in &s.pools {
        out = out.row(match &p.name {
            Some(n) => Row::new("Pool", n.clone()).private(),
            None => Row::missing("Pool", "not named"),
        });
        out = out.row(match (p.allocated, p.size) {
            (Some(a), Some(t)) => {
                let (text, share) = live::share(a, t);
                Row::new("Allocated", text).bar(share)
            }
            _ => Row::missing("Allocated", "not reported by Windows"),
        });
        out = out.row(Row::new("Pool's health", health_word(p.health)));
    }
    if s.pools.is_empty() {
        out = out.row(Row::new("Pools", "none"));
    }
    if s.drives.is_empty() {
        return out;
    }
    let nr = || "not reported".to_string();
    let rows = s
        .drives
        .iter()
        .map(|d| {
            vec![
                d.model.clone().unwrap_or_else(nr),
                match d.media {
                    Some(3) => "Hard disk".into(),
                    Some(4) => "Solid-state drive".into(),
                    Some(5) => "Storage-class memory".into(),
                    _ => nr(),
                },
                d.size.map_or_else(nr, size),
                health_word(d.health),
            ]
        })
        .collect();
    out.table(
        Table::new(
            vec![
                Column::new("Drive in a pool").fill(),
                Column::new("Kind"),
                Column::new("Size").right(),
                Column::new("Health"),
            ],
            rows,
        )
        .icons(vec![Some(icon::DISK.to_string()); s.drives.len()])
        .source("Windows")
        .column_keys(2, s.drives.iter().map(|d| d.size.map(|n| n as f64))),
    )
}

/// The Storage page.
pub fn page(got: Got<'_, Snapshot>) -> Page {
    let mut sections = Vec::new();
    let mut top = Section::new("Overview");
    match got.get() {
        None => {
            top = top
                .row(Row::missing("Drives", got.why()))
                .row(Row::missing("Volumes", got.why()));
            sections.push(top);
        }
        Some(s) => {
            let listed = |f: Why| match f {
                Why::TimedOut => TIMED_OUT.to_string(),
                w => w.text(),
            };
            let drives = s.drives.as_deref().unwrap_or_default();
            let volumes = s.volumes.as_deref().unwrap_or_default();
            match &s.drives {
                Err(why) => top = top.row(Row::missing("Drives", listed(*why))),
                Ok(d) if d.is_empty() => top = top.row(Row::new("Drives", "none found")),
                Ok(_) => top = drives.iter().fold(top, |t, d| t.row(drive_row(d))),
            }
            match &s.volumes {
                Err(why) => top = top.row(Row::missing("Volumes", listed(*why))),
                Ok(v) if v.is_empty() => top = top.row(Row::new("Volumes", "none found")),
                Ok(_) => {
                    top = volumes
                        .iter()
                        .fold(top, |t, v| t.row(volume_row(v, drives)))
                }
            }
            sections.push(top);
            sections.extend(drives.iter().map(|d| drive_section(d, volumes)));
            sections.extend(volumes.iter().map(|v| volume_section(v, s, drives)));
            if let Some(p) = &s.spaces {
                sections.push(spaces_section(p));
            }
        }
    }
    Page {
        id: "storage".into(),
        title: "Storage".into(),
        sections,
    }
}
