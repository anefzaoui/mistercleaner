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
