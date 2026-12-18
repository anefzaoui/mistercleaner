//! The firmware's own description of the PC (SMBIOS), as `GetSystemFirmwareTable('RSMB')` gives
//! it (Windows Vista and later, no administrator rights): split into structures with their
//! strings, and the processor's record (type 4) decoded. Offsets and values are DMTF's public
//! SMBIOS specification (DSP0134).

use crate::topology::{u16_at, u32_at};

/// One structure: its type, the formatted part (header included) and its strings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Structure {
    pub kind: u8,
    pub data: Vec<u8>,
    pub strings: Vec<String>,
}

impl Structure {
    pub fn byte(&self, o: usize) -> Option<u8> {
        self.data.get(o).copied()
    }

    pub fn word(&self, o: usize) -> Option<u16> {
        u16_at(&self.data, o)
    }

    pub fn dword(&self, o: usize) -> Option<u32> {
        u32_at(&self.data, o)
    }

    pub fn qword(&self, o: usize) -> Option<u64> {
        let b = self.data.get(o..o.checked_add(8)?)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }

    /// The structure's handle, by which others point at it.
    pub fn handle(&self) -> Option<u16> {
        self.word(2)
    }

    /// The string a byte at `o` points to (1-based; 0 is none). Firmware placeholders ("To Be
    /// Filled By O.E.M.", "Default string"...) read as none.
    pub fn string(&self, o: usize) -> Option<String> {
        let n = self.byte(o)? as usize;
        let s = self.strings.get(n.checked_sub(1)?)?.trim();
        (!placeholder(s)).then(|| s.to_string())
    }
}

/// Text firmware leaves in a field nobody filled in.
pub fn placeholder(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    l.is_empty()
        || [
            "to be filled by o.e.m.",
            "default string",
            "not specified",
            "unknown",
            "none",
            "n/a",
            "o.e.m.",
            "oem",
            "system serial number",
            "0123456789",
            "123456789",
            "xxxxxxxxxx",
        ]
        .contains(&l.as_str())
}

/// The table: its SMBIOS version and structures.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Smbios {
    pub major: u8,
    pub minor: u8,
    pub structures: Vec<Structure>,
}

/// Parses `GetSystemFirmwareTable('RSMB', 0)`'s buffer: a RawSMBIOSData header (calling method,
/// major, minor, DMI revision, length), then the structures.
pub fn parse(raw: &[u8]) -> Option<Smbios> {
    let len = u32_at(raw, 4)? as usize;
    let table = raw.get(8..8 + len.min(raw.len().saturating_sub(8)))?;
    let mut s = Smbios {
        major: raw[1],
        minor: raw[2],
        structures: Vec::new(),
    };
    let mut o = 0;
    while o + 4 <= table.len() {
        let kind = table[o];
        let flen = table[o + 1] as usize;
        if flen < 4 || o + flen > table.len() {
            break;
        }
        let data = table[o..o + flen].to_vec();
        // The strings: NUL-terminated, ended by an empty one (two NULs).
        let mut p = o + flen;
        let mut strings = Vec::new();
        loop {
            let Some(end) = table[p..].iter().position(|&b| b == 0).map(|e| p + e) else {
                // A string set cut off by the table's end: the structures before it stand, this
                // one is dropped.
                return Some(s);
            };
            if end == p {
                p += 1;
                break;
            }
            strings.push(String::from_utf8_lossy(&table[p..end]).into_owned());
            p = end + 1;
        }
        // A structure without strings ends with two NULs.
        if strings.is_empty() && table.get(p) == Some(&0) {
            p += 1;
        }
        s.structures.push(Structure {
            kind,
            data,
            strings,
        });
        if kind == 127 {
            break;
        }
        o = p;
    }
    Some(s)
}

impl Smbios {
    pub fn of_kind(&self, kind: u8) -> impl Iterator<Item = &Structure> {
        self.structures.iter().filter(move |s| s.kind == kind)
    }

    pub fn version(&self) -> String {
        format!("{}.{}", self.major, self.minor)
    }
}

/// A processor socket as the firmware describes it (type 4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Socket {
    /// The board's label for the socket ("CPU 1", "LGA1700", "U3E1").
    pub designation: Option<String>,
    /// The socket type, from the "processor upgrade" field.
    pub upgrade: Option<&'static str>,
    pub maker: Option<String>,
    pub version: Option<String>,
    /// Volts, as the firmware states them (not measured).
    pub voltage: Option<f32>,
    pub external_clock: Option<u16>,
    pub max_speed: Option<u16>,
    pub current_speed: Option<u16>,
    pub populated: bool,
    pub status: Option<&'static str>,
    pub serial: Option<String>,
    pub asset_tag: Option<String>,
    pub part_number: Option<String>,
    pub cores: Option<u16>,
    pub cores_enabled: Option<u16>,
    pub threads: Option<u16>,
    pub threads_enabled: Option<u16>,
    /// What the firmware says the processor can do ("64-bit", "multi-core"...).
    pub characteristics: Vec<&'static str>,
}

/// Every processor socket's record.
pub fn sockets(t: &Smbios) -> Vec<Socket> {
    t.of_kind(4).map(socket).collect()
}

fn nonzero(v: Option<u16>) -> Option<u16> {
    v.filter(|&n| n != 0 && n != 0xFFFF)
}

fn socket(s: &Structure) -> Socket {
    let voltage = s.byte(0x11).and_then(|v| {
        if v & 0x80 != 0 {
            Some((v & 0x7F) as f32 / 10.0)
        } else if v & 1 != 0 {
            Some(5.0)
        } else if v & 2 != 0 {
            Some(3.3)
        } else if v & 4 != 0 {
            Some(2.9)
        } else {
            None
        }
    });
    let status_byte = s.byte(0x18).unwrap_or(0);
    let status = match status_byte & 7 {
        1 => Some("enabled"),
        2 => Some("disabled by the user in the firmware"),
        3 => Some("disabled by the firmware (POST error)"),
        4 => Some("idle, waiting to be enabled"),
        _ => None,
    };
    // Counts above 255 move to the 3.0 fields (byte 0xFF says "look there").
    let count = |small: usize, big: usize| {
        let b = s.byte(small)?;
        if b == 0xFF {
            nonzero(s.word(big))
        } else {
            nonzero(Some(b as u16))
        }
    };
    let ch = s.word(0x26).unwrap_or(0);
    let characteristics = [
        (2, "64-bit"),
        (3, "multi-core"),
        (4, "hardware threads"),
        (5, "execute protection"),
        (6, "enhanced virtualization"),
        (7, "power and performance control"),
        (8, "128-bit"),
    ]
    .into_iter()
    .filter(|(bit, _)| ch & (1 << bit) != 0)
    .map(|(_, name)| name)
    .collect();
    Socket {
        designation: s.string(0x04),
        upgrade: s.byte(0x19).and_then(upgrade_name),
        maker: s.string(0x07),
        version: s.string(0x10),
        voltage,
        external_clock: nonzero(s.word(0x12)),
        max_speed: nonzero(s.word(0x14)),
        current_speed: nonzero(s.word(0x16)),
        populated: status_byte & 0x40 != 0,
        status,
        serial: s.string(0x20),
        asset_tag: s.string(0x21),
        part_number: s.string(0x22),
        cores: count(0x23, 0x2A),
        cores_enabled: count(0x24, 0x2C),
        threads: count(0x25, 0x2E),
        threads_enabled: nonzero(s.word(0x30)),
        characteristics,
    }
}

/// The socket type of SMBIOS' "processor upgrade" field.
pub fn upgrade_name(v: u8) -> Option<&'static str> {
    const NAMES: &[&str] = &[
        "Other",
        "Unknown",
        "Daughter board",
        "ZIF socket",
        "Replaceable piggy back",
        "None",
        "LIF socket",
        "Slot 1",
        "Slot 2",
        "370-pin socket",
        "Slot A",
        "Slot M",
        "Socket 423",
        "Socket A (Socket 462)",
        "Socket 478",
        "Socket 754",
        "Socket 940",
        "Socket 939",
        "Socket mPGA604",
        "Socket LGA771",
        "Socket LGA775",
        "Socket S1",
        "Socket AM2",
        "Socket F (1207)",
        "Socket LGA1366",
        "Socket G34",
        "Socket AM3",
        "Socket C32",
        "Socket LGA1156",
        "Socket LGA1567",
        "Socket PGA988A",
        "Socket BGA1288",
        "Socket rPGA988B",
        "Socket BGA1023",
        "Socket BGA1224",
        "Socket LGA1155",
        "Socket LGA1356",
        "Socket LGA2011",
        "Socket FS1",
        "Socket FS2",
        "Socket FM1",
        "Socket FM2",
        "Socket LGA2011-3",
        "Socket LGA1356-3",
        "Socket LGA1150",
        "Socket BGA1168",
        "Socket BGA1234",
        "Socket BGA1364",
        "Socket AM4",
        "Socket LGA1151",
        "Socket BGA1356",
        "Socket BGA1440",
        "Socket BGA1515",
        "Socket LGA3647-1",
        "Socket SP3",
        "Socket SP3r2",
        "Socket LGA2066",
        "Socket BGA1392",
        "Socket BGA1510",
        "Socket BGA1528",
        "Socket LGA4189",
        "Socket LGA1200",
        "Socket LGA4677",
        "Socket LGA1700",
        "Socket BGA1744",
        "Socket BGA1781",
        "Socket BGA1211",
        "Socket BGA2422",
        "Socket LGA1211",
        "Socket LGA2422",
        "Socket LGA5773",
        "Socket BGA5773",
        "Socket AM5",
        "Socket SP5",
        "Socket SP6",
        "Socket BGA883",
        "Socket BGA1190",
        "Socket BGA4129",
        "Socket LGA4710",
        "Socket LGA7529",
    ];
    // "Other" (1) and "Unknown" (2) say nothing.
    match v {
        0..=2 => None,
        v => NAMES.get(v as usize - 1).copied(),
    }
}

/// One memory module's record (type 17), as the firmware describes it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Module {
    /// Where it sits ("DIMM_A1").
    pub slot: Option<String>,
    /// Bytes; `None` for an empty slot.
    pub size: Option<u64>,
    /// "DDR5", "DDR4"...
    pub kind: Option<&'static str>,
    /// The module's rated speed and the speed it runs at, MT/s.
    pub speed: Option<u16>,
    pub configured_speed: Option<u16>,
    pub maker: Option<String>,
    pub part_number: Option<String>,
    /// Identifies the module: hidden from copies on request.
    pub serial: Option<String>,
}

/// Every memory slot's record, filled or not.
pub fn modules(t: &Smbios) -> Vec<Module> {
    t.of_kind(17).map(module).collect()
}

fn module(s: &Structure) -> Module {
    // Size: KB when bit 15 is set, else MB; 0x7FFF means the extended size (MB) at 0x1C;
    // 0 is an empty slot; 0xFFFF unknown.
    let size = match s.word(0x0C) {
        None | Some(0) | Some(0xFFFF) => None,
        Some(0x7FFF) => u32_at(&s.data, 0x1C).map(|mb| (mb & 0x7FFF_FFFF) as u64 * (1 << 20)),
        Some(v) if v & 0x8000 != 0 => Some((v & 0x7FFF) as u64 * 1024),
        Some(v) => Some(v as u64 * (1 << 20)),
    };
    let speed = |o: usize| s.word(o).filter(|&v| v != 0 && v != 0xFFFF);
    Module {
        slot: s.string(0x10),
        size,
        kind: s.byte(0x12).and_then(memory_kind),
        speed: speed(0x15),
        configured_speed: speed(0x20),
        maker: s.string(0x17),
        part_number: s.string(0x1A),
        serial: s.string(0x18),
    }
}

/// The memory type byte of a module's record (DSP0134, table "Memory Device — Type").
pub fn memory_kind(v: u8) -> Option<&'static str> {
    Some(match v {
        0x0F => "SDRAM",
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => return None,
    })
}
