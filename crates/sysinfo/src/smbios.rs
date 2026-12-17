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
            let end = table[p..].iter().position(|&b| b == 0).map(|e| p + e)?;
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
