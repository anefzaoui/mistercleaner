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
        let s = self.strings.get(n.checked_sub(1)?)?;
        // The firmware's text can be anything: at most 256 characters, no control characters.
        let s: String = s.chars().filter(|c| !c.is_control()).take(256).collect();
        let s = s.trim();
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
    /// The structure's handle, and the memory array (type 16) it belongs to.
    pub handle: Option<u16>,
    pub array: Option<u16>,
    /// Where it sits ("DIMM_A1"), and the bank or channel the board names ("BANK 0").
    pub slot: Option<String>,
    pub bank: Option<String>,
    /// Bytes; `None` for an empty slot.
    pub size: Option<u64>,
    /// "DDR5", "DDR4"...
    pub kind: Option<&'static str>,
    /// "Synchronous", "Unbuffered"... (the type detail bits that are set).
    pub detail: Vec<&'static str>,
    /// "DIMM", "SODIMM"...
    pub form: Option<&'static str>,
    /// The module's rated speed and the speed it runs at, MT/s (the 3.3 extended fields past
    /// 65534).
    pub speed: Option<u32>,
    pub configured_speed: Option<u32>,
    pub maker: Option<String>,
    /// The JEDEC maker code (SMBIOS 3.2): continuation codes (bank - 1) and the maker's id.
    pub maker_id: Option<(u8, u8)>,
    pub part_number: Option<String>,
    /// Identifies the module: hidden from copies on request.
    pub serial: Option<String>,
    pub asset_tag: Option<String>,
    /// Ranks (1, 2, 4, 8), from 2.6 on.
    pub rank: Option<u8>,
    /// Bits: data and total (total above data means error correction bits).
    pub data_width: Option<u16>,
    pub total_width: Option<u16>,
    /// Millivolts, from 2.8 on.
    pub voltage_min: Option<u16>,
    pub voltage_max: Option<u16>,
    pub voltage: Option<u16>,
    /// "DRAM", "Intel Optane persistent memory"... (3.2).
    pub technology: Option<&'static str>,
    pub firmware: Option<String>,
    /// The module's product id and its memory controller's maker and product (3.2).
    pub product_id: Option<u16>,
    pub controller_maker: Option<(u8, u8)>,
    pub controller_product: Option<u16>,
    /// The power management chip's and the clock driver's makers and revisions (3.7, DDR5).
    pub pmic: Option<((u8, u8), u16)>,
    pub rcd: Option<((u8, u8), u16)>,
}

/// Every memory slot's record, filled or not.
pub fn modules(t: &Smbios) -> Vec<Module> {
    t.of_kind(17).map(module).collect()
}

/// A JEDEC maker code word: its low byte the continuation codes (with a parity bit), its high
/// byte the maker's id. 0 and 0xFFFF say nothing.
fn jedec(v: Option<u16>) -> Option<(u8, u8)> {
    let v = v.filter(|&v| v != 0 && v != 0xFFFF)?;
    Some(((v & 0x7F) as u8, (v >> 8) as u8))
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
    // A speed past 65534 MT/s is in the 3.3 extended field (0xFFFF says "look there").
    let speed = |o: usize, ext: usize| match s.word(o) {
        Some(0xFFFF) => s.dword(ext).map(|v| v & 0x7FFF_FFFF).filter(|&v| v != 0),
        Some(v) if v != 0 => Some(v as u32),
        _ => None,
    };
    let width = |o: usize| s.word(o).filter(|&v| v != 0 && v != 0xFFFF);
    let mv = |o: usize| s.word(o).filter(|&v| v != 0);
    let word = |o: usize| s.word(o).filter(|&v| v != 0 && v != 0xFFFF);
    let detail_bits = s.word(0x13).unwrap_or(0);
    let detail = [
        (3, "Fast-paged"),
        (4, "Static column"),
        (5, "Pseudo-static"),
        (6, "RAMBUS"),
        (7, "Synchronous"),
        (8, "CMOS"),
        (9, "EDO"),
        (10, "Window DRAM"),
        (11, "Cache DRAM"),
        (12, "Non-volatile"),
        (13, "Registered"),
        (14, "Unbuffered"),
        (15, "LRDIMM"),
    ]
    .into_iter()
    .filter(|(bit, _)| detail_bits & (1 << bit) != 0)
    .map(|(_, name)| name)
    .collect();
    Module {
        handle: s.handle(),
        array: s.word(0x04).filter(|&h| h != 0xFFFE && h != 0xFFFF),
        slot: s.string(0x10),
        bank: s.string(0x11),
        size,
        kind: s.byte(0x12).and_then(memory_kind),
        detail,
        form: s.byte(0x0E).and_then(form_factor),
        speed: speed(0x15, 0x54),
        configured_speed: speed(0x20, 0x58),
        maker: s.string(0x17),
        maker_id: jedec(s.word(0x2C)),
        part_number: s.string(0x1A),
        serial: s.string(0x18),
        asset_tag: s.string(0x19),
        rank: s.byte(0x1B).map(|a| a & 0x0F).filter(|&r| r != 0),
        data_width: width(0x0A),
        total_width: width(0x08),
        voltage_min: mv(0x22),
        voltage_max: mv(0x24),
        voltage: mv(0x26),
        technology: s.byte(0x28).and_then(technology),
        firmware: s.string(0x2B),
        product_id: word(0x2E),
        controller_maker: jedec(s.word(0x30)),
        controller_product: word(0x32),
        pmic: jedec(s.word(0x5C)).map(|m| (m, s.word(0x5E).unwrap_or(0))),
        rcd: jedec(s.word(0x60)).map(|m| (m, s.word(0x62).unwrap_or(0))),
    }
}

/// A memory array (type 16): the slots of one memory controller, as the firmware declares them.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Array {
    pub handle: Option<u16>,
    /// "System board", "Add-on card"...
    pub location: Option<&'static str>,
    /// "System memory", "Video memory"...: only system memory counts as the PC's memory.
    pub usage: Option<&'static str>,
    pub system_memory: bool,
    /// "None", "Single-bit ECC"...
    pub correction: Option<&'static str>,
    /// Bytes, as the firmware declares them (2.7's extended field past 2 TB).
    pub max_capacity: Option<u64>,
    /// How many slots it has.
    pub slots: Option<u16>,
}

/// Every memory array.
pub fn arrays(t: &Smbios) -> Vec<Array> {
    t.of_kind(16).map(array).collect()
}

fn array(s: &Structure) -> Array {
    let usage_byte = s.byte(0x05).unwrap_or(0);
    let max_capacity = match s.dword(0x07) {
        Some(0x8000_0000) => s.qword(0x0F).filter(|&b| b != 0),
        Some(0) | None => None,
        Some(kb) => Some(kb as u64 * 1024),
    };
    Array {
        handle: s.handle(),
        location: s.byte(0x04).and_then(|v| {
            Some(match v {
                0x03 => "System board",
                0x04 => "ISA add-on card",
                0x05 => "EISA add-on card",
                0x06 => "PCI add-on card",
                0x07 => "MCA add-on card",
                0x08 => "PCMCIA add-on card",
                0x09 => "Proprietary add-on card",
                0x0A => "NuBus",
                0xA0..=0xA4 => "PC-98 add-on card",
                0xA5 => "CXL add-on card",
                _ => return None,
            })
        }),
        usage: match usage_byte {
            0x03 => Some("System memory"),
            0x04 => Some("Video memory"),
            0x05 => Some("Flash memory"),
            0x06 => Some("Non-volatile RAM"),
            0x07 => Some("Cache memory"),
            _ => None,
        },
        system_memory: usage_byte == 0x03,
        correction: s.byte(0x06).and_then(|v| {
            Some(match v {
                0x03 => "None",
                0x04 => "Parity",
                0x05 => "Single-bit ECC",
                0x06 => "Multi-bit ECC",
                0x07 => "CRC",
                _ => return None,
            })
        }),
        max_capacity,
        slots: s.word(0x0D).filter(|&n| n != 0),
    }
}

/// A range of addresses a memory array answers (type 19), in bytes, end included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Mapped {
    pub start: u64,
    pub end: u64,
    pub array: Option<u16>,
    /// How many modules make up one row of the range.
    pub width: Option<u8>,
}

/// Every mapped range of memory arrays.
pub fn mapped(t: &Smbios) -> Vec<Mapped> {
    t.of_kind(19)
        .filter_map(|s| {
            let (start, end) = match (s.dword(0x04)?, s.dword(0x08)?) {
                // Past 4 TB the 2.7 extended fields have bytes.
                (0xFFFF_FFFF, _) => (s.qword(0x0F)?, s.qword(0x17)?),
                (a, b) => (a as u64 * 1024, (b as u64 * 1024).saturating_add(1023)),
            };
            (end > start).then_some(Mapped {
                start,
                end,
                array: s.word(0x0C),
                width: s.byte(0x0E).filter(|&w| w != 0),
            })
        })
        .collect()
}

/// A module's form factor byte (DSP0134, "Memory Device — Form Factor").
pub fn form_factor(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "SIMM",
        0x04 => "SIP",
        0x05 => "Chip",
        0x06 => "DIP",
        0x07 => "ZIP",
        0x08 => "Proprietary card",
        0x09 => "DIMM",
        0x0A => "TSOP",
        0x0B => "Row of chips",
        0x0C => "RIMM",
        0x0D => "SODIMM",
        0x0E => "SRIMM",
        0x0F => "FB-DIMM",
        0x10 => "Die",
        0x11 => "CAMM",
        _ => return None,
    })
}

/// A module's memory technology byte (3.2).
pub fn technology(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "DRAM",
        0x04 => "NVDIMM-N",
        0x05 => "NVDIMM-F",
        0x06 => "NVDIMM-P",
        0x07 => "Intel Optane persistent memory",
        _ => return None,
    })
}

/// The memory type byte of a module's record (DSP0134, table "Memory Device — Type").
pub fn memory_kind(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "DRAM",
        0x04 => "EDRAM",
        0x05 => "VRAM",
        0x06 => "SRAM",
        0x07 => "RAM",
        0x08 => "ROM",
        0x09 => "Flash",
        0x0A => "EEPROM",
        0x0B => "FEPROM",
        0x0C => "EPROM",
        0x0D => "CDRAM",
        0x0E => "3DRAM",
        0x0F => "SDRAM",
        0x10 => "SGRAM",
        0x11 => "RDRAM",
        0x12 => "DDR",
        0x13 => "DDR2",
        0x14 => "DDR2 FB-DIMM",
        0x18 => "DDR3",
        0x19 => "FBD2",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x1F => "Logical non-volatile device",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        _ => return None,
    })
}
