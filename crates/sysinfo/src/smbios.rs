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
