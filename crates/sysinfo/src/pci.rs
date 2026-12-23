//! PCI devices as Windows lists them (SetupAPI's "PCI" enumerator): their ids from the hardware
//! ids ("PCI\VEN_8086&DEV_7A04&SUBSYS_...&REV_11"), their class from the class code
//! ("PCI\CC_060100"), and their PCI Express link. Every name here is from the PCI-SIG's public
//! class code list; the device's own name is Windows' (its driver's description).

/// One PCI device, as Windows describes it (win32.rs reads it). Every text is the system's and
/// can be anything: the readers below cap and check it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// Its device instance id ("PCI\VEN_8086&DEV_7A04&...\3&11583659&0&F8"), for its own icon.
    pub instance: String,
    /// Windows' name for it (the friendly name, else the description).
    pub name: String,
    pub hardware_ids: Vec<String>,
    pub compatible_ids: Vec<String>,
    /// Bus number and address (device in the high word, function in the low).
    pub bus: Option<u32>,
    pub address: Option<u32>,
    /// The driver's service and version, and the device's maker as its driver names it.
    pub service: Option<String>,
    pub driver_version: Option<String>,
    pub maker: Option<String>,
    /// Device Manager's class ("Display", "System").
    pub class_name: Option<String>,
    /// What kind of PCI device it is (`DEVPKEY_PciDevice_DeviceType`, Windows 8 on): an
    /// endpoint, a root port, a part built into the chipset...
    pub kind: Option<u32>,
    /// PCI Express: the link's speed (1 = 2.5 GT/s ... 6 = 64 GT/s) and lanes, now and at most.
    pub link: Option<(u32, u32)>,
    pub link_max: Option<(u32, u32)>,
    /// The device's problem code (Device Manager's "Code 10"...), 0 when it works.
    pub problem: Option<u32>,
}

/// The ids a hardware id carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ids {
    pub vendor: Option<u16>,
    pub device: Option<u16>,
    pub subsystem: Option<u32>,
    pub revision: Option<u8>,
    /// Base class, subclass, programming interface.
    pub class: Option<(u8, u8, Option<u8>)>,
}

fn hex<T: TryFrom<u32>>(s: &str, digits: usize) -> Option<T> {
    let s = s.get(..digits)?;
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    T::try_from(u32::from_str_radix(s, 16).ok()?).ok()
}

/// The ids in a device's hardware and compatible ids: the longest hardware id has the vendor,
/// device, subsystem and revision; a compatible id has the class code.
pub fn ids(d: &Device) -> Ids {
    let mut out = Ids::default();
    for id in d.hardware_ids.iter().chain(&d.compatible_ids).take(64) {
        let Some(rest) = id
            .get(..4)
            .filter(|p| p.eq_ignore_ascii_case("PCI\\"))
            .map(|_| &id[4..])
        else {
            continue;
        };
        for part in rest.split('&').take(8) {
            let up = part.to_ascii_uppercase();
            if let Some(v) = up.strip_prefix("VEN_") {
                out.vendor = out.vendor.or(hex(v, 4));
            } else if let Some(v) = up.strip_prefix("DEV_") {
                out.device = out.device.or(hex(v, 4));
            } else if let Some(v) = up.strip_prefix("SUBSYS_") {
                out.subsystem = out.subsystem.or(hex(v, 8));
            } else if let Some(v) = up.strip_prefix("REV_") {
                out.revision = out.revision.or(hex(v, 2));
            } else if let Some(v) = up.strip_prefix("CC_") {
                let base = hex(v, 2);
                let sub = v.get(2..).and_then(|r| hex(r, 2));
                let prog = v.get(4..).and_then(|r| hex(r, 2));
                if let (Some(b), Some(s)) = (base, sub) {
                    // The longer form (with the interface) wins.
                    if out.class.is_none_or(|c| c.2.is_none() && prog.is_some()) {
                        out.class = Some((b, s, prog));
                    }
                }
            }
        }
    }
    out
}

/// Bus, device and function from Windows' bus number and address.
pub fn location(d: &Device) -> Option<(u32, u32, u32)> {
    let a = d.address?;
    Some((d.bus?, a >> 16, a & 0xFFFF))
}

/// A PCI Express link speed code as a generation and its rate: "PCIe 4.0 (16 GT/s)".
pub fn link_speed(code: u32) -> Option<&'static str> {
    Some(match code {
        1 => "PCIe 1.0 (2.5 GT/s)",
        2 => "PCIe 2.0 (5 GT/s)",
        3 => "PCIe 3.0 (8 GT/s)",
        4 => "PCIe 4.0 (16 GT/s)",
        5 => "PCIe 5.0 (32 GT/s)",
        6 => "PCIe 6.0 (64 GT/s)",
        7 => "PCIe 7.0 (128 GT/s)",
        _ => return None,
    })
}

/// The short generation of a link speed code: "4.0".
fn gen_of(code: u32) -> Option<&'static str> {
    Some(match code {
        1 => "1.0",
        2 => "2.0",
        3 => "3.0",
        4 => "4.0",
        5 => "5.0",
        6 => "6.0",
        7 => "7.0",
        _ => return None,
    })
}

/// What a device's link cell says when it has no PCI Express link to show, by its kind.
pub fn no_link(d: &Device) -> &'static str {
    match d.kind {
        Some(0) => "PCI",
        Some(1) => "PCI-X",
        // Built into the chipset or processor: no link of its own.
        Some(4) | Some(10) => "built in",
        Some(8) => "bridge to PCI",
        _ => "not reported",
    }
}

/// A device's link as a cell: "4.0 x8", "3.0 x4 (max 4.0 x4)"; none when it isn't PCI Express
/// or Windows doesn't say (Windows 7 and 8.1 may not).
pub fn link_text(d: &Device) -> Option<String> {
    let (speed, width) = d.link?;
    let now = format!("{} x{}", gen_of(speed)?, width.min(64));
    match d.link_max {
        Some(max) if max != (speed, width) => match gen_of(max.0) {
            Some(g) => Some(format!("{now} (max {g} x{})", max.1.min(64))),
            None => Some(now),
        },
        _ => Some(now),
    }
}

/// What a device's link carries now, in GB/s each way (after the encoding's share), for sorting;
/// none when it isn't PCI Express or Windows doesn't say.
pub fn link_rate(d: &Device) -> Option<f64> {
    let (speed, width) = d.link?;
    let lane = match speed {
        1 => 0.25,
        2 => 0.5,
        3 => 0.985,
        4 => 1.969,
        5 => 3.938,
        6 => 7.563,
        7 => 15.125,
        _ => return None,
    };
    Some(lane * f64::from(width.min(64)))
}

/// A place on the PCI buses (segment, bus, device, function) as one number, for sorting.
pub fn location_key(seg: u32, bus: u32, dev: u32, func: u32) -> f64 {
    f64::from(seg) * 2f64.powi(24)
        + f64::from(bus) * 256.0
        + f64::from(dev.min(31)) * 8.0
        + f64::from(func.min(7))
}

/// The PCI-SIG's name of a class code (base class and subclass; the interface where it tells
/// something people know, such as a USB controller's version).
pub fn class_name(base: u8, sub: u8, prog: Option<u8>) -> &'static str {
    match (base, sub, prog) {
        (0x00, 0x01, _) => "VGA-compatible device",
        (0x00, _, _) => "Unclassified device",
        (0x01, 0x00, _) => "SCSI controller",
        (0x01, 0x01, _) => "IDE controller",
        (0x01, 0x04, _) => "RAID controller",
        (0x01, 0x05, _) => "ATA controller",
        (0x01, 0x06, Some(0x01)) => "SATA controller (AHCI)",
        (0x01, 0x06, _) => "SATA controller",
        (0x01, 0x07, _) => "SAS controller",
        (0x01, 0x08, Some(0x02)) => "NVMe controller",
        (0x01, 0x08, _) => "Non-volatile memory controller",
        (0x01, _, _) => "Storage controller",
        (0x02, 0x00, _) => "Ethernet controller",
        (0x02, 0x80, _) => "Network controller",
        (0x02, _, _) => "Network controller",
        (0x03, 0x00, _) => "VGA-compatible controller",
        (0x03, 0x02, _) => "3D controller",
        (0x03, _, _) => "Display controller",
        (0x04, 0x00, _) => "Video device",
        (0x04, 0x01, _) => "Audio device",
        (0x04, 0x03, _) => "High Definition Audio controller",
        (0x04, _, _) => "Multimedia controller",
        (0x05, 0x00, _) => "RAM controller",
        (0x05, _, _) => "Memory controller",
        (0x06, 0x00, _) => "Host bridge",
        (0x06, 0x01, _) => "ISA bridge",
        (0x06, 0x04, _) => "PCI-to-PCI bridge",
        (0x06, 0x09, _) => "PCI-to-PCI bridge",
        (0x06, 0x80, _) => "Bridge",
        (0x06, _, _) => "Bridge",
        (0x07, 0x00, _) => "Serial controller",
        (0x07, 0x80, _) => "Communication controller",
        (0x07, _, _) => "Communication controller",
        (0x08, 0x00, _) => "Interrupt controller",
        (0x08, 0x01, _) => "DMA controller",
        (0x08, 0x02, _) => "Timer",
        (0x08, 0x03, _) => "Real-time clock",
        (0x08, 0x05, _) => "SD host controller",
        (0x08, 0x06, _) => "IOMMU",
        (0x08, _, _) => "System peripheral",
        (0x09, _, _) => "Input device controller",
        (0x0A, _, _) => "Docking station",
        (0x0B, _, _) => "Processor",
        (0x0C, 0x00, _) => "FireWire controller",
        (0x0C, 0x03, Some(0x00)) => "USB 1.1 controller (UHCI)",
        (0x0C, 0x03, Some(0x10)) => "USB 1.1 controller (OHCI)",
        (0x0C, 0x03, Some(0x20)) => "USB 2.0 controller (EHCI)",
        (0x0C, 0x03, Some(0x30)) => "USB 3 controller (xHCI)",
        (0x0C, 0x03, Some(0x40)) => "USB4 host interface",
        (0x0C, 0x03, _) => "USB controller",
        (0x0C, 0x05, _) => "SMBus controller",
        (0x0C, 0x07, _) => "IPMI interface",
        (0x0C, 0x80, _) => "Serial bus controller",
        (0x0C, _, _) => "Serial bus controller",
        (0x0D, _, _) => "Wireless controller",
        (0x0E, _, _) => "Intelligent controller",
        (0x0F, _, _) => "Satellite communication controller",
        (0x10, _, _) => "Encryption controller",
        (0x11, _, _) => "Signal processing controller",
        (0x12, _, _) => "Processing accelerator",
        (0x13, _, _) => "Non-essential instrumentation",
        (0x40, _, _) => "Co-processor",
        _ => "Other device",
    }
}
