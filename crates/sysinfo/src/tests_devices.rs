//! The Graphics, Optical Drives, Audio and Peripherals pages on made-up devices.

use std::collections::HashMap;

use crate::copy;
use crate::cpu::RegValue;
use crate::devices::*;
use crate::devices_page::page;
use crate::edid;
use crate::live::{Gpu, Live};
use crate::model::Page;
use crate::os::View;
use crate::pci;
use crate::summary::Got;

const PANEL: &str = r"DISPLAY\XMP1234\5&MADE&0&UID256";
const PRINTERS: &str = r"SYSTEM\CurrentControlSet\Control\Print\Printers";

#[derive(Default)]
struct Pc {
    devices: Option<Vec<Device>>,
    screens: Option<Vec<Screen>>,
    values: HashMap<(String, String), RegValue>,
    keys: HashMap<String, Vec<String>>,
}

impl Pc {
    fn set(&mut self, key: &str, name: &str, value: RegValue) {
        self.values.insert((key.into(), name.into()), value);
    }
}

impl DeviceSystem for Pc {
    fn devices(&self) -> Option<Vec<Device>> {
        self.devices.clone()
    }
    fn screens(&self) -> Option<Vec<Screen>> {
        self.screens.clone()
    }
    fn reg(&self, _: View, key: &str, value: &str) -> Option<RegValue> {
        self.values.get(&(key.into(), value.into())).cloned()
    }
    fn subkeys(&self, _: View, key: &str) -> Option<Vec<String>> {
        self.keys.get(key).cloned()
    }
}

fn device(class: &str, instance: &str, name: &str, parent: Option<&str>) -> Device {
    Device {
        base: pci::Device {
            instance: instance.into(),
            name: name.into(),
            ..pci::Device::default()
        },
        class: class.into(),
        parent: parent.map(String::from),
        ..Device::default()
    }
}

fn text(s: &str) -> RegValue {
    RegValue::Str(s.into())
}

/// A page as it is copied, private details shown or hidden.
fn copied(id: &str, all: &Devices, now: Option<&Live>, hide: bool) -> String {
    copy::page_text(&shown(id, all, now), hide)
}

fn shown(id: &str, all: &Devices, now: Option<&Live>) -> Page {
    page(id, Got::Read(all), now).expect("one of its pages")
}

/// Windows says it of the adapter, the desktop and the monitor itself, each in its own place;
/// the three meet by the monitor's instance id, however its letters are written.
#[test]
fn a_monitor_has_its_mode_and_its_own_facts() {
    let mut pc = Pc {
        devices: Some(vec![device(
            class::MONITOR,
            PANEL,
            "Generic PnP Monitor",
            None,
        )]),
        screens: Some(vec![Screen {
            monitor: instance_of(&format!(
                r"\\?\{}#{{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}}",
                PANEL.to_lowercase().replace('\\', "#")
            )),
            adapter: "Example Graphics".into(),
            mode: Some(Mode {
                width: 1920,
                height: 1080,
                hertz: Some(60),
                bits: 32,
                at: (-1920, 0),
            }),
            primary: false,
        }]),
        ..Pc::default()
    };
    pc.set(
        &format!(r"SYSTEM\CurrentControlSet\Enum\{PANEL}\Device Parameters"),
        "EDID",
        RegValue::Binary(edid::tests::made_up().to_vec()),
    );
    let all = copied("graphics", &read(&pc), None, false);
    for has in [
        "Paper 27",
        "1920 x 1080 at 60 Hz",
        "beside the main screen, at -1920, 0",
        "2560 x 1440 at 59.95 Hz",
        "27.0 inches (59.7 x 33.6 cm)",
        "DisplayPort, 10 bits for each colour",
        "week 20 of 2024",
        "MON-0042",
        "Example Graphics",
    ] {
        assert!(all.contains(has), "{has}: {all}");
    }
    let hidden = copied("graphics", &read(&pc), None, true);
    assert!(!hidden.contains("MON-0042"), "{hidden}");
    // Without its own facts, and with none of the desktop's.
    pc.values.clear();
    pc.screens = Some(Vec::new());
    let less = copied("graphics", &read(&pc), None, false);
    assert!(less.contains("Generic PnP Monitor"), "{less}");
    assert!(less.contains("the desktop doesn't use it"), "{less}");
}

/// Two adapters of one name have each its own live values, and one Windows' list lacks (or
/// doesn't have yet) is there with its own.
#[test]
fn each_adapter_has_its_live_values_once() {
    let gpu = |name: &str, load: f64| Gpu {
        name: name.into(),
        load: Some(load),
        ..Gpu::default()
    };
    let live = Live {
        gpus: vec![gpu("Twin", 11.0), gpu("Twin", 22.0), gpu("Other", 33.0)],
        ..Live::default()
    };
    let all = Devices {
        devices: Some(vec![
            device(class::DISPLAY, r"PCI\A\1", "Twin", None),
            device(class::DISPLAY, r"PCI\A\2", "Twin", None),
        ]),
        ..Devices::default()
    };
    let p = shown("graphics", &all, Some(&live));
    let loads: Vec<(&str, &str)> = p
        .sections
        .iter()
        .flat_map(|s| s.items.iter().map(move |i| (s.title.as_str(), i)))
        .filter_map(|(title, i)| match i {
            crate::Item::Row(r) if r.label == "Load" => {
                assert!(r.bar.is_some(), "a load without its bar");
                Some((title, r.value.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        loads,
        [("Twin", "11 %"), ("Twin", "22 %"), ("Other", "33 %")]
    );
    // While the list is read, or can't be: the live values are there all the same.
    for got in [Got::Reading, Got::Failed, Got::Read(&Devices::default())] {
        let p = page("graphics", got, Some(&live)).expect("the page");
        assert!(copy::page_text(&p, false).contains("33 %"), "{got:?}");
    }
}

/// A keyboard is known by what it hangs on, however many devices are between; a list that goes in
/// a circle ends.
#[test]
fn a_device_is_connected_by_what_it_hangs_on() {
    let all = Devices {
        devices: Some(vec![
            device(
                class::KEYBOARD,
                r"HID\K\1",
                "Keys",
                Some(r"usb\VID_1234&PID_00AB\6&1"),
            ),
            device("", r"USB\VID_1234&PID_00AB\6&1", "Composite", None),
            device(class::KEYBOARD, r"ACPI\PNP0303\4", "Laptop keys", None),
            device(class::MOUSE, r"HID\A\1", "Round", Some(r"HID\B\1")),
            device("", r"HID\B\1", "About", Some(r"HID\A\1")),
        ]),
        ..Devices::default()
    };
    let link = |id: &str| all.link(all.by_id(id).expect("there"));
    assert_eq!(link(r"HID\K\1"), Some(Link::Usb));
    assert_eq!(link(r"ACPI\PNP0303\4"), Some(Link::BuiltIn));
    assert_eq!(link(r"HID\A\1"), None);
}

/// Windows calls an ISO file's drive, a fast USB box's and a SATA one alike "SCSI": what is above
/// them says which it is, and without that nothing is said.
#[test]
fn a_scsi_drive_is_connected_by_what_is_above_it() {
    let drive = |id: &str, on: Option<&str>| device(class::CDROM, id, id, on);
    let all = Devices {
        devices: Some(vec![
            drive(r"SCSI\ISO\1", Some(r"{8e7bd593}\HBA\1")),
            device(
                "",
                r"{8e7bd593}\HBA\1",
                "Virtual controller",
                Some(r"ROOT\VDRVROOT\0"),
            ),
            device("", r"ROOT\VDRVROOT\0", "Virtual drives", None),
            drive(r"SCSI\UASP\1", Some(r"USB\VID_1234&PID_00AB\S1")),
            device("", r"USB\VID_1234&PID_00AB\S1", "UASP", Some(r"PCI\X\1")),
            drive(r"SCSI\VM\1", Some(r"VMBUS\X\1")),
            device(
                "",
                r"VMBUS\X\1",
                "Machine's controller",
                Some(r"ACPI\VMBUS\0"),
            ),
            device("", r"ACPI\VMBUS\0", "Machine's bus", None),
            drive(r"SCSI\REAL\1", Some(r"PCI\X\1")),
            device("", r"PCI\X\1", "Controller", None),
            drive(r"SCSI\LOST\1", Some(r"PCI\GONE\1")),
            drive(r"IDE\OLD\1", None),
        ]),
        ..Devices::default()
    };
    let link = |id: &str| all.link(all.by_id(id).expect("there"));
    assert_eq!(link(r"SCSI\ISO\1"), Some(Link::Software));
    assert_eq!(link(r"SCSI\UASP\1"), Some(Link::Usb));
    assert_eq!(link(r"SCSI\VM\1"), Some(Link::Software));
    assert_eq!(link(r"SCSI\REAL\1"), Some(Link::Sata));
    assert_eq!(link(r"SCSI\LOST\1"), None);
    assert_eq!(link(r"IDE\OLD\1"), Some(Link::Sata));
}

/// What Windows didn't answer is said so, never as a fact: a device without a problem code isn't
/// said to work, nor a monitor to be unused, nor a PC to have no printer.
#[test]
fn a_failed_read_is_no_fact() {
    let panel = device(class::MONITOR, PANEL, "Panel", None);
    let mut pc = Pc {
        devices: Some(vec![panel]),
        ..Pc::default()
    };
    let screen = |monitor: Option<&str>| Screen {
        monitor: monitor.map(String::from),
        ..Screen::default()
    };
    // Not read at all; read without its mode; one that can't be told apart from this one.
    let unread = [
        None,
        Some(vec![screen(Some(PANEL))]),
        Some(vec![screen(None)]),
    ];
    for screens in unread {
        pc.screens = screens;
        let t = copied("graphics", &read(&pc), None, false);
        assert!(t.contains("State: Windows doesn't say"), "{t}");
        assert!(t.contains("Windows didn't say what is on it"), "{t}");
        assert!(!t.contains("doesn't use it"), "{t}");
    }
    let t = copied("peripherals", &read(&pc), None, false);
    assert!(t.contains("list of them couldn't be read"), "{t}");
    // Said: it works, the desktop has another monitor, and there is no printer.
    pc.screens = Some(vec![screen(Some(r"DISPLAY\OTHER\1"))]);
    pc.devices.as_mut().expect("the list")[0].base.problem = Some(0);
    pc.keys.insert(PRINTERS.into(), Vec::new());
    let t = copied("graphics", &read(&pc), None, false);
    assert!(t.contains("State: works"), "{t}");
    assert!(t.contains("the desktop doesn't use it"), "{t}");
    let t = copied("peripherals", &read(&pc), None, false);
    assert!(t.contains("Printers: none"), "{t}");
}

/// A list with more devices than are read says so on each page; one that just fits doesn't.
#[test]
fn a_cut_list_says_so() {
    let pc = |n: usize| Pc {
        devices: Some(vec![device("", r"ROOT\X\1", "One", None); n]),
        ..Pc::default()
    };
    for (n, cut) in [(MOST, false), (MOST + 1, true)] {
        let all = read(&pc(n));
        assert_eq!(all.devices.as_ref().map(Vec::len), Some(MOST));
        for id in ["graphics", "optical", "audio", "peripherals"] {
            let t = copied(id, &all, None, false);
            assert_eq!(t.contains("more than the 2048"), cut, "{id}: {t}");
        }
    }
}

/// A USB device's end of its id is its serial number, unless Windows made it up.
#[test]
fn a_usb_devices_ids_and_serial_number() {
    let one = |id: &str| device("", id, "", None);
    let stick = one(r"USB\VID_1234&PID_00AB\SER0001");
    assert_eq!(usb_ids(&stick).as_deref(), Some("1234:00AB"));
    assert_eq!(usb_serial(&stick), Some("SER0001"));
    assert_eq!(usb_serial(&one(r"USB\VID_1234&PID_00AB\6&2F&0&3")), None);
    let hub = one(r"USB\ROOT_HUB30\4&1&0&0");
    assert_eq!((usb_ids(&hub), usb_serial(&hub)), (None, None));
    // Ids with nothing, or with letters of more than one byte, where the numbers should be.
    for id in ["", "USB", r"USB\VID_", r"USB\VID_é1234&PID_ü\x", r"USB\\"] {
        assert_eq!(usb_ids(&one(id)), None, "{id}");
    }
    assert_eq!(
        instance_of(r"\\?\DISPLAY#X#1#{g}").as_deref(),
        Some(r"DISPLAY\X\1")
    );
    for path in ["", r"\\?\", r"\\?\DISPLAY#X", r"DISPLAY#X#1#{g}", r"\\?\##"] {
        assert_eq!(instance_of(path), None, "{path}");
    }
}

/// What a copy with details hidden leaves out: serial numbers, the names people give their
/// devices (wherever Windows repeats them), a printer's address, another PC's name.
#[test]
fn hidden_details_are_in_no_copy() {
    let radio = r"USB\VID_1234&PID_0002\RADIOSER";
    let mut pc = Pc {
        devices: Some(vec![
            device(class::BLUETOOTH, radio, "Example Radio", None),
            device(
                class::BLUETOOTH,
                r"BTHENUM\DEV\1",
                "Sam's Phones",
                Some(radio),
            ),
            device(
                class::MEDIA,
                r"BTHENUM\SND\1",
                "Sam's Phones Stereo",
                Some(radio),
            ),
            device(
                class::AUDIO_ENDPOINT,
                r"SWD\MMDEVAPI\{0.0.0.00000000}.{A}",
                "Headphones (Sam's Phones)",
                None,
            ),
            device(
                class::AUDIO_ENDPOINT,
                r"SWD\MMDEVAPI\{0.0.1.00000000}.{B}",
                "Microphone (Example)",
                None,
            ),
        ]),
        ..Pc::default()
    };
    let phone = device(
        class::PORTABLE,
        r"USB\VID_1234&PID_0004\PHONESER",
        "Alex's phone",
        None,
    );
    let mut broken = device("", r"USB\VID_1234&PID_0005\6&1", "Alex's phone modem", None);
    broken.base.problem = Some(28);
    // Windows lists a stick's volume as a portable device too: its label hides no other name.
    let stick = device(class::PORTABLE, r"SWD\WPDBUSENUM\1", "Radio", None);
    pc.devices
        .as_mut()
        .expect("the list")
        .extend([phone, broken, stick]);
    pc.keys
        .insert(PRINTERS.into(), vec!["Laser".into(), "Photo".into()]);
    pc.keys.insert(
        r"Printers\Connections".into(),
        vec![",,frontpc,desk".into()],
    );
    pc.set(&format!(r"{PRINTERS}\Laser"), "Port", text("192.0.2.40"));
    pc.set(&format!(r"{PRINTERS}\Photo"), "Port", text("USB001"));
    let all = read(&pc);
    let open = copied("peripherals", &all, None, false) + &copied("audio", &all, None, false);
    let hidden = copied("peripherals", &all, None, true) + &copied("audio", &all, None, true);
    for private in [
        "RADIOSER",
        "Sam's",
        "Alex's",
        "PHONESER",
        "192.0.2.40",
        "frontpc",
    ] {
        assert!(open.contains(private), "{private}: {open}");
        assert!(!hidden.contains(private), "{private}: {hidden}");
    }
    for plain in ["Example Radio", "Microphone (Example)", "Laser", "USB001"] {
        assert!(hidden.contains(plain), "{plain}: {hidden}");
    }
}

/// The default first; what a printer is set to; one listed twice is one.
#[test]
fn printers_come_from_the_registry() {
    let mut pc = Pc::default();
    let names = ["Zeta", "alpha", "ALPHA"].map(String::from).to_vec();
    pc.keys.insert(PRINTERS.into(), names);
    let zeta = format!(r"{PRINTERS}\Zeta");
    pc.set(&zeta, "Attributes", RegValue::Dword(0x8 | 0x400));
    pc.set(&zeta, "Printer Driver", text("Example Driver"));
    let device = r"Software\Microsoft\Windows NT\CurrentVersion\Windows";
    pc.set(device, "Device", text("zeta,winspool,Ne01:"));
    let found = read(&pc).printers.expect("the list");
    let names: Vec<&str> = found.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Zeta", "alpha"]);
    let first = &found[0];
    assert!(first.default && first.shared && first.offline && !first.remote);
    assert_eq!(first.driver.as_deref(), Some("Example Driver"));
    assert!(!found[1].default);
}

/// A device that doesn't work comes first, with what is wrong in words and its number.
#[test]
fn problems_come_first() {
    let mut bad = device("", r"PCI\X\1", "Mystery", None);
    bad.base.problem = Some(28);
    let mut fine = device(class::MOUSE, r"HID\M\1", "Mouse", None);
    fine.base.problem = Some(0);
    let all = Devices {
        devices: Some(vec![fine, bad]),
        ..Devices::default()
    };
    let p = shown("peripherals", &all, None);
    assert_eq!(p.sections[0].title, "Devices with a problem");
    let [crate::Item::Table(t)] = &p.sections[0].items[..] else {
        panic!("one table: {:?}", p.sections[0]);
    };
    assert_eq!(t.rows, [["Mystery", "no driver is installed for it", "28"]]);
}

/// A PC with nothing of a kind says so, on each page, and one whose list Windows didn't give says
/// that instead. An id that isn't one of the four has no page here.
#[test]
fn nothing_is_said_in_words() {
    let none = Devices {
        devices: Some(Vec::new()),
        ..Devices::default()
    };
    let has = [
        ("graphics", "none is connected"),
        ("optical", "none"),
        ("audio", "not in the list this Windows gives"),
        ("peripherals", "none is connected"),
    ];
    for (id, words) in has {
        let t = copied(id, &none, None, false);
        assert!(t.contains(words), "{id}: {t}");
        let t = copied(id, &Devices::default(), None, false);
        assert!(t.contains("didn't give its list"), "{id}: {t}");
    }
    assert_eq!(page("cpu", Got::Read(&none), None), None);
}

/// 2024-05-17 as a FILETIME.
#[test]
fn a_drivers_day() {
    let days = day_of(133_603_776_000_000_000);
    let mut d = device(class::CDROM, r"IDE\CD\1", "Drive", None);
    d.base.driver_version = Some("1.2".into());
    d.driver_day = days;
    d.driver_from = Some("Example".into());
    let all = Devices {
        devices: Some(vec![d]),
        ..Devices::default()
    };
    let t = copied("optical", &all, None, false);
    assert!(t.contains("1.2, 2024-05-17, from Example"), "{t}");
    assert!(t.contains("SATA or IDE"), "{t}");
    assert_eq!(day_of(0), None);
}
