//! The Motherboard category: the board, the PC and its case, the firmware (BIOS or UEFI), the
//! chipset, the PCI devices and the board's slots and ports, as the firmware's tables (SMBIOS)
//! and Windows' device list give them. Every SMBIOS offset and value here is DMTF's public
//! specification (DSP0134); every reader is bounds-checked, since the table is the firmware's
//! and can hold anything.

use crate::cpu::RegValue;
use crate::fmt;
use crate::model::*;
use crate::pci;
use crate::smbios::{self, Smbios, Structure};

/// How the PC started Windows: its firmware's kind, as Windows reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Firmware {
    #[default]
    Unknown,
    /// A legacy BIOS (or UEFI's compatibility mode).
    Bios,
    Uefi,
}

impl Firmware {
    pub fn name(self) -> &'static str {
        match self {
            Firmware::Unknown => "unknown",
            Firmware::Bios => "Legacy BIOS",
            Firmware::Uefi => "UEFI",
        }
    }
}

/// What the Motherboard page asks Windows. Every method only reads.
pub trait BoardSystem {
    /// Windows' build number (7601 is Windows 7 SP1).
    fn build(&self) -> u32;
    /// `GetSystemFirmwareTable('RSMB', 0)`'s buffer.
    fn smbios(&self) -> Option<Vec<u8>>;
    /// Every PCI device that is present (SetupAPI's "PCI" enumerator); none if the list
    /// couldn't be read.
    fn pci_devices(&self) -> Option<Vec<pci::Device>>;
    /// How Windows was started: UEFI or legacy BIOS.
    fn firmware(&self) -> Firmware;
    /// A value under HKEY_LOCAL_MACHINE (Windows' copy of the firmware's names).
    fn reg(&self, key: &str, value: &str) -> Option<RegValue>;
}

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

/// An expansion slot (type 9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    /// The board's label ("PCIEX16_1", "M2_1").
    pub name: Option<String>,
    /// "PCI Express Gen 4 x16", "M.2 Socket 3 (key M)"...
    pub kind: Option<&'static str>,
    /// "x16", "64 bit"...
    pub width: Option<&'static str>,
    /// Some(true) in use, Some(false) free; none when the firmware doesn't know.
    pub in_use: Option<bool>,
    /// "Short", "Long"...
    pub length: Option<&'static str>,
    /// Segment, bus, device and function of what sits in it (2.6).
    pub address: Option<(u16, u8, u8, u8)>,
}

/// A slot type byte.
pub fn slot_kind(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "ISA",
        0x04 => "MCA",
        0x05 => "EISA",
        0x06 => "PCI",
        0x07 => "PC Card (PCMCIA)",
        0x08 => "VESA local bus",
        0x09 => "Proprietary",
        0x0A => "Processor card",
        0x0B => "Proprietary memory card",
        0x0C => "I/O riser card",
        0x0D => "NuBus",
        0x0E => "PCI 66 MHz",
        0x0F => "AGP",
        0x10 => "AGP 2X",
        0x11 => "AGP 4X",
        0x12 => "PCI-X",
        0x13 => "AGP 8X",
        0x14 => "M.2 Socket 1-DP (key A)",
        0x15 => "M.2 Socket 1-SD (key E)",
        0x16 => "M.2 Socket 2 (key B)",
        0x17 => "M.2 Socket 3 (key M)",
        0x18..=0x1C => "MXM",
        0x1D | 0x1E => "MXM 3.0",
        0x1F => "U.2 (PCI Express Gen 2)",
        0x20 => "U.2 (PCI Express Gen 3)",
        0x21..=0x23 => "PCI Express Mini",
        0x24 => "U.2 (PCI Express Gen 4)",
        0x25 => "U.2 (PCI Express Gen 5)",
        0x26 | 0x27 => "OCP NIC 3.0",
        0x28 => "OCP NIC",
        0x30 => "CXL Flexbus 1.0",
        0xA0..=0xA4 => "PC-98",
        0xA5 => "PCI Express",
        0xA6 => "PCI Express x1",
        0xA7 => "PCI Express x2",
        0xA8 => "PCI Express x4",
        0xA9 => "PCI Express x8",
        0xAA => "PCI Express x16",
        0xAB => "PCI Express Gen 2",
        0xAC => "PCI Express Gen 2 x1",
        0xAD => "PCI Express Gen 2 x2",
        0xAE => "PCI Express Gen 2 x4",
        0xAF => "PCI Express Gen 2 x8",
        0xB0 => "PCI Express Gen 2 x16",
        0xB1 => "PCI Express Gen 3",
        0xB2 => "PCI Express Gen 3 x1",
        0xB3 => "PCI Express Gen 3 x2",
        0xB4 => "PCI Express Gen 3 x4",
        0xB5 => "PCI Express Gen 3 x8",
        0xB6 => "PCI Express Gen 3 x16",
        0xB8 => "PCI Express Gen 4",
        0xB9 => "PCI Express Gen 4 x1",
        0xBA => "PCI Express Gen 4 x2",
        0xBB => "PCI Express Gen 4 x4",
        0xBC => "PCI Express Gen 4 x8",
        0xBD => "PCI Express Gen 4 x16",
        0xBE => "PCI Express Gen 5",
        0xBF => "PCI Express Gen 5 x1",
        0xC0 => "PCI Express Gen 5 x2",
        0xC1 => "PCI Express Gen 5 x4",
        0xC2 => "PCI Express Gen 5 x8",
        0xC3 => "PCI Express Gen 5 x16",
        0xC4 => "PCI Express Gen 6 or later",
        0xC5 => "EDSFF E1",
        0xC6 => "EDSFF E3",
        _ => return None,
    })
}

/// A slot's data bus width byte.
fn bus_width(v: u8) -> Option<&'static str> {
    Some(match v {
        0x03 => "8 bit",
        0x04 => "16 bit",
        0x05 => "32 bit",
        0x06 => "64 bit",
        0x07 => "128 bit",
        0x08 => "x1",
        0x09 => "x2",
        0x0A => "x4",
        0x0B => "x8",
        0x0C => "x12",
        0x0D => "x16",
        0x0E => "x32",
        _ => return None,
    })
}

/// Every expansion slot.
pub fn slots(t: &Smbios) -> Vec<Slot> {
    t.of_kind(9)
        .map(|s| {
            let address = match (s.word(0x0D), s.byte(0x0F), s.byte(0x10)) {
                // All ones: not a PCI slot, or nothing to say.
                (Some(seg), Some(bus), Some(df)) if !(bus == 0xFF && df == 0xFF) => {
                    Some((seg, bus, df >> 3, df & 7))
                }
                _ => None,
            };
            Slot {
                name: s.string(0x04),
                kind: s.byte(0x05).and_then(slot_kind),
                width: s.byte(0x06).and_then(bus_width),
                in_use: match s.byte(0x07) {
                    Some(0x03) => Some(false),
                    Some(0x04) => Some(true),
                    _ => None,
                },
                length: s.byte(0x08).and_then(|v| {
                    Some(match v {
                        0x03 => "Short",
                        0x04 => "Long",
                        0x05 => "2.5\" drive",
                        0x06 => "3.5\" drive",
                        _ => return None,
                    })
                }),
                address,
            }
        })
        .collect()
}

/// A port on the board or the case (type 8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Port {
    /// The board's label inside the case, and the case's label outside.
    pub inside: Option<String>,
    pub outside: Option<String>,
    /// "USB", "Network", "Audio"...
    pub kind: Option<&'static str>,
    /// The connector inside and outside ("RJ-45", "USB Type-C"...).
    pub connector: Option<&'static str>,
}

fn connector(v: u8) -> Option<&'static str> {
    Some(match v {
        0x01 => "Centronics",
        0x02 => "Mini Centronics",
        0x03 => "Proprietary",
        0x04 => "DB-25 male",
        0x05 => "DB-25 female",
        0x06 => "DB-15 male",
        0x07 => "DB-15 female",
        0x08 => "DB-9 male",
        0x09 => "DB-9 female",
        0x0A => "RJ-11",
        0x0B => "RJ-45",
        0x0C => "50-pin MiniSCSI",
        0x0D => "Mini-DIN",
        0x0E => "Micro-DIN",
        0x0F => "PS/2",
        0x10 => "Infrared",
        0x11 => "HP-HIL",
        0x12 => "USB",
        0x13 => "SSA SCSI",
        0x14 | 0x15 => "DIN-8",
        0x16 => "On-board IDE",
        0x17 => "On-board floppy",
        0x18..=0x1B => "Pin header",
        0x1C => "CD audio input",
        0x1D | 0x1E => "Mini Centronics",
        0x1F => "Mini-jack",
        0x20 => "BNC",
        0x21 => "FireWire",
        0x22 => "SAS/SATA",
        0x23 => "USB Type-C",
        0xA0..=0xA4 => "PC-98",
        _ => return None,
    })
}

fn port_kind(v: u8) -> Option<&'static str> {
    Some(match v {
        0x01..=0x05 => "Parallel",
        0x06..=0x09 => "Serial",
        0x0A | 0x17 | 0x18 => "SCSI",
        0x0B => "MIDI",
        0x0C => "Joystick",
        0x0D => "Keyboard",
        0x0E => "Mouse",
        0x0F => "SSA SCSI",
        0x10 => "USB",
        0x11 => "FireWire",
        0x12..=0x15 => "PC Card",
        0x16 => "Access bus",
        0x19..=0x1B => "PC-98",
        0x1C => "Video",
        0x1D => "Audio",
        0x1E => "Modem",
        0x1F => "Network",
        0x20 => "SATA",
        0x21 => "SAS",
        0x22 => "Multi-function display",
        0x23 => "Thunderbolt",
        0xA0 | 0xA1 => "Serial (8251)",
        _ => return None,
    })
}

/// Every port the firmware lists.
pub fn ports(t: &Smbios) -> Vec<Port> {
    t.of_kind(8)
        .map(|s| Port {
            inside: s.string(0x04),
            outside: s.string(0x06),
            kind: s.byte(0x08).and_then(port_kind),
            connector: s
                .byte(0x07)
                .and_then(connector)
                .or_else(|| s.byte(0x05).and_then(connector)),
        })
        .collect()
}

/// A device built into the board (types 10 and 41).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Onboard {
    pub name: Option<String>,
    /// "Ethernet", "Sound", "SATA controller"...
    pub kind: Option<&'static str>,
    pub enabled: bool,
    /// Segment, bus, device and function (type 41).
    pub address: Option<(u16, u8, u8, u8)>,
}

fn onboard_kind(v: u8) -> Option<&'static str> {
    Some(match v & 0x7F {
        0x03 => "Video",
        0x04 => "SCSI controller",
        0x05 => "Ethernet",
        0x06 => "Token Ring",
        0x07 => "Sound",
        0x08 => "PATA controller",
        0x09 => "SATA controller",
        0x0A => "SAS controller",
        0x0B => "Wireless LAN",
        0x0C => "Bluetooth",
        0x0D => "WWAN",
        0x0E => "eMMC",
        0x0F => "NVMe controller",
        0x10 => "UFS controller",
        _ => return None,
    })
}

/// Every built-in device: the newer records (type 41) when there are any, else the old ones
/// (type 10, two bytes per device).
pub fn onboard(t: &Smbios) -> Vec<Onboard> {
    let new: Vec<Onboard> = t
        .of_kind(41)
        .map(|s| {
            let ty = s.byte(0x05).unwrap_or(0);
            Onboard {
                name: s.string(0x04),
                kind: onboard_kind(ty),
                enabled: ty & 0x80 != 0,
                address: match (s.word(0x07), s.byte(0x09), s.byte(0x0A)) {
                    (Some(seg), Some(bus), Some(df)) if !(bus == 0xFF && df == 0xFF) => {
                        Some((seg, bus, df >> 3, df & 7))
                    }
                    _ => None,
                },
            }
        })
        .collect();
    if !new.is_empty() {
        return new;
    }
    let mut old = Vec::new();
    for s in t.of_kind(10) {
        // At most 64 devices per record: a length byte can't say more.
        let n = (s.data.len().saturating_sub(4) / 2).min(64);
        for k in 0..n {
            let o = 4 + 2 * k;
            let ty = s.byte(o).unwrap_or(0);
            old.push(Onboard {
                name: s.string(o + 1),
                kind: onboard_kind(ty),
                enabled: ty & 0x80 != 0,
                address: None,
            });
        }
    }
    old
}

/// Everything read for the Motherboard page.
#[derive(Clone, Debug, Default)]
pub struct BoardFacts {
    pub build: u32,
    /// The firmware's table was read (false: Windows gave none).
    pub has_table: bool,
    pub smbios_version: Option<String>,
    pub bios: Option<Bios>,
    pub system: Option<System>,
    pub boards: Vec<Board>,
    pub chassis: Option<Chassis>,
    pub slots: Vec<Slot>,
    pub ports: Vec<Port>,
    pub onboard: Vec<Onboard>,
    /// The PCI devices, by bus, device and function; none if the list couldn't be read.
    pub pci: Option<Vec<pci::Device>>,
    pub firmware: Firmware,
    /// Windows' copy of the firmware's names (`HARDWARE\DESCRIPTION\System\BIOS`), for a PC
    /// whose table can't be read.
    pub reg_board: Option<String>,
    pub reg_bios: Option<String>,
}

/// The most PCI devices listed: a real PC has well under a hundred.
pub const MAX_PCI: usize = 512;
/// The longest text kept from a device's or the firmware's strings.
pub const MAX_TEXT: usize = 256;

/// `s` cut to [`MAX_TEXT`] characters, its control characters dropped.
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Reads every fact.
pub fn read(sys: &impl BoardSystem) -> BoardFacts {
    let table = sys.smbios().and_then(|b| smbios::parse(&b));
    let reg = |v: &str| match sys.reg(r"HARDWARE\DESCRIPTION\System\BIOS", v) {
        Some(RegValue::Str(s)) => Some(clean(&s)).filter(|s| !smbios::placeholder(s)),
        _ => None,
    };
    let join = |parts: Vec<Option<String>>| {
        let v: Vec<String> = parts.into_iter().flatten().collect();
        (!v.is_empty()).then(|| v.join(" "))
    };
    let mut pci = sys.pci_devices().map(|mut v| {
        v.truncate(MAX_PCI);
        for d in &mut v {
            d.name = clean(&d.name);
        }
        v.sort_by_key(|d| pci::location(d).unwrap_or((u32::MAX, u32::MAX, u32::MAX)));
        v
    });
    if let Some(v) = &mut pci {
        v.dedup_by(|a, b| a.instance == b.instance);
    }
    BoardFacts {
        build: sys.build(),
        has_table: table.is_some(),
        smbios_version: table.as_ref().map(|t| t.version()),
        bios: table.as_ref().and_then(bios),
        system: table.as_ref().and_then(system),
        boards: table.as_ref().map(boards).unwrap_or_default(),
        chassis: table.as_ref().and_then(chassis),
        slots: table.as_ref().map(slots).unwrap_or_default(),
        ports: table.as_ref().map(ports).unwrap_or_default(),
        onboard: table.as_ref().map(onboard).unwrap_or_default(),
        pci,
        firmware: sys.firmware(),
        reg_board: join(vec![
            reg("BaseBoardManufacturer"),
            reg("BaseBoardProduct"),
            reg("BaseBoardVersion"),
        ]),
        reg_bios: join(vec![
            reg("BIOSVendor"),
            reg("BIOSVersion"),
            reg("BIOSReleaseDate"),
        ]),
    }
}
