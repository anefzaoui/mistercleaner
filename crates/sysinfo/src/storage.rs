//! The Storage category (#77): each drive with its health, temperature and partitions, and each
//! volume with its space, read while the page is on screen.
//!
//! # Fields, where each comes from, and the first Windows that gives it
//!
//! Everything reads without a driver and, unless a line says so, without administrator rights:
//! the drives are opened with no access asked for, and only control codes any program may send
//! are sent ([`Ask`]; a test holds them to that).
//!
//! | Field | Source | Windows |
//! |---|---|---|
//! | Which drives there are, their icon | SetupAPI, `GUID_DEVINTERFACE_DISK` | 7 |
//! | Controller, its PCI Express link | the parent device's properties; `DEVPKEY_PciDevice_*LinkSpeed/Width` | 7; 8 |
//! | Number ("Drive 0") | `IOCTL_STORAGE_GET_DEVICE_NUMBER` | 7 |
//! | Asleep or awake | `GetDevicePowerState` | 7 |
//! | Model, firmware, serial, bus, removable | `StorageDeviceProperty` | 7 |
//! | Internal | `DEVPKEY_Device_InLocalMachineContainer`, from the device tree | 7 |
//! | Card or disk in a reader | `IOCTL_STORAGE_CHECK_VERIFY2` | 7 |
//! | Capacity, sectors | `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `StorageAccessAlignmentProperty` | 7 |
//! | Hard disk or solid state | `StorageDeviceSeekPenaltyProperty` | 7 |
//! | TRIM | `StorageDeviceTrimProperty` | 7 |
//! | Rotation rate, form factor, SATA speed | the drive's ATA identity, `StorageDeviceProtocolSpecificProperty` | 10 |
//! | NVMe version, limits, real serial | the NVMe controller's identity, the same property | 10 |
//! | NVMe health log | log page 2, the same property | 10 |
//! | SMART: the drive's own forecast, attributes | `IOCTL_STORAGE_PREDICT_FAILURE` | 7 |
//! | Temperature | `StorageDeviceTemperatureProperty`; else the health log or SMART, once | 10; 7 |
//! | Reading, writing, busy, queue | `\PhysicalDisk(*)` performance counters | 7 |
//! | Partition style, partitions | `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` | 7 |
//! | Volumes, letters, mount folders | `FindFirstVolumeW`, `GetVolumePathNamesForVolumeNameW` | 7 |
//! | Which drives a volume is on | `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` | 7 |
//! | In use (mounted) | `NtQueryVolumeInformationFile`, `FileFsDeviceInformation` | 7 |
//! | Label, serial, file system | `GetVolumeInformationW` | 7 |
//! | Size, used, free, cluster size | `GetDiskFreeSpaceExW`, `GetDiskFreeSpaceW` | 7 |
//! | Needs a check (dirty) | `FSCTL_IS_VOLUME_DIRTY`, administrator only | 7 |
//! | BitLocker | `Win32_EncryptableVolume`, administrator only | 7 |
//!
//! # Hands off
//!
//! Nothing here writes, tests or wakes a drive. A question can still do harm: a USB bridge may
//! reset when asked for the drive's own records, and lose what other programs are writing (Linux
//! refuses such commands to every Seagate enclosure: uas-detect.h, `US_FL_NO_ATA_1X`). So:
//! - The first question is always the plain device property. Only a drive that it calls SATA or
//!   NVMe, and that Windows' device tree calls internal, is ever asked for its records, health
//!   or temperature, or for what its port driver may have to fetch ([`Ask::basic`] has the rest).
//!   USB, SD, RAID, virtual, unknown and unreadable ones aren't, and the page says so.
//! - Storage Spaces' pools aren't listed: Windows' own list of them (`MSFT_PhysicalDisk`) may ask
//!   every drive there is, USB ones too.
//! - A drive that fails to answer once, or not in time, isn't asked anything again while the
//!   program runs ([`Distrust`]).
//! - A drive Windows has put to sleep is asked only for what its driver remembers. A spinning
//!   drive's temperature is read again only once it has worked since the last reading, so the
//!   page never keeps one from going to sleep. (A drive that spun down on its own, without
//!   telling Windows, can't be told from an awake one without administrator rights.)
//! - A volume Windows hasn't opened (a recovery partition, an empty reader) stays that way:
//!   asking for its label would make Windows mount it, which may write to it, or show the
//!   "No Disk" box.
//!
//! # A drive that hangs
//!
//! Each drive and each volume is asked on a thread of its own ([`StorageProbe::spawn`]). One
//! that doesn't answer within [`LIMIT`] says so; the others go on, and it is never asked twice at
//! once.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::os::{Encryption, WmiError, WmiRow};
use crate::storage_decode::{
    self as decode, AtaIdentity, Descriptor, Extent, Layout, NvmeHealth, NvmeIdentity, Sectors,
    Smart, Temperature,
};

/// `STORAGE_BUS_TYPE`s the page treats apart.
pub mod bus {
    pub const ATA: u32 = 3;
    pub const USB: u32 = 7;
    pub const RAID: u32 = 8;
    pub const SATA: u32 = 11;
    pub const VIRTUAL: u32 = 14;
    pub const VIRTUAL_FILE: u32 = 15;
    pub const SPACES: u32 = 16;
    pub const NVME: u32 = 17;
}

/// One question to a drive or volume: a control code any program may send with no access
/// asked for, none of which writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ask {
    /// Windows' number for the drive.
    Number,
    /// A `STORAGE_PROPERTY_ID` that is about the drive as a whole.
    Property(u32),
    /// The drive's own record: the protocol (2 ATA, 3 NVMe), the kind (1 identity, 2 log), which
    /// one, and its length.
    Protocol {
        protocol: u32,
        kind: u32,
        value: u32,
        length: u32,
    },
    Geometry,
    Layout,
    Extents,
    /// The drive's own failure forecast, with an ATA drive's SMART data.
    Forecast,
    /// Whether a removable drive has its card or disk.
    Media,
}

/// Properties ([`Ask::Property`]).
pub const DEVICE: Ask = Ask::Property(0);
pub const ALIGNMENT: Ask = Ask::Property(6);
pub const SEEK_PENALTY: Ask = Ask::Property(7);
pub const TRIM: Ask = Ask::Property(8);
pub const TEMPERATURE: Ask = Ask::Property(52);
/// The drives' own records ([`Ask::Protocol`]).
pub const ATA_IDENTITY: Ask = Ask::Protocol {
    protocol: 2,
    kind: 1,
    value: 0,
    length: 512,
};
pub const NVME_IDENTITY: Ask = Ask::Protocol {
    protocol: 3,
    kind: 1,
    value: 1,
    length: 4096,
};
pub const NVME_HEALTH: Ask = Ask::Protocol {
    protocol: 3,
    kind: 2,
    value: 2,
    length: 512,
};

impl Ask {
    /// Every question the page asks.
    pub const ALL: [Ask; 14] = [
        Ask::Number,
        DEVICE,
        ALIGNMENT,
        SEEK_PENALTY,
        TRIM,
        TEMPERATURE,
        ATA_IDENTITY,
        NVME_IDENTITY,
        NVME_HEALTH,
        Ask::Geometry,
        Ask::Layout,
        Ask::Extents,
        Ask::Forecast,
        Ask::Media,
    ];

    /// Its control code.
    pub fn code(self) -> u32 {
        match self {
            Ask::Number => 0x2D_1080,
            Ask::Property(_) | Ask::Protocol { .. } => 0x2D_1400,
            Ask::Geometry => 0x07_00A0,
            Ask::Layout => 0x07_0050,
            Ask::Extents => 0x56_0000,
            Ask::Forecast => 0x2D_1100,
            Ask::Media => 0x2D_0800,
        }
    }

    /// What is sent with it (`STORAGE_PROPERTY_QUERY`; nothing for the others).
    pub fn input(self) -> Vec<u8> {
        let words = |w: &[u32]| w.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        match self {
            Ask::Property(id) => words(&[id, 0, 0]),
            Ask::Protocol {
                protocol,
                kind,
                value,
                length,
            } => {
                // StorageDeviceProtocolSpecificProperty, then STORAGE_PROTOCOL_SPECIFIC_DATA:
                // the record comes right after its 40 bytes.
                let mut b = words(&[50, 0, protocol, kind, value, 0, 40, length, 0, 0, 0, 0]);
                b.resize(b.len() + length as usize, 0);
                b
            }
            _ => Vec::new(),
        }
    }

    /// The most bytes its answer has.
    pub fn room(self) -> usize {
        match self {
            Ask::Protocol { length, .. } => 48 + length as usize,
            Ask::Layout => 48 + 144 * decode::MAX_PARTITIONS,
            Ask::Extents => 8 + 24 * decode::MAX_EXTENTS,
            _ => 4096,
        }
    }
}

/// Why a fact isn't there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Reading,
    /// The drive or volume didn't answer within [`LIMIT`].
    TimedOut,
    /// Its reader failed; the log says why.
    Failed,
    NeedsAdmin,
    /// Refused to an administrator too.
    Refused,
    Asleep,
    NoMedia,
    /// Unplugged while it was read.
    Gone,
    /// The drive, its driver or its USB bridge has no such fact.
    NotGiven,
    /// Not known to be an internal SATA or NVMe drive.
    NotAsked,
    /// It failed to answer an earlier question.
    Distrusted,
    /// Windows older than the fact.
    Older(&'static str),
    /// A volume Windows hasn't opened.
    NotMounted,
    /// An answer that makes no sense.
    Damaged,
    /// Another Windows error.
    Error(u32),
}

impl Why {
    pub fn text(self) -> String {
        match self {
            Why::Reading => crate::summary::READING,
            Why::TimedOut => "didn't answer in time",
            Why::Failed => crate::summary::NOT_READ,
            Why::NeedsAdmin => "needs administrator rights",
            Why::Refused => "Windows refused to tell (access denied)",
            Why::Asleep => "the drive is asleep, and isn't woken to read this",
            Why::NoMedia => "no card or disk in it",
            Why::Gone => "the drive was unplugged",
            Why::NotGiven => "not given by this drive or its driver",
            Why::NotAsked => "not asked: only internal SATA and NVMe drives are, others may reset",
            Why::Distrusted => "not asked again: the drive failed to answer before",
            Why::Older(first) => return format!("needs {first} or later"),
            Why::NotMounted => "not opened by Windows, so left alone",
            Why::Damaged => "the drive's answer makes no sense",
            Why::Error(n) => return format!("couldn't be read (error {n})"),
        }
        .into()
    }

    /// What a Windows error means here.
    pub fn of(code: u32, elevated: bool) -> Why {
        match code {
            5 if elevated => Why::Refused,
            5 => Why::NeedsAdmin,
            // Not ready; no media in drive.
            21 | 1112 => Why::NoMedia,
            // File, path or device not found; no such device; not connected; removed.
            2 | 3 | 55 | 433 | 1167 | 1617 => Why::Gone,
            // Invalid function; not supported; invalid parameter.
            1 | 50 | 87 => Why::NotGiven,
            // Semaphore and operation timeouts.
            121 | 1460 => Why::TimedOut,
            n => Why::Error(n),
        }
    }
}

impl Ask {
    /// Whether any drive may be asked this: what Windows' own drivers keep of it, and whether a
    /// removable one has a card or disk in it. The rest is a command to the drive, or may be.
    pub fn basic(self) -> bool {
        matches!(
            self,
            Ask::Number | DEVICE | Ask::Geometry | Ask::Layout | Ask::Extents | Ask::Media
        )
    }
}

/// The drives that failed to answer once, by path: never asked again. One for the whole program,
/// so that opening the page anew doesn't ask them either.
#[derive(Clone, Debug, Default)]
pub struct Distrust(Arc<Mutex<BTreeSet<String>>>);

impl Distrust {
    fn set(&self) -> std::sync::MutexGuard<'_, BTreeSet<String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, path: &str) {
        self.set().insert(path.to_string());
    }

    fn has(&self, path: &str) -> bool {
        self.set().contains(path)
    }
}

/// Whether the drive may be asked for its own records: positively an internal SATA or NVMe one.
fn trusted(device: &DiskDevice, d: &Fact<Descriptor>) -> bool {
    device.internal == Some(true)
        && d.as_ref()
            .is_ok_and(|d| matches!(d.bus, bus::SATA | bus::NVME))
}

/// A fact, or why there is none.
pub type Fact<T> = Result<T, Why>;

/// A drive as SetupAPI lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiskDevice {
    /// What it is opened by.
    pub path: String,
    /// Its device instance id, for its own icon. (Many hold the serial number: never shown.)
    pub instance: String,
    /// Windows' name for it.
    pub name: Option<String>,
    /// Windows' device tree says it is inside this PC, or outside; none when it doesn't say.
    pub internal: Option<bool>,
    /// What it hangs on (an NVMe or SATA controller, a USB bridge), and that one's id.
    pub controller: Option<String>,
    pub controller_instance: Option<String>,
    /// The controller's PCI Express link, now and at most: speed code and lanes.
    pub link: Option<(u32, u32)>,
    pub link_max: Option<(u32, u32)>,
}

/// What Windows says of a volume's device without opening the volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VolumeDevice {
    pub optical: bool,
    pub removable: bool,
    /// Windows has its file system open.
    pub mounted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeInfo {
    pub label: String,
    pub serial: u32,
    pub file_system: String,
    /// `FILE_*` and `FILE_SUPPORTS_*` flags.
    pub flags: u32,
}

/// Bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Space {
    pub total: u64,
    pub free: u64,
    pub cluster: Option<u32>,
}

impl Space {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

/// A drive's work over the last second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Activity {
    pub disk: u32,
    /// Bytes per second.
    pub read: f64,
    pub written: f64,
    /// % of the time it had something to do.
    pub busy: Option<f64>,
    /// Requests waiting or in progress now.
    pub queue: Option<f64>,
}

/// What the page asks Windows. Every method only reads; errors are Windows' error codes.
pub trait StorageProbe: Clone + Send + 'static {
    /// Runs `job` on a thread of its own, where a drive without media fails quietly.
    fn spawn(&self, job: Box<dyn FnOnce() + Send>);
    /// Windows' build number.
    fn build(&self) -> u32;
    fn elevated(&self) -> bool;
    fn disks(&self) -> Option<Vec<DiskDevice>>;
    /// Asks the drive or volume at `path`, opened with no access.
    fn ask(&self, path: &str, ask: Ask) -> Result<Vec<u8>, u32>;
    /// Whether the drive at `path` is awake; none when Windows doesn't say.
    fn awake(&self, path: &str) -> Option<bool>;
    /// Every volume's name (`\\?\Volume{...}\`).
    fn volumes(&self) -> Option<Vec<String>>;
    /// Must not make Windows open (mount) the volume.
    fn volume_device(&self, volume: &str) -> Result<VolumeDevice, u32>;
    /// Its letters (`C:\`) and mount folders.
    fn mounts(&self, volume: &str) -> Vec<String>;
    /// Asked of mounted volumes only, as the next three.
    fn volume_info(&self, volume: &str) -> Result<VolumeInfo, u32>;
    fn space(&self, volume: &str) -> Result<Space, u32>;
    fn dirty(&self, volume: &str) -> Result<bool, u32>;
    /// The drive Windows is on (`C:\`).
    fn windows_root(&self) -> Option<String>;
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError>;
}

/// What a drive said when it was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveFacts {
    pub number: Fact<u32>,
    pub descriptor: Fact<Descriptor>,
    /// Why the facts below weren't asked for: asleep, or no media.
    pub quiet: Option<Why>,
    pub size: Fact<u64>,
    pub sectors: Fact<Sectors>,
    pub seek_penalty: Fact<bool>,
    pub trim: Fact<bool>,
    pub layout: Fact<Layout>,
    pub ata: Fact<AtaIdentity>,
    pub nvme: Fact<NvmeIdentity>,
    pub health: Fact<NvmeHealth>,
    pub smart: Fact<Smart>,
    pub temperature: Fact<Temperature>,
}

impl DriveFacts {
    fn all(why: Why) -> DriveFacts {
        DriveFacts {
            number: Err(why),
            descriptor: Err(why),
            quiet: None,
            size: Err(why),
            sectors: Err(why),
            seek_penalty: Err(why),
            trim: Err(why),
            layout: Err(why),
            ata: Err(why),
            nvme: Err(why),
            health: Err(why),
            smart: Err(why),
            temperature: Err(why),
        }
    }
}

/// A drive as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub device: DiskDevice,
    pub facts: Arc<DriveFacts>,
    pub temperature: Fact<Temperature>,
    pub activity: Fact<Activity>,
}

/// A volume as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    /// `\\?\Volume{...}\`.
    pub id: String,
    pub mounts: Vec<String>,
    pub device: VolumeDevice,
    pub extents: Fact<Vec<Extent>>,
    pub info: Fact<VolumeInfo>,
    pub space: Fact<Space>,
    pub dirty: Fact<bool>,
    /// A drive it is on is asleep: its values are the last ones read.
    pub asleep: bool,
    /// Windows is on it.
    pub windows: bool,
}

/// Everything the page shows, at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub drives: Fact<Vec<Drive>>,
    pub volumes: Fact<Vec<Volume>>,
    /// Each volume's BitLocker state, by letter; none until it was asked for.
    pub bitlocker: Option<Result<Vec<Encryption>, WmiError>>,
    pub elevated: bool,
}

/// How long a drive or volume may take before the page says it didn't answer.
pub const LIMIT: Duration = Duration::from_secs(10);
/// How often the drives and volumes are listed again and a volume's space read, and its dirty
/// mark.
const LIST_EVERY: Duration = Duration::from_secs(5);
/// How often a removable drive is asked whether a card or disk came or went.
const MEDIA_EVERY: Duration = Duration::from_secs(30);
const DIRTY_EVERY: Duration = Duration::from_secs(30);
/// How often a temperature is read again: of a drive without moving parts, and of any other
/// (which also has to have worked since).
const TEMPERATURE_EVERY: Duration = Duration::from_secs(5);
const TEMPERATURE_EVERY_SPINNING: Duration = Duration::from_secs(60);
/// How long one sample waits for the answers it asked for: most come at once.
const GRACE: Duration = Duration::from_millis(250);
/// The most drives and volumes shown.
const MAX_DRIVES: usize = 128;
const MAX_VOLUMES: usize = 256;
/// The first build of Windows 10: older ones have no such properties.
const WINDOWS_10: u32 = 10240;

/// The path a drive is asked by its number.
pub fn drive_path(number: u32) -> String {
    format!(r"\\.\PhysicalDrive{number}")
}

/// Asks one drive, and stops for good once it fails to answer.
struct Asker<'a, P> {
    probe: &'a P,
    path: &'a str,
    distrust: &'a Distrust,
    /// See [`trusted`]. Without it only the basics are asked.
    trusted: bool,
    /// Why it stopped, when that was during this read.
    ended: Cell<Option<Why>>,
}

impl<P: StorageProbe> Asker<'_, P> {
    fn get<T>(&self, ask: Ask, read: impl FnOnce(&[u8]) -> Option<T>) -> Fact<T> {
        if self.distrust.has(self.path) {
            return Err(self.ended.get().unwrap_or(Why::Distrusted));
        }
        if !self.trusted && !ask.basic() {
            return Err(Why::NotAsked);
        }
        match self.probe.ask(self.path, ask) {
            Ok(b) => read(&b).ok_or(Why::Damaged),
            Err(code) => {
                let why = Why::of(code, self.probe.elevated());
                // "I don't know that", "no media" and "not allowed" are answers. So is "no such
                // file or path" (2, 3): there was nothing there to ask.
                let answer = matches!(
                    why,
                    Why::NotGiven | Why::NoMedia | Why::NeedsAdmin | Why::Refused
                );
                if !answer && !matches!(code, 2 | 3) {
                    self.distrust.add(self.path);
                    self.ended.set(Some(why));
                }
                Err(why)
            }
        }
    }
}

/// Reads everything a drive says of itself.
pub fn read_drive(
    probe: &impl StorageProbe,
    device: &DiskDevice,
    distrust: &Distrust,
) -> DriveFacts {
    let path = device.path.as_str();
    let mut q = Asker {
        probe,
        path,
        distrust,
        trusted: false,
        ended: Cell::new(None),
    };
    // First of all: what it is decides what else it may be asked.
    let descriptor = q.get(DEVICE, decode::descriptor);
    q.trusted = trusted(device, &descriptor);
    let number = q.get(Ask::Number, decode::number);
    let quiet = if probe.awake(path) == Some(false) {
        Some(Why::Asleep)
    } else if descriptor.as_ref().is_ok_and(|d| d.removable) {
        q.get(Ask::Media, |_| Some(()))
            .err()
            .filter(|&w| w == Why::NoMedia)
    } else {
        None
    };
    if let Some(why) = quiet {
        return DriveFacts {
            number,
            descriptor,
            quiet,
            ..DriveFacts::all(why)
        };
    }
    let kind = descriptor.as_ref().map_or(0, |d| d.bus);
    let ten = probe.build() >= WINDOWS_10;
    let size = q.get(Ask::Geometry, decode::size);
    let layout = q.get(Ask::Layout, decode::layout);
    let sectors = q.get(ALIGNMENT, decode::sectors);
    let seek_penalty = q.get(SEEK_PENALTY, decode::flag);
    let trim = q.get(TRIM, decode::flag);
    // What a kind of drive can't have, or this Windows can't tell, isn't asked for.
    let (is_ata, is_nvme) = (kind == bus::SATA, kind == bus::NVME);
    let none = |applies: bool| match (q.trusted, applies) {
        (false, _) => Why::NotAsked,
        (true, true) if !ten => Why::Older("Windows 10"),
        _ => Why::NotGiven,
    };
    let (mut ata, mut nvme, mut health) =
        (Err(none(is_ata)), Err(none(is_nvme)), Err(none(is_nvme)));
    if is_ata && ten {
        ata = q.get(ATA_IDENTITY, |b| {
            decode::protocol(b, 512).and_then(decode::ata_identity)
        });
    }
    if is_nvme && ten {
        nvme = q.get(NVME_IDENTITY, |b| {
            decode::protocol(b, 4096).and_then(decode::nvme_identity)
        });
        health = q.get(NVME_HEALTH, |b| {
            decode::protocol(b, 512).and_then(decode::nvme_health)
        });
    }
    let smart = if is_nvme {
        Err(none(false))
    } else {
        q.get(Ask::Forecast, decode::smart)
    };
    let temperature = if ten {
        q.get(TEMPERATURE, decode::temperature)
    } else {
        Err(none(true))
    };
    DriveFacts {
        number,
        descriptor,
        quiet,
        size,
        sectors,
        seek_penalty,
        trim,
        layout,
        ata,
        nvme,
        health,
        smart,
        temperature,
    }
}

/// Reads a drive again if it woke up, or (asked only when `media`) its card or disk came or
/// went, since `before`; none when nothing changed. One that fell asleep keeps the facts read
/// while it was awake.
fn read_again(
    probe: &impl StorageProbe,
    device: &DiskDevice,
    distrust: &Distrust,
    before: &DriveFacts,
    media: bool,
) -> Option<DriveFacts> {
    let path = device.path.as_str();
    if distrust.has(path) || probe.awake(path) == Some(false) {
        return None;
    }
    let removable = before.descriptor.as_ref().is_ok_and(|d| d.removable);
    let q = Asker {
        probe,
        path,
        distrust,
        trusted: false,
        ended: Cell::new(None),
    };
    let now = match before.quiet {
        // Awake now.
        Some(Why::Asleep) => None,
        _ if !(removable && media) => return None,
        _ => match q.get(Ask::Media, |_| Some(())) {
            Err(Why::NoMedia) => Some(Why::NoMedia),
            Err(_) => return None,
            Ok(()) => None,
        },
    };
    (now != before.quiet).then(|| read_drive(probe, device, distrust))
}

fn read_temperature(
    probe: &impl StorageProbe,
    device: &DiskDevice,
    distrust: &Distrust,
    descriptor: &Fact<Descriptor>,
) -> Fact<Temperature> {
    let path = device.path.as_str();
    if !distrust.has(path) && probe.awake(path) == Some(false) {
        return Err(Why::Asleep);
    }
    Asker {
        probe,
        path,
        distrust,
        trusted: trusted(device, descriptor),
        ended: Cell::new(None),
    }
    .get(TEMPERATURE, decode::temperature)
}

/// Reads a volume; none for an optical drive's (the Optical Drives page has those).
pub fn read_volume(
    probe: &impl StorageProbe,
    id: &str,
    windows: Option<&str>,
    ask_dirty: bool,
) -> Option<Volume> {
    let why = |code| Why::of(code, probe.elevated());
    let mounts = probe.mounts(id);
    let bare = id.trim_end_matches('\\');
    let mut v = Volume {
        id: id.into(),
        windows: windows.is_some_and(|w| mounts.iter().any(|m| m.eq_ignore_ascii_case(w))),
        mounts,
        device: VolumeDevice::default(),
        extents: Err(Why::NotGiven),
        info: Err(Why::NotMounted),
        space: Err(Why::NotMounted),
        dirty: Err(Why::NotMounted),
        asleep: false,
    };
    let none = |mut v: Volume, why| {
        (v.info, v.space, v.dirty) = (Err(why), Err(why), Err(why));
        Some(v)
    };
    v.device = match probe.volume_device(id) {
        Ok(d) if d.optical => return None,
        Ok(d) => d,
        Err(e) => return none(v, why(e)),
    };
    // A drive with no partitions of its own (an old card reader) knows only its number.
    v.extents =
        match probe.ask(bare, Ask::Extents) {
            Ok(b) => decode::extents(&b).ok_or(Why::Damaged),
            Err(e) if why(e) == Why::NotGiven => probe
                .ask(bare, Ask::Number)
                .map_err(why)
                .and_then(|b| match decode::number(&b) {
                    Some(disk) => Ok(vec![Extent {
                        disk,
                        ..Extent::default()
                    }]),
                    None => Err(Why::Damaged),
                }),
            Err(e) => Err(why(e)),
        };
    let asleep = |e: &Vec<Extent>| {
        e.iter()
            .any(|x| probe.awake(&drive_path(x.disk)) == Some(false))
    };
    v.asleep = v.extents.as_ref().is_ok_and(asleep);
    if v.asleep {
        return none(v, Why::Asleep);
    }
    if !v.device.mounted {
        return none(v, Why::NotMounted);
    }
    v.info = probe.volume_info(id).map_err(why).map(|mut i| {
        i.label = crate::board::clean(&i.label);
        i.file_system = crate::board::clean(&i.file_system);
        i
    });
    v.space = match v.info {
        // Empty, or unplugged, since a moment ago: not asked again.
        Err(w @ (Why::NoMedia | Why::Gone)) => Err(w),
        _ => probe.space(id).map_err(why),
    };
    v.dirty = if !ask_dirty {
        Err(Why::Reading)
    } else if probe.elevated() {
        probe.dirty(id).map_err(why)
    } else {
        Err(Why::NeedsAdmin)
    };
    Some(v)
}

/// One question's answers over time: the last one, and the one being waited for.
struct Slot<T> {
    value: Option<T>,
    waiting: Option<(Receiver<T>, Duration)>,
    /// When it was last asked.
    asked: Option<Duration>,
    failed: bool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            value: None,
            waiting: None,
            asked: None,
            failed: false,
        }
    }
}

impl<T: Send + 'static> Slot<T> {
    /// Asks on a thread of its own, unless an answer is still waited for.
    fn ask<P: StorageProbe>(
        &mut self,
        probe: &P,
        now: Duration,
        read: impl FnOnce(&P) -> T + Send + 'static,
    ) {
        if self.waiting.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let own = probe.clone();
        self.waiting = Some((rx, now));
        self.asked = Some(now);
        probe.spawn(Box::new(move || {
            // Nobody waits any more when the page was closed.
            let _ = tx.send(read(&own));
        }));
    }

    fn due(&self, now: Duration, every: Duration) -> bool {
        self.asked.is_none_or(|t| now.saturating_sub(t) >= every)
    }

    /// Takes the answer if it came by `deadline`; whether one did.
    fn take(&mut self, deadline: Instant) -> bool {
        let Some((rx, _)) = &self.waiting else {
            return false;
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let got = match rx.try_recv() {
            Err(TryRecvError::Empty) => rx
                .recv_timeout(left)
                .map_err(|e| matches!(e, std::sync::mpsc::RecvTimeoutError::Disconnected)),
            Err(TryRecvError::Disconnected) => Err(true),
            Ok(v) => Ok(v),
        };
        match got {
            Ok(v) => {
                self.value = Some(v);
                self.failed = false;
            }
            // Its thread ended without an answer.
            Err(true) => self.failed = true,
            Err(false) => return false,
        }
        self.waiting = None;
        !self.failed
    }

    fn late(&self, now: Duration) -> bool {
        self.trouble(now) == Some(Why::TimedOut)
    }

    /// Why there is no new answer: failed, or too long in coming.
    fn trouble(&self, now: Duration) -> Option<Why> {
        match &self.waiting {
            Some((_, since)) if now.saturating_sub(*since) >= LIMIT => Some(Why::TimedOut),
            _ if self.failed => Some(Why::Failed),
            _ => None,
        }
    }

    fn why(&self, now: Duration) -> Why {
        self.trouble(now).unwrap_or(Why::Reading)
    }
}

struct DriveState {
    device: DiskDevice,
    facts: Slot<Option<DriveFacts>>,
    /// The last facts that came.
    known: Option<Arc<DriveFacts>>,
    temperature: Slot<Fact<Temperature>>,
    /// It read or wrote since its temperature was last asked.
    worked: bool,
    media_asked: Duration,
}

#[derive(Default)]
struct VolumeState {
    slot: Slot<Option<Volume>>,
    /// The last values read while its drives were awake.
    known: Option<Volume>,
    dirty: Option<Fact<bool>>,
    dirty_asked: Option<Duration>,
}

/// The drives and the volumes' names Windows lists, or none of either when it couldn't.
type Listed = (Option<Vec<DiskDevice>>, Option<Vec<String>>);

/// The page's reader, kept while the page is on screen: what is asked once, and what again.
pub struct Reader<P> {
    probe: P,
    distrust: Distrust,
    windows: Option<String>,
    list: Slot<Listed>,
    drives: BTreeMap<String, DriveState>,
    volumes: BTreeMap<String, VolumeState>,
    bitlocker: Slot<Result<Vec<Encryption>, WmiError>>,
}

impl<P: StorageProbe> Reader<P> {
    /// `distrust`: the program's one list of drives not to ask.
    pub fn new(probe: P, distrust: Distrust) -> Reader<P> {
        Reader {
            distrust,
            windows: probe.windows_root(),
            probe,
            list: Slot::default(),
            drives: BTreeMap::new(),
            volumes: BTreeMap::new(),
            bitlocker: Slot::default(),
        }
    }

    /// The page's facts now; `now` counts from any fixed moment. `activity`: the counters'
    /// values, or none when Windows has no such counters (empty on their first reading).
    pub fn sample(&mut self, now: Duration, activity: Option<&[Activity]>) -> Snapshot {
        let deadline = Instant::now() + GRACE;
        let listed = self.list.due(now, LIST_EVERY);
        if listed {
            self.list
                .ask(&self.probe, now, |p| (p.disks(), p.volumes()));
        }
        if self.list.take(deadline) {
            self.keep_listed();
        }
        for d in self.drives.values_mut() {
            d.ask(&self.probe, &self.distrust, now, listed, activity);
        }
        let silent: Vec<u32> = self
            .drives
            .iter()
            .filter(|(path, _)| self.distrust.has(path))
            .filter_map(|(_, d)| d.known.as_ref()?.number.ok())
            .collect();
        for (id, v) in &mut self.volumes {
            if v.is_on(&silent) {
                v.leave();
                continue;
            }
            v.ask(&self.probe, now, id, self.windows.clone());
        }
        if self.probe.elevated() && self.bitlocker.asked.is_none() {
            self.bitlocker.ask(&self.probe, now, |p| {
                p.wmi(crate::os::BITLOCKER.0, crate::os::BITLOCKER.1)
                    .map(|rows| crate::os::encryptions(&rows))
            });
        }
        for d in self.drives.values_mut() {
            d.take(now, deadline);
            // Too long in coming: its thread stops before its next question, if it ever wakes.
            if d.facts.late(now) || d.temperature.late(now) {
                self.distrust.add(&d.device.path);
            }
        }
        for v in self.volumes.values_mut() {
            v.take(deadline);
            if v.failed(now) {
                for d in self.drives.values() {
                    let n = d.known.as_ref().and_then(|f| f.number.ok());
                    if n.is_some_and(|n| v.is_on(&[n])) {
                        self.distrust.add(&d.device.path);
                    }
                }
            }
        }
        self.bitlocker.take(deadline);
        self.snapshot(now, activity)
    }

    /// Whether an answer is still waited for.
    pub fn waiting(&self) -> bool {
        self.list.waiting.is_some()
            || self.bitlocker.waiting.is_some()
            || self
                .drives
                .values()
                .any(|d| d.facts.waiting.is_some() || d.temperature.waiting.is_some())
            || self.volumes.values().any(|v| v.slot.waiting.is_some())
    }

    /// Drops the drives and volumes that went away and takes in the new ones.
    fn keep_listed(&mut self) {
        let Some((disks, volumes)) = &self.list.value else {
            return;
        };
        if let Some(disks) = disks {
            self.drives
                .retain(|path, _| disks.iter().any(|d| d.path == *path));
            for d in disks.iter().take(MAX_DRIVES) {
                self.drives
                    .entry(d.path.clone())
                    .and_modify(|s| s.device = d.clone())
                    .or_insert_with(|| DriveState {
                        device: d.clone(),
                        facts: Slot::default(),
                        known: None,
                        temperature: Slot::default(),
                        worked: false,
                        media_asked: Duration::ZERO,
                    });
            }
        }
        if let Some(volumes) = volumes {
            self.volumes.retain(|id, _| volumes.contains(id));
            for id in volumes.iter().take(MAX_VOLUMES) {
                self.volumes.entry(id.clone()).or_default();
            }
        }
    }

    fn snapshot(&self, now: Duration, activity: Option<&[Activity]>) -> Snapshot {
        let listed = |there: Option<bool>| match (&self.list.value, there) {
            (Some(_), Some(true)) => Ok(()),
            (Some(_), _) => Err(Why::Failed),
            (None, _) => Err(self.list.why(now)),
        };
        let value = self.list.value.as_ref();
        let mut drives: Vec<Drive> = self
            .drives
            .values()
            .map(|d| d.shown(now, activity))
            .collect();
        drives.sort_by_cached_key(|d| (d.facts.number.unwrap_or(u32::MAX), d.device.path.clone()));
        let mut volumes: Vec<Volume> = self
            .volumes
            .iter()
            .filter_map(|(id, v)| v.shown(id, now))
            .collect();
        // Letters first, in order; then by where the volume is.
        // An empty reader's volume: the drive was asked already.
        for v in volumes
            .iter_mut()
            .filter(|v| v.space == Err(Why::NotMounted))
        {
            let on = |d: &&Drive| {
                v.extents
                    .as_ref()
                    .is_ok_and(|e| e.iter().any(|x| Ok(x.disk) == d.facts.number))
            };
            if drives
                .iter()
                .find(on)
                .is_some_and(|d| d.facts.quiet == Some(Why::NoMedia))
            {
                let none = Why::NoMedia;
                (v.info, v.space, v.dirty) = (Err(none), Err(none), Err(none));
            }
        }
        volumes.sort_by_cached_key(|v| {
            let first = v.extents.as_ref().ok().and_then(|e| e.first().copied());
            (
                v.letter().is_none(),
                v.letter().map(str::to_string),
                first.map(|e| (e.disk, e.offset)),
                v.id.clone(),
            )
        });
        Snapshot {
            drives: listed(value.map(|v| v.0.is_some())).map(|()| drives),
            volumes: listed(value.map(|v| v.1.is_some())).map(|()| volumes),
            bitlocker: self.wmi(&self.bitlocker, now),
            elevated: self.probe.elevated(),
        }
    }

    /// A WMI answer; one that takes longer than its own limit says so.
    fn wmi<T: Clone + Send + 'static>(
        &self,
        slot: &Slot<Result<T, WmiError>>,
        now: Duration,
    ) -> Option<Result<T, WmiError>> {
        slot.value.clone().or(match slot.trouble(now) {
            Some(Why::Failed) => Some(Err(WmiError::Failed(-1))),
            Some(_) => Some(Err(WmiError::TimedOut)),
            None => None,
        })
    }
}

impl DriveState {
    fn ask<P: StorageProbe>(
        &mut self,
        probe: &P,
        distrust: &Distrust,
        now: Duration,
        listed: bool,
        activity: Option<&[Activity]>,
    ) {
        let (device, own) = (self.device.clone(), distrust.clone());
        match &self.known {
            // Distrusted from an earlier visit: this only says so.
            None if self.facts.due(now, LIST_EVERY) => {
                self.media_asked = now;
                self.facts
                    .ask(probe, now, move |p| Some(read_drive(p, &device, &own)));
                return;
            }
            Some(before) if listed && !distrust.has(&device.path) => {
                let before = before.clone();
                let media = now.saturating_sub(self.media_asked) >= MEDIA_EVERY;
                if media {
                    self.media_asked = now;
                }
                self.facts.ask(probe, now, move |p| {
                    read_again(p, &device, &own, &before, media)
                });
            }
            _ => {}
        }
        let Some(facts) = &self.known else {
            return;
        };
        let work = facts.number.ok().and_then(|n| at(activity?, n));
        self.worked |= work.is_some_and(|a| a.read + a.written > 0.0);
        // Only a drive that gave one before is asked again.
        if facts.temperature.is_err() {
            return;
        }
        let still = facts.seek_penalty == Ok(false);
        let every = if still {
            TEMPERATURE_EVERY
        } else {
            TEMPERATURE_EVERY_SPINNING
        };
        if (still || self.worked) && self.temperature.due(now, every) {
            self.worked = false;
            let (device, own, facts) = (self.device.clone(), distrust.clone(), facts.clone());
            self.temperature.ask(probe, now, move |p| {
                read_temperature(p, &device, &own, &facts.descriptor)
            });
        }
    }

    fn take(&mut self, now: Duration, deadline: Instant) {
        if self.facts.take(deadline)
            && let Some(Some(f)) = self.facts.value.take()
        {
            self.known = Some(Arc::new(f));
            // Its temperature came with them.
            self.temperature.value = None;
            self.temperature.asked = Some(now);
        }
        self.temperature.take(deadline);
    }

    fn shown(&self, now: Duration, activity: Option<&[Activity]>) -> Drive {
        let facts = self
            .known
            .clone()
            .unwrap_or_else(|| Arc::new(DriveFacts::all(self.facts.why(now))));
        let temperature = match (&self.temperature.value, self.temperature.trouble(now)) {
            (_, Some(why)) => Err(why),
            (Some(t), None) => t.clone(),
            (None, None) => facts.temperature.clone(),
        };
        let activity = match (activity, facts.number) {
            (None, _) => Err(Why::NotGiven),
            (Some([]), _) => Err(Why::Reading),
            (Some(_), Err(why)) => Err(why),
            (Some(a), Ok(n)) => at(a, n).copied().ok_or(Why::NotGiven),
        };
        Drive {
            device: self.device.clone(),
            facts,
            temperature,
            activity,
        }
    }
}

fn at(activity: &[Activity], disk: u32) -> Option<&Activity> {
    activity.iter().find(|a| a.disk == disk)
}

impl VolumeState {
    /// Whether it was last seen on one of these drives.
    fn is_on(&self, disks: &[u32]) -> bool {
        let last = self.slot.value.iter().flatten().chain(&self.known);
        last.filter_map(|v| v.extents.as_ref().ok())
            .flatten()
            .any(|e| disks.contains(&e.disk))
    }

    /// Its drive isn't to be asked any more, so neither is it.
    fn leave(&mut self) {
        if let Some(Some(v)) = &mut self.slot.value {
            let why = Why::Distrusted;
            (v.info, v.space, v.dirty) = (Err(why), Err(why), Err(why));
        }
        self.dirty = None;
        self.known = None;
    }

    /// Whether its drive failed to answer: too late, or a device's own errors (data error, not
    /// working, I/O error, hardware error), not a file system's.
    fn failed(&self, now: Duration) -> bool {
        let bad = |w: Why| matches!(w, Why::TimedOut | Why::Error(23 | 31 | 483 | 1117));
        self.slot.late(now)
            || self.slot.value.iter().flatten().any(|v| {
                let whys = [
                    v.extents.as_ref().err(),
                    v.info.as_ref().err(),
                    v.space.as_ref().err(),
                ];
                whys.into_iter().flatten().any(|&w| bad(w))
            })
    }

    fn ask<P: StorageProbe>(
        &mut self,
        probe: &P,
        now: Duration,
        id: &str,
        windows: Option<String>,
    ) {
        if self.slot.waiting.is_some() || !self.slot.due(now, LIST_EVERY) {
            return;
        }
        let dirty = self
            .dirty_asked
            .is_none_or(|t| now.saturating_sub(t) >= DIRTY_EVERY);
        if dirty {
            self.dirty_asked = Some(now);
        }
        let id = id.to_string();
        self.slot.ask(probe, now, move |p| {
            read_volume(p, &id, windows.as_deref(), dirty)
        });
    }

    fn take(&mut self, deadline: Instant) {
        if !self.slot.take(deadline) {
            return;
        }
        let Some(Some(v)) = &self.slot.value else {
            return;
        };
        if v.dirty != Err(Why::Reading) {
            self.dirty = Some(v.dirty);
        }
        if v.space.is_ok() {
            self.known = Some(v.clone());
        }
    }

    /// The volume as last read; none for an optical drive's.
    fn shown(&self, id: &str, now: Duration) -> Option<Volume> {
        let mut v = match &self.slot.value {
            Some(v) => v.clone()?,
            None => {
                let why = self.slot.why(now);
                return Some(Volume {
                    id: id.into(),
                    mounts: Vec::new(),
                    device: VolumeDevice::default(),
                    extents: Err(why),
                    info: Err(why),
                    space: Err(why),
                    dirty: Err(why),
                    asleep: false,
                    windows: false,
                });
            }
        };
        if v.asleep
            && let Some(k) = &self.known
        {
            (v.info, v.space) = (k.info.clone(), k.space);
        }
        // Values that stopped coming aren't shown as if they were now's.
        if let Some(why) = self.slot.trouble(now) {
            v.space = Err(why);
        }
        if v.dirty == Err(Why::Reading)
            && let Some(d) = self.dirty
        {
            v.dirty = d;
        }
        Some(v)
    }
}

impl Volume {
    /// Its first drive letter: "C:".
    pub fn letter(&self) -> Option<&str> {
        self.mounts
            .iter()
            .filter(|m| m.len() == 3 && m.ends_with(":\\"))
            .map(|m| &m[..2])
            .min()
    }

    /// Whether its data is on more than one drive.
    pub fn drives(&self) -> usize {
        let Ok(e) = &self.extents else {
            return 0;
        };
        let mut d: Vec<u32> = e.iter().map(|x| x.disk).collect();
        d.sort_unstable();
        d.dedup();
        d.len()
    }
}
