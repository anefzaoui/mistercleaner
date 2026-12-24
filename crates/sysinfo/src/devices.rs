//! The devices Windows says are present, for the Graphics, Optical Drives, Audio and Peripherals
//! pages (#77): one list, read once a visit. Windows has all of it already (the device manager's
//! records and the registry), so no device is opened or asked anything here: none wakes up.

use std::collections::{HashMap, HashSet};

use crate::cpu::RegValue;
use crate::edid::{self, Edid};
use crate::os::View;
use crate::pci;

/// How many devices are read at most (a damaged list could go on for ever).
pub const MOST: usize = 2048;
/// How many printers.
const MOST_PRINTERS: usize = 256;

/// The kinds of device the pages show, by Windows' class ids (as the registry writes them, in
/// lower case, without braces). They are the same on every Windows; a kind only newer ones know
/// (cameras) is empty on the others.
pub mod class {
    pub const DISPLAY: &str = "4d36e968-e325-11ce-bfc1-08002be10318";
    pub const MONITOR: &str = "4d36e96e-e325-11ce-bfc1-08002be10318";
    pub const CDROM: &str = "4d36e965-e325-11ce-bfc1-08002be10318";
    pub const MEDIA: &str = "4d36e96c-e325-11ce-bfc1-08002be10318";
    pub const AUDIO_ENDPOINT: &str = "c166523c-fe0c-4a94-a586-f1a80cfbbf3e";
    pub const KEYBOARD: &str = "4d36e96b-e325-11ce-bfc1-08002be10318";
    pub const MOUSE: &str = "4d36e96f-e325-11ce-bfc1-08002be10318";
    pub const BLUETOOTH: &str = "e0cbf06c-cd8b-4647-bb8a-263b43f0f974";
    pub const CAMERA: &str = "ca3e7ab9-b4c3-4ae6-8251-579ef933890f";
    pub const IMAGE: &str = "6bdd1fc6-810f-11d0-bec7-08002be2092f";
    pub const BIOMETRIC: &str = "53d29ef7-377c-4d14-864b-eb3a85769359";
    pub const SMART_CARD_READER: &str = "50dd5230-ba8a-11d1-bf5d-0000f805f530";
    /// Phones, cameras and players that hold files.
    pub const PORTABLE: &str = "eec5ad98-8080-425f-922a-dabf3de3f69a";
    pub const PRINT_QUEUE: &str = "1ed2bbf9-11f0-4084-b21f-ad83a8e6dcdc";
}

/// One device, as Windows describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// Its ids, names, driver and problem: what is read of a PCI device, for any.
    pub base: pci::Device,
    /// Its class's id, as [`class`] has them.
    pub class: String,
    /// The driver's date, in days since 1970, and who gave the driver.
    pub driver_day: Option<i64>,
    pub driver_from: Option<String>,
    /// The device it is connected to, by its instance id.
    pub parent: Option<String>,
}

impl Device {
    /// Its instance id's first part: how Windows found it ("USB", "HID", "ACPI").
    fn found_by(&self) -> &str {
        self.base.instance.split('\\').next().unwrap_or("")
    }

    fn is_found_by(&self, name: &str) -> bool {
        self.found_by().eq_ignore_ascii_case(name)
    }

    /// Whether Windows says it doesn't work. None is also what it is when Windows didn't say
    /// ([`pci::Device::problem`] is none then, and 0 for a device that works).
    pub fn problem(&self) -> Option<u32> {
        self.base.problem.filter(|code| *code != 0)
    }
}

/// One screen of the desktop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    /// The monitor's instance id.
    pub monitor: Option<String>,
    /// The adapter's name.
    pub adapter: String,
    /// None: it couldn't be read.
    pub mode: Option<Mode>,
    pub primary: bool,
}

/// What a screen shows now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    /// Hertz, where Windows knows it (0 and 1 mean the hardware's own).
    pub hertz: Option<u32>,
    /// Bits for each pixel.
    pub bits: u32,
    /// Where its top left corner is on the desktop.
    pub at: (i32, i32),
}

/// One printer, as the registry lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Printer {
    pub name: String,
    pub driver: Option<String>,
    pub port: Option<String>,
    pub default: bool,
    pub shared: bool,
    /// Set to work offline by the user.
    pub offline: bool,
    /// On another PC: only its name and that PC's are known here.
    pub remote: bool,
}

/// What the four pages show.
#[derive(Clone, Debug, Default)]
pub struct Devices {
    /// None: the list couldn't be read.
    pub devices: Option<Vec<Device>>,
    /// There were more than [`MOST`]: the rest isn't here.
    pub cut: bool,
    /// None: they couldn't be read.
    pub screens: Option<Vec<Screen>>,
    /// Each monitor's EDID, by its instance id in lower case.
    pub edids: HashMap<String, Edid>,
    /// None: the list couldn't be read.
    pub printers: Option<Vec<Printer>>,
}

/// What they ask Windows. Every method only reads, and none opens a device.
pub trait DeviceSystem {
    /// Every device that is present, one more than [`MOST`] at most, which says that the list
    /// goes on; none if it couldn't be read.
    fn devices(&self) -> Option<Vec<Device>>;
    /// The desktop's screens with the mode each is in; none if they couldn't be read.
    fn screens(&self) -> Option<Vec<Screen>>;
    fn reg(&self, view: View, key: &str, value: &str) -> Option<RegValue>;
    /// The names of a key's subkeys; none if there is no such key, or it couldn't be read.
    fn subkeys(&self, view: View, key: &str) -> Option<Vec<String>>;
}

pub fn read(w: &dyn DeviceSystem) -> Devices {
    let mut cut = false;
    let devices = w.devices().map(|mut all| {
        cut = all.len() > MOST;
        all.truncate(MOST);
        all
    });
    let monitors = devices
        .iter()
        .flatten()
        .filter(|d| d.class == class::MONITOR);
    let edids = monitors
        .filter_map(|d| {
            let id = &d.base.instance;
            let key = format!(r"SYSTEM\CurrentControlSet\Enum\{id}\Device Parameters");
            let Some(RegValue::Binary(bytes)) = w.reg(View::Native, &key, "EDID") else {
                return None;
            };
            Some((id.to_lowercase(), edid::read(&bytes)?))
        })
        .collect();
    Devices {
        edids,
        screens: w.screens(),
        printers: printers(w),
        cut,
        devices,
    }
}

/// This PC's printers, and the account's on other PCs; none if this PC's couldn't be read.
fn printers(w: &dyn DeviceSystem) -> Option<Vec<Printer>> {
    const LOCAL: &str = r"SYSTEM\CurrentControlSet\Control\Print\Printers";
    const SHARED: u32 = 0x8;
    const WORK_OFFLINE: u32 = 0x400;
    // "Name,winspool,Ne01:": a name can't have a comma.
    let default = match w.reg(
        View::User,
        r"Software\Microsoft\Windows NT\CurrentVersion\Windows",
        "Device",
    ) {
        Some(RegValue::Str(s)) => s.split(',').next().unwrap_or("").to_lowercase(),
        _ => String::new(),
    };
    let is_default = |name: &str| !default.is_empty() && name.to_lowercase() == default;
    let local = w.subkeys(View::Native, LOCAL)?.into_iter().map(|name| {
        let key = format!(r"{LOCAL}\{name}");
        let text = |value: &str| match w.reg(View::Native, &key, value) {
            Some(RegValue::Str(s)) if !s.trim().is_empty() => Some(s),
            _ => None,
        };
        let flags = match w.reg(View::Native, &key, "Attributes") {
            Some(RegValue::Dword(n)) => n,
            _ => 0,
        };
        // The key's name has a comma for each backslash.
        let name = text("Name").unwrap_or(name);
        Printer {
            default: is_default(&name),
            driver: text("Printer Driver"),
            port: text("Port"),
            shared: flags & SHARED != 0,
            offline: flags & WORK_OFFLINE != 0,
            remote: false,
            name,
        }
    });
    // ",,server,printer" is \\server\printer.
    let remote = w.subkeys(View::User, r"Printers\Connections");
    let remote = remote.into_iter().flatten();
    let remote = remote.map(|key| {
        let name = key.replace(',', r"\");
        Printer {
            default: is_default(&name),
            remote: true,
            name,
            ..Printer::default()
        }
    });
    let mut seen = HashSet::new();
    let mut out: Vec<Printer> = local
        .chain(remote)
        .take(MOST_PRINTERS)
        .filter(|p| seen.insert(p.name.to_lowercase()))
        .collect();
    out.sort_by_key(|p| (!p.default, p.name.to_lowercase()));
    Some(out)
}

/// How a device is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Usb,
    Bluetooth,
    /// On the board: a laptop's own keyboard, a PS/2 port.
    BuiltIn,
    Pci,
    Sata,
    /// Made by a program: no hardware.
    Software,
}

impl Link {
    pub fn text(self) -> &'static str {
        match self {
            Link::Usb => "USB",
            Link::Bluetooth => "Bluetooth",
            Link::BuiltIn => "built in",
            Link::Pci => "PCI Express",
            Link::Sata => "SATA or IDE",
            Link::Software => "software",
        }
    }
}

impl Devices {
    fn all(&self) -> &[Device] {
        self.devices.as_deref().unwrap_or(&[])
    }

    /// The devices of these classes, by name.
    pub fn of(&self, classes: &[&str]) -> Vec<&Device> {
        let mut out: Vec<&Device> = self
            .all()
            .iter()
            .filter(|d| classes.contains(&d.class.as_str()))
            .collect();
        out.sort_by_key(|d| (d.base.name.to_lowercase(), d.base.instance.to_lowercase()));
        out
    }

    pub fn by_id(&self, instance: &str) -> Option<&Device> {
        let mut all = self.all().iter();
        all.find(|d| d.base.instance.eq_ignore_ascii_case(instance))
    }

    /// `d`, then what it is connected to, and so on up; it ends, whatever the list says.
    fn up<'a>(&'a self, d: &'a Device) -> impl Iterator<Item = &'a Device> {
        let next = move |d: &&'a Device| self.by_id(d.parent.as_deref()?);
        std::iter::successors(Some(d), next).take(16)
    }

    /// How `d` is connected: a keyboard is only "HID", and what that hangs on says how. Nor does
    /// "SCSI" say it: Windows calls the drives of a SATA controller so, those of a fast USB box
    /// (UASP) and an ISO file's, so it is SATA only when a controller of the PC's is above it.
    pub fn link(&self, d: &Device) -> Option<Link> {
        let (mut scsi, mut ide) = (false, false);
        let above = self.up(d).find_map(|d| {
            let by = d.found_by().to_ascii_uppercase();
            Some(match by.as_str() {
                "USB" | "USBSTOR" => Link::Usb,
                "BTH" | "BTHENUM" | "BTHLE" | "BTHLEDEVICE" | "BTHHFENUM" => Link::Bluetooth,
                "ACPI" => Link::BuiltIn,
                "PCI" => Link::Pci,
                "ROOT" | "SW" | "SWD" | "VMBUS" => Link::Software,
                other => {
                    scsi |= other == "SCSI";
                    ide |= other == "IDE";
                    return None;
                }
            })
        });
        match above {
            Some(Link::Pci | Link::BuiltIn) if scsi || ide => Some(Link::Sata),
            None if ide => Some(Link::Sata),
            other => other,
        }
    }

    /// The game controllers: Windows has no class for them, but their ids say joystick or
    /// gamepad.
    pub fn game_controllers(&self) -> Vec<&Device> {
        let is_one = |id: &String| {
            let id = id.to_ascii_uppercase();
            id.contains("UP:0001_U:0004") || id.contains("UP:0001_U:0005")
        };
        let mut out: Vec<&Device> = self
            .all()
            .iter()
            .filter(|d| d.base.hardware_ids.iter().any(is_one))
            .collect();
        out.sort_by_key(|d| d.base.name.to_lowercase());
        out
    }

    /// Each whole USB device, hubs included: not the parts a device with several is made of.
    pub fn usb(&self) -> Vec<&Device> {
        let whole = |d: &&Device| {
            d.is_found_by("USB") && !d.base.instance.to_ascii_uppercase().contains("&MI_")
        };
        let mut out: Vec<&Device> = self.all().iter().filter(whole).collect();
        out.sort_by_key(|d| (d.base.name.to_lowercase(), d.base.instance.to_lowercase()));
        out
    }

    /// The devices Windows says don't work.
    pub fn with_problems(&self) -> Vec<&Device> {
        self.all()
            .iter()
            .filter(|d| d.problem().is_some())
            .collect()
    }

    /// The screen a monitor shows.
    pub fn screen(&self, monitor: &Device) -> Option<&Screen> {
        let id = &monitor.base.instance;
        self.screens.iter().flatten().find(|s| {
            s.monitor
                .as_ref()
                .is_some_and(|m| m.eq_ignore_ascii_case(id))
        })
    }

    pub fn edid(&self, monitor: &Device) -> Option<&Edid> {
        self.edids.get(&monitor.base.instance.to_lowercase())
    }
}

/// A USB device's vendor and product ids: "046D:C52B".
pub fn usb_ids(d: &Device) -> Option<String> {
    let part = |id: &str, name: &str| {
        let at = id.find(name)? + name.len();
        let hex = id.get(at..at + 4)?;
        let ok = hex.bytes().all(|b| b.is_ascii_hexdigit());
        ok.then(|| hex.to_string())
    };
    let id = d.base.instance.to_ascii_uppercase();
    Some(format!("{}:{}", part(&id, "VID_")?, part(&id, "PID_")?))
}

/// A USB device's serial number: the end of its instance id, unless Windows made that up, which
/// it shows by an ampersand in it.
pub fn usb_serial(d: &Device) -> Option<&str> {
    let mut parts = d.base.instance.splitn(3, '\\');
    let (_, ids, serial) = (parts.next()?, parts.next()?, parts.next()?);
    let hub = ids.to_ascii_uppercase().starts_with("ROOT_HUB");
    (!hub && !serial.is_empty() && !serial.contains('&')).then_some(serial)
}

/// The instance id in a device interface's path: `\\?\DISPLAY#XMP1234#5&1a&0&UID256#{...}` is
/// `DISPLAY\XMP1234\5&1a&0&UID256`.
pub fn instance_of(path: &str) -> Option<String> {
    let rest = path.strip_prefix(r"\\?\")?;
    let parts: Vec<&str> = rest.split('#').collect();
    match parts[..] {
        [by, id, instance, ..] if !by.is_empty() && !id.is_empty() && !instance.is_empty() => {
            Some(format!(r"{by}\{id}\{instance}"))
        }
        _ => None,
    }
}

/// The day of a FILETIME, in days since 1970.
pub fn day_of(filetime: u64) -> Option<i64> {
    Some(crate::os::filetime_unix(filetime)?.div_euclid(86_400))
}

/// A device's problem code in plain words; the numbers are Windows' own (`cfg.h`).
pub fn problem_text(code: u32) -> &'static str {
    match code {
        1 => "it isn't set up right, or its driver is missing",
        3 => "its driver may be damaged, or memory ran short",
        9 => "it describes itself wrongly to Windows",
        10 => "it couldn't be started",
        12 => "it found no free resources: another device has them",
        14 => "it needs a restart of the PC",
        16 => "Windows can't tell all it needs",
        18 => "its driver has to be installed again",
        19 => "its settings in the registry are damaged",
        21 => "Windows is removing it",
        22 => "it was turned off by a person",
        24 => "it isn't there, doesn't work right, or lacks a driver",
        28 => "no driver is installed for it",
        29 => "the firmware gave it no resources: it may be off in the setup",
        31 | 37 | 39 => "Windows can't load its driver",
        32 => "its driver's service is turned off",
        38 => "an earlier copy of its driver is still in memory",
        43 => "it reported a problem and was stopped",
        45 => "it isn't connected",
        47 => "it is ready to be unplugged",
        48 => "its driver is blocked: it is known to cause trouble",
        52 => "its driver has no signature Windows accepts",
        _ => "Windows gives no more than the number",
    }
}
