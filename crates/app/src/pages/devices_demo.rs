//! A made-up PC's devices for the Graphics, Optical Drives, Audio and Peripherals pages: in every
//! test, and for published screenshots (`MCL_FACTS_DEMO=devices`, debug and `dev` builds). What
//! hangs on the PC a shot is taken on is nobody else's business.

use mcl_sysinfo::devices::{Device, Devices, Mode, Printer, Screen, class};
use mcl_sysinfo::edid::{Digital, Edid};
use mcl_sysinfo::live::Gpu;
use mcl_sysinfo::pci;

const GPU: &str = r"PCI\VEN_1234&DEV_1111&SUBSYS_00000000&REV_02\4&MADE&0&0008";
const PANEL: &str = r"DISPLAY\XMP2701\5&MADE&0&UID256";
const SIDE: &str = r"DISPLAY\XMP2402\5&MADE&0&UID257";
const SATA: &str = r"PCI\VEN_1234&DEV_3333&SUBSYS_00000000&REV_01\3&MADE&0&B8";
const XHCI: &str = r"PCI\VEN_1234&DEV_2222&SUBSYS_00000000&REV_01\3&MADE&0&A0";
const HUB: &str = r"USB\ROOT_HUB30\4&MADE&0&0";
const RECEIVER: &str = r"USB\VID_1234&PID_0001\6&MADE&0&2";
const RADIO: &str = r"USB\VID_1234&PID_0002\MADE-UP-0002";

pub fn asked_for() -> bool {
    std::env::var("MCL_FACTS_DEMO").is_ok_and(|v| v.split(',').any(|p| p.trim() == "devices"))
}

fn device(class: &str, instance: &str, name: &str, parent: &str) -> Device {
    Device {
        base: pci::Device {
            instance: instance.into(),
            name: name.into(),
            maker: Some("Example".into()),
            driver_version: Some("10.0.26100.1".into()),
            problem: Some(0),
            ..pci::Device::default()
        },
        class: class.into(),
        // 2006-06-21, as Windows' own drivers all have it.
        driver_day: Some(13_320),
        driver_from: Some("Microsoft".into()),
        parent: Some(parent.to_string()).filter(|p| !p.is_empty()),
    }
}

/// The adapter's live values.
pub fn gpus() -> Vec<Gpu> {
    const GIB: u64 = 1 << 30;
    vec![Gpu {
        name: "Example Graphics 700".into(),
        load: Some(23.0),
        dedicated_used: Some(3 * GIB),
        dedicated_total: Some(12 * GIB),
        shared_used: Some(GIB / 2),
        shared_total: Some(16 * GIB),
        temperature: Some(47.0),
    }]
}

fn screen(monitor: &str, size: (u32, u32), hertz: u32, at: (i32, i32)) -> Screen {
    Screen {
        monitor: Some(monitor.into()),
        adapter: "Example Graphics 700".into(),
        mode: Some(Mode {
            width: size.0,
            height: size.1,
            hertz: Some(hertz),
            bits: 32,
            at,
        }),
        primary: at == (0, 0),
    }
}

pub fn shown() -> Devices {
    let mut gpu = device(class::DISPLAY, GPU, "Example Graphics 700", "");
    gpu.base.hardware_ids = vec![r"PCI\VEN_1234&DEV_1111&REV_02".into()];
    gpu.base.driver_version = Some("31.0.15.1000".into());
    gpu.base.link = Some((4, 16));
    gpu.base.link_max = Some((4, 16));
    gpu.driver_day = Some(19_860);
    gpu.driver_from = Some("Example".into());
    let mut scanner = device(
        "00000000-0000-0000-0000-000000000000",
        r"USB\VID_1234&PID_0009\MADE-UP-0009",
        "Example Scanner",
        HUB,
    );
    scanner.base.problem = Some(28);
    scanner.base.driver_version = None;
    let phones = "Sam's Headphones";
    let devices = vec![
        gpu,
        device(class::MONITOR, PANEL, "Generic PnP Monitor", GPU),
        device(class::MONITOR, SIDE, "Generic PnP Monitor", GPU),
        device(
            class::CDROM,
            r"SCSI\CDROM&MADE_UP\1",
            "EXAMPLE DVD-RW 24X",
            SATA,
        ),
        device(
            class::CDROM,
            r"USBSTOR\CDROM&MADE_UP\2",
            "EXAMPLE Portable BD",
            RECEIVER,
        ),
        device(
            class::MEDIA,
            r"HDAUDIO\MADE_UP\1",
            "Example High Definition Audio",
            XHCI,
        ),
        device(
            class::MEDIA,
            r"BTHENUM\MADE_UP\3",
            "Sam's Headphones Stereo",
            RADIO,
        ),
        device(
            class::AUDIO_ENDPOINT,
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{MADE-UP-1}",
            "Speakers (Example High Definition Audio)",
            "",
        ),
        device(
            class::AUDIO_ENDPOINT,
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{MADE-UP-2}",
            "Headphones (Sam's Headphones)",
            "",
        ),
        device(
            class::AUDIO_ENDPOINT,
            r"SWD\MMDEVAPI\{0.0.1.00000000}.{MADE-UP-3}",
            "Microphone (Example High Definition Audio)",
            "",
        ),
        device(
            class::KEYBOARD,
            r"HID\VID_1234&PID_0001&MI_00\7&MADE&0&0",
            "HID Keyboard Device",
            RECEIVER,
        ),
        device(
            class::MOUSE,
            r"HID\VID_1234&PID_0001&MI_01\7&MADE&0&1",
            "HID-compliant mouse",
            RECEIVER,
        ),
        device(
            class::CAMERA,
            r"USB\VID_1234&PID_0003\6&MADE&0&3",
            "Example Webcam",
            HUB,
        ),
        device(class::BLUETOOTH, RADIO, "Example Bluetooth Radio", HUB),
        device(class::BLUETOOTH, r"BTHENUM\DEV_MADE_UP\1", phones, RADIO),
        device(
            "36fc9e60-c465-11cf-8056-444553540000",
            XHCI,
            "Example USB 3 Controller",
            "",
        ),
        device(
            "36fc9e60-c465-11cf-8056-444553540000",
            HUB,
            "USB Root Hub (USB 3.0)",
            XHCI,
        ),
        device(
            "36fc9e60-c465-11cf-8056-444553540000",
            RECEIVER,
            "USB Composite Device",
            HUB,
        ),
        device(
            class::PORTABLE,
            r"USB\VID_1234&PID_0004\MADE-UP-0004",
            "Sam's phone",
            HUB,
        ),
        device(
            "4d36e96a-e325-11ce-bfc1-08002be10318",
            SATA,
            "Example SATA Controller",
            "",
        ),
        scanner,
    ];
    let edid = |name: &str, serial: &str, size, native| Edid {
        maker: Some("XMP".into()),
        product: 1,
        name: Some(name.into()),
        serial: Some(serial.into()),
        week: Some(20),
        year: 2024,
        model_year: false,
        size_mm: Some(size),
        native: Some(native),
        digital: Some(Digital {
            bits: Some(10),
            connection: Some("DisplayPort"),
        }),
    };
    let printer = |name: &str, port: &str| Printer {
        name: name.into(),
        driver: Some("Example Print Driver".into()),
        port: Some(port.into()),
        ..Printer::default()
    };
    Devices {
        devices: Some(devices),
        cut: false,
        screens: Some(vec![
            screen(PANEL, (2560, 1440), 144, (0, 0)),
            screen(SIDE, (1920, 1080), 60, (2560, 180)),
        ]),
        edids: [
            (
                PANEL,
                edid("Example 27", "MADE-UP-27", (597, 336), (2560, 1440, 14_391)),
            ),
            (
                SIDE,
                edid("Example 24", "MADE-UP-24", (527, 296), (1920, 1080, 6_000)),
            ),
        ]
        .map(|(id, e)| (id.to_lowercase(), e))
        .into(),
        printers: Some(vec![
            Printer {
                default: true,
                ..printer("Example Laser", "192.0.2.40")
            },
            printer("Example Photo", "USB001"),
            Printer {
                name: r"\\office\front desk".into(),
                remote: true,
                ..Printer::default()
            },
        ]),
    }
}
