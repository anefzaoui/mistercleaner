//! The Motherboard category: the board, the PC and its case, the firmware (BIOS or UEFI), the
//! chipset, the PCI devices and the board's slots and ports, as the firmware's tables (SMBIOS)
//! and Windows' device list give them. Every SMBIOS offset and value here is DMTF's public
//! specification (DSP0134); every reader is bounds-checked, since the table is the firmware's
//! and can hold anything.

use crate::smbios::{Smbios, Structure};

/// The firmware (type 0).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bios {
    pub vendor: Option<String>,
    pub version: Option<String>,
    pub date: Option<String>,
    /// The firmware's own release number ("5.27") and its embedded controller's.
    pub release: Option<(u8, u8)>,
    pub ec_release: Option<(u8, u8)>,
    /// Bytes of its ROM (3.1's extended size past 16 MB).
    pub rom_size: Option<u64>,
    /// Where a legacy BIOS starts in the first megabyte (0 on UEFI firmware).
    pub segment: Option<u16>,
    /// What the firmware says it supports, by name.
    pub features: Vec<&'static str>,
    /// The firmware supports UEFI, and says the PC is a virtual machine (2.4's extension bytes).
    pub uefi: bool,
    pub virtual_machine: bool,
}

/// The firmware's record.
pub fn bios(t: &Smbios) -> Option<Bios> {
    t.of_kind(0).next().map(bios_of)
}

fn bios_of(s: &Structure) -> Bios {
    let rom_size = match s.byte(0x09) {
        // 0xFF: the 3.1 extended field, MB or GB.
        Some(0xFF) => s.word(0x18).and_then(|w| {
            let n = (w & 0x3FFF) as u64;
            match w >> 14 {
                0 => Some(n << 20),
                1 => Some(n << 30),
                _ => None,
            }
            .filter(|&b| b != 0)
        }),
        Some(b) => Some((b as u64 + 1) * 64 * 1024),
        None => None,
    };
    let ch = s.qword(0x0A).unwrap_or(0);
    // Bit 3: "characteristics not supported": the rest says nothing.
    let ch = if ch & (1 << 3) != 0 { 0 } else { ch };
    let x1 = s.byte(0x12).unwrap_or(0);
    let x2 = s.byte(0x13).unwrap_or(0);
    let mut features: Vec<&'static str> = [
        (7, "PCI"),
        (9, "Plug and Play"),
        (10, "APM"),
        (11, "Upgradeable (flash)"),
        (12, "Shadowing"),
        (15, "Boot from CD"),
        (16, "Selectable boot"),
        (17, "Socketed ROM"),
        (19, "EDD"),
    ]
    .into_iter()
    .filter(|(b, _)| ch & (1u64 << b) != 0)
    .map(|(_, n)| n)
    .collect();
    for (byte, bit, name) in [
        (x1, 0, "ACPI"),
        (x1, 1, "USB legacy"),
        (x1, 2, "AGP"),
        (x1, 6, "Boot from FireWire"),
        (x1, 7, "Smart battery"),
        (x2, 0, "BIOS Boot Specification"),
        (x2, 1, "Network boot (function key)"),
        (x2, 2, "Targeted content distribution"),
        (x2, 3, "UEFI"),
        (x2, 4, "Virtual machine"),
        (x2, 5, "Manufacturing mode supported"),
        (x2, 6, "Manufacturing mode on"),
    ] {
        if byte & (1 << bit) != 0 {
            features.push(name);
        }
    }
    let pair = |o: usize| match (s.byte(o), s.byte(o + 1)) {
        (Some(a), Some(b)) if a != 0xFF && b != 0xFF => Some((a, b)),
        _ => None,
    };
    Bios {
        vendor: s.string(0x04),
        version: s.string(0x05),
        date: s.string(0x08),
        release: pair(0x14),
        ec_release: pair(0x16),
        rom_size,
        segment: s.word(0x06).filter(|&w| w != 0),
        features,
        uefi: x2 & (1 << 3) != 0,
        virtual_machine: x2 & (1 << 4) != 0,
    }
}

/// The PC as its maker names it (type 1).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct System {
    pub maker: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
    pub family: Option<String>,
    pub sku: Option<String>,
    /// Identifying: hidden from copies on request.
    pub serial: Option<String>,
    pub uuid: Option<String>,
    pub wake: Option<&'static str>,
}

/// The PC's record.
pub fn system(t: &Smbios) -> Option<System> {
    let s = t.of_kind(1).next()?;
    Some(System {
        maker: s.string(0x04),
        product: s.string(0x05),
        version: s.string(0x06),
        serial: s.string(0x07),
        uuid: s.data.get(0x08..0x18).and_then(|b| uuid(b, (t.major, t.minor))),
        wake: s.byte(0x18).and_then(|v| {
            Some(match v {
                0x03 => "APM timer",
                0x04 => "Modem ring",
                0x05 => "Network (wake on LAN)",
                0x06 => "Power switch",
                0x07 => "PCI power management event",
                0x08 => "Power restored",
                _ => return None,
            })
        }),
        sku: s.string(0x19),
        family: s.string(0x1A),
    })
}

/// A system UUID in its usual form. From SMBIOS 2.6 on its first three fields are stored
/// little-endian; all zeros (not set) and all ones (not present) are none.
pub fn uuid(b: &[u8], version: (u8, u8)) -> Option<String> {
    let b: &[u8; 16] = b.try_into().ok()?;
    if b.iter().all(|&x| x == 0) || b.iter().all(|&x| x == 0xFF) {
        return None;
    }
    let le = version >= (2, 6);
    let (d1, d2, d3) = if le {
        (
            u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            u16::from_le_bytes([b[4], b[5]]),
            u16::from_le_bytes([b[6], b[7]]),
        )
    } else {
        (
            u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            u16::from_be_bytes([b[4], b[5]]),
            u16::from_be_bytes([b[6], b[7]]),
        )
    };
    let rest: String = b[8..].iter().map(|x| format!("{x:02X}")).collect();
    Some(format!("{d1:08X}-{d2:04X}-{d3:04X}-{}-{}", &rest[..4], &rest[4..]))
}

/// The board (type 2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Board {
    pub maker: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
    /// Identifying: hidden from copies on request.
    pub serial: Option<String>,
    pub asset_tag: Option<String>,
    /// "Motherboard", "Daughter board"...
    pub kind: Option<&'static str>,
    /// "Hosting board", "Replaceable"...
    pub features: Vec<&'static str>,
    pub location: Option<String>,
}

/// The boards' records (the first is the motherboard).
pub fn boards(t: &Smbios) -> Vec<Board> {
    t.of_kind(2)
        .map(|s| {
            let f = s.byte(0x09).unwrap_or(0);
            Board {
                maker: s.string(0x04),
                product: s.string(0x05),
                version: s.string(0x06),
                serial: s.string(0x07),
                asset_tag: s.string(0x08),
                features: [
                    (0, "Hosting board"),
                    (1, "Needs a daughter board"),
                    (2, "Removable"),
                    (3, "Replaceable"),
                    (4, "Hot-swappable"),
                ]
                .into_iter()
                .filter(|(b, _)| f & (1 << b) != 0)
                .map(|(_, n)| n)
                .collect(),
                location: s.string(0x0A),
                kind: s.byte(0x0D).and_then(|v| {
                    Some(match v {
                        0x03 => "Server blade",
                        0x04 => "Connectivity switch",
                        0x05 => "System management module",
                        0x06 => "Processor module",
                        0x07 => "I/O module",
                        0x08 => "Memory module",
                        0x09 => "Daughter board",
                        0x0A => "Motherboard",
                        0x0B => "Processor and memory module",
                        0x0C => "Processor and I/O module",
                        0x0D => "Interconnect board",
                        _ => return None,
                    })
                }),
            }
        })
        .collect()
}

/// The case (type 3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chassis {
    pub maker: Option<String>,
    /// "Desktop", "Laptop", "Mini PC"...
    pub kind: Option<&'static str>,
    pub lock: bool,
    pub version: Option<String>,
    /// Identifying: hidden from copies on request.
    pub serial: Option<String>,
    pub asset_tag: Option<String>,
    /// At power-on: the case, its power supply, its cooling ("Safe", "Warning"...).
    pub boot_state: Option<&'static str>,
    pub power_state: Option<&'static str>,
    pub thermal_state: Option<&'static str>,
    pub security: Option<&'static str>,
    /// Rack units, and how many power cords.
    pub height: Option<u8>,
    pub cords: Option<u8>,
    pub sku: Option<String>,
}

fn state(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "Safe",
        0x04 => "Warning",
        0x05 => "Critical",
        0x06 => "Non-recoverable",
        _ => return None,
    })
}

/// A case type byte (bits 6 to 0).
pub fn chassis_kind(v: u8) -> Option<&'static str> {
    const NAMES: &[&str] = &[
        "Desktop",
        "Low-profile desktop",
        "Pizza box",
        "Mini tower",
        "Tower",
        "Portable",
        "Laptop",
        "Notebook",
        "Hand-held",
        "Docking station",
        "All-in-one",
        "Sub-notebook",
        "Space-saving",
        "Lunch box",
        "Main server chassis",
        "Expansion chassis",
        "Sub-chassis",
        "Bus expansion chassis",
        "Peripheral chassis",
        "RAID chassis",
        "Rack mount chassis",
        "Sealed-case PC",
        "Multi-system chassis",
        "CompactPCI",
        "AdvancedTCA",
        "Blade",
        "Blade enclosure",
        "Tablet",
        "Convertible",
        "Detachable",
        "IoT gateway",
        "Embedded PC",
        "Mini PC",
        "Stick PC",
    ];
    match v & 0x7F {
        0..=2 => None,
        n => NAMES.get(n as usize - 3).copied(),
    }
}

/// The case's record.
pub fn chassis(t: &Smbios) -> Option<Chassis> {
    let s = t.of_kind(3).next()?;
    let ty = s.byte(0x05).unwrap_or(0);
    // The SKU string follows the contained elements' records (2.7).
    let sku = match (s.byte(0x13), s.byte(0x14)) {
        (Some(n), Some(m)) => s.string(0x15 + n as usize * m as usize),
        _ => None,
    };
    Some(Chassis {
        maker: s.string(0x04),
        kind: chassis_kind(ty),
        lock: ty & 0x80 != 0,
        version: s.string(0x06),
        serial: s.string(0x07),
        asset_tag: s.string(0x08),
        boot_state: s.byte(0x09).and_then(state),
        power_state: s.byte(0x0A).and_then(state),
        thermal_state: s.byte(0x0B).and_then(state),
        security: s.byte(0x0C).and_then(|v| {
            Some(match v {
                0x03 => "None",
                0x04 => "External interface locked out",
                0x05 => "External interface enabled",
                _ => return None,
            })
        }),
        height: s.byte(0x11).filter(|&h| h != 0),
        cords: s.byte(0x12).filter(|&c| c != 0),
        sku,
    })
}
