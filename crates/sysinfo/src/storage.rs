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
//! | Internal | `DEVPKEY_Device_InLocalMachineContainer`, and `DEVPKEY_Device_Parent` up to the tree's top | 8; 7 |
//! | Card or disk in a reader | `IOCTL_STORAGE_CHECK_VERIFY2` | 7 |
//! | Capacity, sectors | `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `StorageAccessAlignmentProperty` | 7; 8 |
//! | Hard disk or solid state | `StorageDeviceSeekPenaltyProperty` | 8 |
//! | TRIM | `StorageDeviceTrimProperty` | 8 |
//! | Rotation rate, form factor, SATA speed | the drive's ATA identity, `StorageDeviceProtocolSpecificProperty` | 10 |
//! | NVMe version, limits, real serial | the NVMe controller's identity, the same property | 10 |
//! | NVMe health log | log page 2, the same property | 10 |
//! | SMART: the drive's own forecast, attributes | `IOCTL_STORAGE_PREDICT_FAILURE` | 8 |
//! | Temperature | `StorageDeviceTemperatureProperty`; else the health log or SMART, once | 10; 8 |
//! | Reading, writing, busy, queue | `\PhysicalDisk(*)` performance counters | 7 |
//! | Partition style, partitions | `IOCTL_DISK_GET_DRIVE_LAYOUT_EX` | 7 |
//! | Volumes, letters, mount folders | `FindFirstVolumeW`, `GetVolumePathNamesForVolumeNameW` | 7 |
//! | Which drives a volume is on | `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` | 7 |
//! | In use (mounted) | `NtQueryVolumeInformationFile`, `FileFsDeviceInformation` | 7 |
//! | Label, serial, file system | `GetVolumeInformationW` | 7 |
//! | Size, used, free, cluster size | `GetDiskFreeSpaceExW`, `GetDiskFreeSpaceW` | 7 |
//! | Needs a check (dirty) | `FSCTL_IS_VOLUME_DIRTY`, administrator only | 7 |
//!
//! Windows 7 knows the questions for SMART, sectors, solid state and TRIM as well. But it doesn't
//! say which drives are inside the PC ("Internal"), and only those are asked, so there none is, and the page says "needs Windows 8 or later".
//!
//! BitLocker (`Win32_EncryptableVolume`, administrator only): Windows takes that one question to
//! every volume there is, sleeping, failed and USB ones too, and nothing shows that asking for one
//! volume leaves the others alone. So it is asked once a visit, and only if every drive is an
//! internal SATA or NVMe one that answered and is awake, and every volume is open and on them.
//! Right before it the drives and volumes are listed once more ([`same_as_listed`]): one that was
//! plugged in since the last list may be a USB one. Otherwise each volume says why not
//! ([`Reader::no_encryption`]).
//!
//! # Hands off
//!
//! Nothing here writes, tests or wakes a drive. A question can still do harm: a USB bridge may
//! reset when asked for the drive's own records, and lose what other programs are writing (Linux
//! refuses such commands to every Seagate enclosure: uas-detect.h, `US_FL_NO_ATA_1X`). So
//! (storage_guard.rs has the record and the gate):
//! - The first question is always the plain device property. Only a drive that it calls SATA or
//!   NVMe, that Windows calls internal, and that hangs straight on a PCI controller with no USB
//!   or FireWire above it, is ever asked for its records, health or temperature, or for what its
//!   port driver may have to fetch ([`Ask::basic`] has the rest). USB, SD, RAID, virtual, unknown
//!   and unreadable ones aren't, and the page says so.
//! - Storage Spaces' pools aren't listed: Windows' own list of them (`MSFT_PhysicalDisk`) may ask
//!   every drive there is, USB ones too.
//! - One question at a time for each drive and the volumes on it. A volume is asked once its
//!   drives have answered; one whose drives aren't known yet, once all drives have, and none
//!   failed.
//! - A drive that fails to answer once, or not in time, isn't asked anything again while the
//!   program runs, nor are its volumes. One that still owes an answer isn't either, on any later
//!   visit. ([`Distrust`]: written down before the drive is opened.) The performance counters,
//!   which ask every drive, are read only while no other question is out, and stop with the
//!   first failure.
//! - A drive that was unplugged doesn't stop the others from being read: its volumes, while
//!   Windows still lists them, aren't asked, and are looked for again only once a new drive came.
//!   One that is asked just as it goes says "gone": it has failed until the next list, where it
//!   is missing. One that says so and is still listed stays failed, and so does one that comes
//!   back under the same path. It may also be one that keeps resetting. So it isn't asked again
//!   while the program runs, nor are the volumes that were on it or may have been, in another
//!   port or on a later visit either; and from then on the counters are read only right after a
//!   list that came at once, which would tell that it is back. A volume that turns out to be gone while its drives are being
//!   looked for is no drive's failure.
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
//! Each drive has a thread of its own ([`StorageProbe::spawn`]) while it is asked. One that
//! doesn't answer within [`LIMIT`] says so; the others go on.
//!
//! # The log
//!
//! Every question leaves a debug line ([`StorageProbe::log`]; `MCL_LOG=debug` turns them on):
//! which drive or volume, by number, which question, what came and how long it took. So an event
//! in Windows' System log ("disk 2 ... reset") can be matched to what was asked just before.
//!
//! # The Summary page
//!
//! Its drive letters come from the same reader and the same record ([`Depth::Letters`]).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use crate::os::{Encryption, WmiError};
use crate::storage_decode::{
    self as decode, AtaIdentity, Descriptor, Extent, Layout, NvmeHealth, NvmeIdentity, Sectors,
    Smart, Temperature,
};
pub use crate::storage_guard::Distrust;
use crate::storage_guard::{
    Asker, BITLOCKER, COUNTERS, LISTS, LOOK, Out, Whom, trusted, untrusted,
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

    /// What it asks for, in the log.
    pub fn name(self) -> &'static str {
        match self {
            Ask::Number => "its number",
            DEVICE => "what it is",
            ALIGNMENT => "sector sizes",
            SEEK_PENALTY => "moving parts",
            TRIM => "TRIM",
            TEMPERATURE => "temperature",
            ATA_IDENTITY => "ATA identity",
            NVME_IDENTITY => "NVMe identity",
            NVME_HEALTH => "NVMe health log",
            Ask::Property(_) | Ask::Protocol { .. } => "another property",
            Ask::Geometry => "its size",
            Ask::Layout => "partitions",
            Ask::Extents => "its drives",
            Ask::Forecast => "SMART",
            Ask::Media => "a card or disk in it",
        }
    }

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
    /// The same, and how to give them: a normal start has none, and a second one only brings the
    /// first one's window forward.
    AsAdmin,
    /// Refused to an administrator too.
    Refused,
    Asleep,
    NoMedia,
    /// Unplugged while it was read.
    Gone,
    /// A volume whose drive said that it is gone when it was asked, and then left the list.
    Unplugged,
    /// The drive, its driver or its USB bridge has no such fact.
    NotGiven,
    /// Not known to be an internal SATA or NVMe drive.
    NotAsked,
    /// It failed to answer an earlier question.
    Distrusted,
    /// An earlier visit's question to it never came back.
    StillOut,
    /// A volume whose drive isn't known, while one of the drives failed.
    Unsure,
    /// The same, while one was unplugged when it was asked.
    MaybeUnplugged,
    /// The counters ask every drive, so they stop when one failed.
    Stopped,
    /// They wait for a list that comes at once, since a drive said that it is gone.
    Paused,
    /// BitLocker's question goes to every drive and volume, and one of the others failed, isn't
    /// known to be an internal SATA or NVMe one, is asleep, or isn't open or known.
    AllFailed,
    AllNotAsked,
    AllAsleep,
    AllNotOpen,
    /// This edition of Windows has no BitLocker.
    Missing,
    /// Windows' answer about BitLocker leaves the volume out.
    LeftOut,
    /// The answer has more than there is room for.
    TooLong,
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
            Why::AsAdmin => {
                "needs administrator rights: close Mister Cleaner, \
                 then right-click it and choose \"Run as administrator\""
            }
            Why::Refused => "Windows refused to tell (access denied)",
            Why::Asleep => "the drive is asleep, and isn't woken to read this",
            Why::NoMedia => "no card or disk in it",
            Why::Gone => "the drive was unplugged",
            Why::Unplugged => {
                "not asked again until this program is restarted: \
                 its drive was unplugged while it was asked"
            }
            Why::NotGiven => "not given by this drive or its driver",
            Why::NotAsked => "not asked: only internal SATA and NVMe drives are, others may reset",
            Why::Distrusted => "not asked again: the drive failed to answer before",
            Why::StillOut => "not asked: the drive still owes an earlier answer",
            Why::Unsure => "not asked: a drive failed to answer, and this may be on it",
            Why::MaybeUnplugged => {
                "not asked again until this program is restarted: \
                 a drive was unplugged while it was asked, and this may be on it"
            }
            Why::Stopped => "not measured any more: a drive failed to answer",
            Why::Paused => {
                "not measured now: a drive was unplugged, \
                 and Windows is slow to say whether it is back"
            }
            Why::AllFailed => "not asked: a drive failed to answer, and Windows would ask them all",
            Why::AllNotAsked => {
                "not asked: Windows would ask every drive, \
                 and one of them isn't an internal SATA or NVMe drive"
            }
            Why::AllAsleep => "not asked: Windows would ask every drive, and one of them is asleep",
            Why::AllNotOpen => {
                "not asked: Windows would ask every volume, \
                 and one of them isn't open or its drive isn't known"
            }
            Why::Missing => "not available on this Windows",
            Why::LeftOut => "Windows gives none for this volume",
            Why::TooLong => "the answer is longer than this page reads",
            Why::Older(first) => return format!("needs {first} or later"),
            Why::NotMounted => "not opened by Windows, so left alone",
            Why::Damaged => "the drive's answer makes no sense",
            Why::Error(n) => return format!("couldn't be read (error {n})"),
        }
        .into()
    }

    /// What a Windows error means here. `removable`: from a drive whose card or disk comes out.
    pub fn of(code: u32, elevated: bool, removable: bool) -> Why {
        match code {
            5 if elevated => Why::Refused,
            5 => Why::NeedsAdmin,
            // Not ready; no media in drive.
            21 | 1112 if removable => Why::NoMedia,
            // File, path or device not found; no such device; not connected; removed.
            2 | 3 | 55 | 433 | 1167 | 1617 => Why::Gone,
            // Invalid function; not supported; invalid parameter.
            1 | 50 | 87 => Why::NotGiven,
            // The buffer is too small; there is more.
            122 | 234 => Why::TooLong,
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
    /// The instance ids of all it hangs on, from its controller up to the device tree's root, or
    /// as far as they could be read.
    pub ancestors: Vec<String>,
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
    /// Every volume's BitLocker state. Windows asks every volume there is for this, so it is only
    /// called when every drive and volume may be asked ([`Reader::ask_encryption`]).
    fn bitlocker(&self) -> Result<Vec<Encryption>, WmiError>;
    /// The drive Windows is on (`C:\`).
    fn windows_root(&self) -> Option<String>;
    /// Each drive's work since the last call (empty on the first), from Windows' counters; none
    /// when it has none.
    fn activity(&self) -> Option<Vec<Activity>>;
    /// A line about one question, for the log: no path, name, serial number or label in it.
    fn log(&self, _line: &str) {}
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
    pub bitlocker: Fact<Encryption>,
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
}

impl Snapshot {
    /// The drive letters with their space, as the Summary page lists them, or why there is none.
    /// Left out: a letter not read yet, an empty reader's, and one Windows hasn't opened.
    pub fn letters(&self) -> Vec<crate::live::Volume> {
        let mut out = Vec::new();
        for v in self.volumes.iter().flatten() {
            let (space, missing) = match v.space {
                Ok(space) => (space, None),
                Err(Why::Reading | Why::NoMedia | Why::NotMounted) => continue,
                Err(why) => (Space::default(), Some(why)),
            };
            let info = v.info.as_ref().ok();
            let letters = v.mounts.iter().filter(|m| is_letter(m));
            out.extend(letters.map(|m| crate::live::Volume {
                letter: m[..2].to_string(),
                kind: v.kind(),
                label: info.map(|i| i.label.clone()).unwrap_or_default(),
                file_system: info.map(|i| i.file_system.clone()).unwrap_or_default(),
                total: space.total,
                free: space.free,
                missing,
            }));
        }
        out.sort_by(|a, b| a.letter.cmp(&b.letter));
        out
    }
}

/// "C:\", not a mount folder.
fn is_letter(mount: &str) -> bool {
    mount.len() == 3 && mount.ends_with(":\\")
}

/// How long a drive or volume may take before the page says it didn't answer.
pub const LIMIT: Duration = Duration::from_secs(10);
/// How often the drives and volumes are listed again.
const LIST_EVERY: Duration = Duration::from_secs(5);
/// How often a drive is asked for its number and whether it is awake, when the lists stay as
/// they are; at once when they changed.
const CHECK_EVERY: Duration = Duration::from_secs(30);
/// How often a volume's label, space and "needs a check" mark are read.
const VOLUME_EVERY: Duration = Duration::from_secs(30);
/// At most how often the counters are read (the page samples about once a second).
const WORK_EVERY: Duration = Duration::from_millis(500);
/// How old the counters' values may be while they wait for a list ([`Reader::may_count`]): two
/// lists, and the second a sample comes late.
const WORK_KEPT: Duration = Duration::from_secs(12);
/// How often a removable drive is asked whether a card or disk came or went.
const MEDIA_EVERY: Duration = Duration::from_secs(30);
/// How often a temperature is read again: of a drive without moving parts, and of any other
/// (which also has to have worked since).
const TEMPERATURE_EVERY: Duration = Duration::from_secs(5);
const TEMPERATURE_EVERY_SPINNING: Duration = Duration::from_secs(60);
/// How long one sample waits for the answers it asked for: most come at once.
const GRACE: Duration = Duration::from_millis(250);
/// How long the look at the lists right before BitLocker's question may take: one that took
/// longer may tell what was there before, so it is looked at again, [`LOOKS`] times at most.
pub(crate) const SOON: Duration = Duration::from_millis(500);
const LOOKS: usize = 3;
/// The most drives and volumes shown.
pub(crate) const MAX_DRIVES: usize = 128;
pub(crate) const MAX_VOLUMES: usize = 256;
/// The first build of Windows 10: older ones have no such properties.
const WINDOWS_10: u32 = 10240;

/// What a sample is for, which is what its drives are asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// The drive letters and their space (the Summary page): of a drive only what it is, its
    /// number and whether it is awake.
    Letters,
    /// The Storage page.
    Page,
}

/// Reads what a drive says of itself, as deep as asked.
fn read_drive<P: StorageProbe>(q: &mut Asker<P>, device: &DiskDevice, depth: Depth) -> DriveFacts {
    let path = device.path.as_str();
    // First of all: what it is decides what else it may be asked.
    q.trusted = false;
    let descriptor = q.get(path, DEVICE, decode::descriptor);
    q.trusted = trusted(device, &descriptor);
    q.removable = descriptor.as_ref().is_ok_and(|d| d.removable);
    let number = q.number(path);
    let quiet = if q.asleep(path) {
        Some(Why::Asleep)
    } else if q.removable && depth == Depth::Page {
        q.get(path, Ask::Media, |_| Some(()))
            .err()
            .filter(|&w| w == Why::NoMedia)
    } else {
        None
    };
    let rest = match depth {
        Depth::Letters => Some(Why::Reading),
        Depth::Page => quiet,
    };
    if let Some(why) = rest {
        return DriveFacts {
            number,
            descriptor,
            quiet,
            ..DriveFacts::all(why)
        };
    }
    let kind = descriptor.as_ref().map_or(0, |d| d.bus);
    let ten = q.probe.build() >= WINDOWS_10;
    let size = q.get(path, Ask::Geometry, decode::size);
    let layout = q.get(path, Ask::Layout, decode::layout);
    let sectors = q.get(path, ALIGNMENT, decode::sectors);
    let seek_penalty = q.get(path, SEEK_PENALTY, decode::flag);
    let trim = q.get(path, TRIM, decode::flag);
    // What a kind of drive can't have, or this Windows can't tell, isn't asked for.
    let (is_ata, is_nvme) = (kind == bus::SATA, kind == bus::NVME);
    let none = |applies: bool| match (q.trusted, applies) {
        (false, _) => q.untrusted(),
        (true, true) if !ten => Why::Older("Windows 10"),
        _ => Why::NotGiven,
    };
    let (mut ata, mut nvme, mut health) =
        (Err(none(is_ata)), Err(none(is_nvme)), Err(none(is_nvme)));
    if is_ata && ten {
        ata = q.get(path, ATA_IDENTITY, |b| {
            decode::protocol(b, 512).and_then(decode::ata_identity)
        });
    }
    if is_nvme && ten {
        nvme = q.get(path, NVME_IDENTITY, |b| {
            decode::protocol(b, 4096).and_then(decode::nvme_identity)
        });
        health = q.get(path, NVME_HEALTH, |b| {
            decode::protocol(b, 512).and_then(decode::nvme_health)
        });
    }
    let smart = if is_nvme {
        Err(none(false))
    } else {
        q.get(path, Ask::Forecast, decode::smart)
    };
    let temperature = if ten {
        q.get(path, TEMPERATURE, decode::temperature)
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

/// Reads a drive again if Windows gave it another number, it woke up, or (asked only when
/// `media`) its card or disk came or went, since `before`; none when nothing changed. One that
/// fell asleep keeps the facts read while it was awake.
fn read_again<P: StorageProbe>(
    q: &mut Asker<P>,
    device: &DiskDevice,
    depth: Depth,
    before: &DriveFacts,
    media: bool,
) -> Option<DriveFacts> {
    let path = device.path.as_str();
    q.removable = before.descriptor.as_ref().is_ok_and(|d| d.removable);
    let number = q.number(path);
    if number.is_ok() && number != before.number {
        return Some(read_drive(q, device, depth));
    }
    if number == Err(Why::Distrusted) || q.ended.get().is_some() || q.asleep(path) {
        return None;
    }
    let now = match before.quiet {
        // Awake now.
        Some(Why::Asleep) => None,
        _ if !(q.removable && media) => return None,
        _ => match q.get(path, Ask::Media, |_| Some(())) {
            Err(Why::NoMedia) => Some(Why::NoMedia),
            Err(_) => return None,
            Ok(()) => None,
        },
    };
    (now != before.quiet).then(|| read_drive(q, device, depth))
}

/// Windows' numbers for the drives, and their paths.
type Numbers = BTreeMap<u32, String>;

/// Which drives a volume is on, from its parts: none when that can't be told.
fn drives_of(extents: &Fact<Vec<Extent>>, numbers: &Numbers) -> Option<BTreeSet<String>> {
    match extents {
        Ok(e) => e.iter().map(|x| numbers.get(&x.disk).cloned()).collect(),
        // A volume with no drive under it: a RAM disk, a file shown as a drive.
        Err(Why::NotGiven) => Some(BTreeSet::new()),
        Err(_) => None,
    }
}

/// The volume's device and its parts, which Windows' volume manager knows by itself.
fn volume_parts<P: StorageProbe>(
    q: &mut Asker<P>,
    id: &str,
) -> (Fact<VolumeDevice>, Fact<Vec<Extent>>) {
    let bare = id.trim_end_matches('\\');
    let device = q.volume(id, "its device", |p| p.volume_device(id));
    let d = match device {
        Ok(d) if !d.optical => d,
        Ok(_) => return (device, Err(Why::NotGiven)),
        Err(why) => return (device, Err(why)),
    };
    q.removable |= d.removable;
    let extents = q
        .volume(id, Ask::Extents.name(), |p| p.ask(bare, Ask::Extents))
        .and_then(|b| decode::extents(&b).ok_or(Why::Damaged));
    // A drive with no partitions of its own (an old card reader) knows only its number.
    let extents = match extents {
        Err(why @ (Why::NotGiven | Why::NoMedia)) => q
            .volume(id, Ask::Number.name(), |p| p.ask(bare, Ask::Number))
            .and_then(|b| decode::number(&b).ok_or(Why::Damaged))
            .map(|disk| {
                vec![Extent {
                    disk,
                    ..Extent::default()
                }]
            })
            .map_err(|e| if q.ended.get().is_some() { e } else { why }),
        e => e,
    };
    (device, extents)
}

/// A volume before anything is known of it but its name.
fn blank_volume(id: &str, why: Why) -> Volume {
    Volume {
        id: id.into(),
        mounts: Vec::new(),
        device: VolumeDevice::default(),
        extents: Err(why),
        info: Err(why),
        space: Err(why),
        dirty: Err(why),
        bitlocker: Err(why),
        asleep: false,
        windows: false,
    }
}

/// Finds out which drives a volume is on. Its values are for its drives' own queue to read.
fn place_volume<P: StorageProbe>(q: &mut Asker<P>, id: &str, numbers: &Numbers) -> Volume {
    let mut v = blank_volume(id, Why::Reading);
    let (device, extents) = volume_parts(q, id);
    match device {
        Ok(d) => v.device = d,
        Err(why) => (v.info, v.space, v.dirty) = (Err(why), Err(why), Err(why)),
    }
    if !v.device.optical {
        let on = drives_of(&extents, numbers);
        if device.is_ok() && on.is_none() {
            let why = extents.as_ref().err().copied().unwrap_or(Why::Unsure);
            (v.info, v.space, v.dirty) = (Err(why), Err(why), Err(why));
        }
        q.distrust.place(id, on.filter(|_| device.is_ok()));
    }
    v.extents = extents;
    v
}

/// Reads a volume that is on the drives `on` (none of them asleep), as last seen in `before`;
/// none when it turns out to be on others.
fn read_volume<P: StorageProbe>(
    q: &mut Asker<P>,
    before: &Volume,
    on: &BTreeSet<String>,
    numbers: &Numbers,
    depth: Depth,
) -> Option<Volume> {
    let id = before.id.as_str();
    let mut v = before.clone();
    let none = |mut v: Volume, why| {
        (v.info, v.space, v.dirty) = (Err(why), Err(why), Err(why));
        Some(v)
    };
    v.asleep = on.iter().any(|path| q.asleep(path));
    if v.asleep {
        return none(v, Why::Asleep);
    }
    let (device, extents) = volume_parts(q, id);
    v.device = match device {
        Ok(d) => d,
        Err(why) => return none(v, why),
    };
    let moved = drives_of(&extents, numbers).is_some_and(|now| now != *on);
    v.extents = extents;
    if moved {
        q.distrust.place(id, None);
        return None;
    }
    if !v.device.mounted {
        return none(v, Why::NotMounted);
    }
    v.info = q
        .volume(id, "label and file system", |p| p.volume_info(id))
        .map(|mut i| {
            i.label = crate::board::clean(&i.label);
            i.file_system = crate::board::clean(&i.file_system);
            i
        });
    v.space = match v.info {
        // Empty, or unplugged, since a moment ago: not asked again.
        Err(w @ (Why::NoMedia | Why::Gone)) => Err(w),
        _ => q.volume(id, "space", |p| p.space(id)),
    };
    v.dirty = match (q.probe.elevated(), depth) {
        (false, _) => Err(Why::NeedsAdmin),
        // It opens the volume with read access, and the Summary page doesn't show it.
        (true, Depth::Letters) => Err(Why::Reading),
        (true, Depth::Page) => q.volume(id, "needs a check", |p| p.dirty(id)),
    };
    Some(v)
}

/// Whether there was an answer at all, in the log.
fn came(any: bool) -> String {
    if any { "ok" } else { "no answer" }.into()
}

/// One question's answer over time: the last one, and the one being waited for.
struct Slot<T> {
    value: Option<T>,
    waiting: Option<(Receiver<T>, Duration)>,
    failed: bool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Slot {
            value: None,
            waiting: None,
            failed: false,
        }
    }
}

impl<T: Send + 'static> Slot<T> {
    /// Asks on a thread of its own; `out` is written down until the answer is there.
    fn ask<P: StorageProbe>(
        &mut self,
        probe: &P,
        now: Duration,
        out: Vec<Out>,
        read: impl FnOnce(&P) -> T + Send + 'static,
    ) {
        let (tx, rx) = channel();
        let own = probe.clone();
        self.waiting = Some((rx, now));
        probe.spawn(Box::new(move || {
            let answer = read(&own);
            drop(out);
            // Nobody waits any more when the page was closed.
            let _ = tx.send(answer);
        }));
    }

    /// Takes the answer if it came by `deadline`; whether one did.
    fn take(&mut self, deadline: Instant) -> bool {
        let Some((rx, _)) = &self.waiting else {
            return false;
        };
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(v) => {
                self.value = Some(v);
                self.failed = false;
            }
            Err(RecvTimeoutError::Timeout) => return false,
            // Its thread ended without an answer.
            Err(RecvTimeoutError::Disconnected) => self.failed = true,
        }
        self.waiting = None;
        !self.failed
    }

    /// Why there is no new answer: failed, or too long in coming.
    fn trouble(&self, now: Duration) -> Option<Why> {
        match &self.waiting {
            Some((_, since)) if now.saturating_sub(*since) >= LIMIT => Some(Why::TimedOut),
            _ if self.failed => Some(Why::Failed),
            _ => None,
        }
    }
}

/// What a drive's queue brought.
struct Answer {
    facts: Option<DriveFacts>,
    temperature: Option<Fact<Temperature>>,
    volumes: Vec<(String, Option<Volume>)>,
}

/// A drive and its one queue: at most one thread asks it, or a volume on it, at a time.
struct DriveState {
    device: DiskDevice,
    queue: Slot<Answer>,
    /// What fails when the queue doesn't come back: this drive, and any other its volumes are on.
    keys: Vec<String>,
    /// How deep the facts being read go, and the last ones that came.
    asked_depth: Depth,
    depth: Depth,
    known: Option<Arc<DriveFacts>>,
    temperature: Option<Fact<Temperature>>,
    temperature_asked: Duration,
    /// It read or wrote since its temperature was last asked.
    worked: bool,
    checked: Duration,
    /// What Windows lists changed since then.
    recheck: bool,
    media_asked: Duration,
}

#[derive(Default)]
struct VolumeState {
    /// Its letters and mount folders.
    mounts: Vec<String>,
    value: Option<Volume>,
    /// The last values read while its drives were awake.
    known: Option<Volume>,
    asked: Option<Duration>,
    /// The queue of a volume that is on no drive.
    own: Slot<Option<Volume>>,
}

impl VolumeState {
    fn due(&self, now: Duration, depth: Depth) -> bool {
        (self.shallow(depth)
            || self
                .asked
                .is_none_or(|t| now.saturating_sub(t) >= VOLUME_EVERY))
            && !self.optical()
    }

    /// Whether less was asked of it than `depth` shows.
    fn shallow(&self, depth: Depth) -> bool {
        let unmarked = |v: &Volume| v.space.is_ok() && v.dirty == Err(Why::Reading);
        self.asked.is_none() || (depth == Depth::Page && self.value.as_ref().is_some_and(unmarked))
    }

    /// Optical drives have a page of their own; once seen to be one it isn't asked again.
    fn optical(&self) -> bool {
        self.value.as_ref().is_some_and(|v| v.device.optical)
    }

    /// Takes in what was read; none when the volume turned out to be on other drives.
    fn keep(&mut self, v: Option<Volume>) {
        let Some(v) = v else {
            self.asked = None;
            return;
        };
        if v.space.is_ok() {
            self.known = Some(v.clone());
        }
        self.value = Some(v);
    }
}

/// The drives, and the volumes with their letters and folders; none of either when Windows
/// didn't list them.
type Listed = (Option<Vec<DiskDevice>>, Option<Vec<(String, Vec<String>)>>);

/// Windows' lists right now.
fn list<P: StorageProbe>(p: &P) -> Listed {
    let volumes = p.volumes().map(|all| {
        let with = |id: String| {
            let mounts = p.mounts(&id);
            (id, mounts)
        };
        all.into_iter().take(MAX_VOLUMES).map(with).collect()
    });
    (p.disks(), volumes)
}

/// Whether Windows lists the same drives and volumes right now as `known`. No list, or only slow
/// ones, is a no: what is there isn't known then.
fn same_as_listed<P: StorageProbe>(
    p: &P,
    distrust: &Distrust,
    known: &(BTreeSet<String>, BTreeSet<String>),
) -> bool {
    for _ in 0..LOOKS {
        let start = Instant::now();
        // The drives last: nearest to the question.
        let look = || {
            let volumes = p.volumes();
            (p.disks(), volumes)
        };
        let now = distrust.question(p, Whom::Lists, "listed again", look, |l| {
            came(l.0.is_some() && l.1.is_some())
        });
        let (Some(disks), Some(volumes)) = now else {
            return false;
        };
        let disks: BTreeSet<String> = disks.into_iter().map(|d| d.path).collect();
        let volumes: BTreeSet<String> = volumes.into_iter().collect();
        if (&disks, &volumes) != (&known.0, &known.1) {
            return false;
        }
        if start.elapsed() < SOON {
            return true;
        }
    }
    false
}

/// The drives' and volumes' reader, kept while System Info is on screen: what is asked once, and
/// what again.
pub struct Reader<P> {
    pub(crate) probe: P,
    pub(crate) distrust: Distrust,
    me: u64,
    windows: Option<String>,
    list: Slot<Listed>,
    /// When it was asked for, or came.
    list_asked: Option<Duration>,
    /// The last sample, and the last one whose list was asked for and came in it.
    sampled: Duration,
    fresh: Option<Duration>,
    /// Since when the Storage page is on screen, none on another page.
    page_since: Option<Duration>,
    /// The drives' paths and the volumes' names as last listed.
    listed: (BTreeSet<String>, BTreeSet<String>),
    drives: BTreeMap<String, DriveState>,
    volumes: BTreeMap<String, VolumeState>,
    /// Volumes to look for again: a drive of theirs went, and a new one came.
    moved: BTreeSet<String>,
    /// Finds out which drives new volumes are on, while no drive is asked anything else.
    places: Slot<Vec<(String, Volume)>>,
    work: Slot<Option<Vec<Activity>>>,
    work_asked: Option<Duration>,
    encryption: Slot<Fact<Vec<Encryption>>>,
    /// When BitLocker was asked for, and the volumes there were.
    encryption_asked: Option<(Duration, BTreeSet<String>)>,
    /// When a drive turned out to be asleep right before that question.
    encryption_slept: Option<Duration>,
    /// The look at the lists right before it found others than are known, or none: not asked
    /// before the next list was taken in.
    encryption_unlisted: bool,
}

impl<P: StorageProbe> Reader<P> {
    /// `distrust`: the program's one record of the drives.
    pub fn new(probe: P, distrust: Distrust) -> Reader<P> {
        Reader {
            me: distrust.reader(),
            distrust,
            windows: probe.windows_root(),
            probe,
            list: Slot::default(),
            list_asked: None,
            sampled: Duration::ZERO,
            fresh: None,
            page_since: None,
            listed: Default::default(),
            drives: BTreeMap::new(),
            volumes: BTreeMap::new(),
            moved: BTreeSet::new(),
            places: Slot::default(),
            work: Slot::default(),
            work_asked: None,
            encryption: Slot::default(),
            encryption_asked: None,
            encryption_slept: None,
            encryption_unlisted: false,
        }
    }

    /// The facts now; `now` counts from any fixed moment.
    pub fn sample(&mut self, now: Duration, depth: Depth) -> Snapshot {
        let deadline = Instant::now() + GRACE;
        for line in self.distrust.overdue() {
            self.probe.log(&line);
        }
        if self.list.waiting.is_none()
            && self
                .list_asked
                .is_none_or(|t| now.saturating_sub(t) >= LIST_EVERY)
            && let Some(out) = self.distrust.take(vec![LISTS.into()], self.me)
        {
            self.list_asked = Some(now);
            let distrust = self.distrust.clone();
            self.list.ask(&self.probe, now, vec![out], move |p| {
                distrust.question(
                    p,
                    Whom::Lists,
                    "listed",
                    || list(p),
                    |l| came(l.0.is_some() && l.1.is_some()),
                )
            });
        }
        self.sampled = now;
        self.page_since = (depth == Depth::Page).then(|| self.page_since.unwrap_or(now));
        let since = self.list.waiting.as_ref().map(|w| w.1);
        let listed = self.list.take(deadline);
        if since.is_some() && self.list.waiting.is_none() {
            // Counted from the answer, so that a slow list isn't asked for again at once.
            self.list_asked = Some(now);
        }
        if listed {
            // One that took longer may tell what was there before.
            self.fresh = since.filter(|t| *t == now).or(self.fresh);
            self.encryption_unlisted = false;
            self.keep_listed();
        }
        // The drives first, then which volumes are on them, then the volumes: each as soon as
        // the one before is known, in this sample when the answers come at once.
        loop {
            self.ask(now, depth);
            let came = self.take(now, deadline);
            let more = self.more(depth) || self.work_due(now, depth);
            if !came || !more || Instant::now() >= deadline {
                break;
            }
        }
        self.snapshot(now, depth)
    }

    /// Whether an answer is still waited for, or a first question still to be asked.
    pub fn waiting(&self, depth: Depth) -> bool {
        self.list.waiting.is_some()
            || self.places.waiting.is_some()
            || self.work.waiting.is_some()
            || self.encryption.waiting.is_some()
            || self.drives.values().any(|d| d.queue.waiting.is_some())
            || self.volumes.values().any(|v| v.own.waiting.is_some())
            || self.more(depth)
    }

    /// Whether something was never asked that may be asked now.
    fn more(&self, depth: Depth) -> bool {
        let open = self.all_answered() && !self.distrust.any_out();
        self.drives
            .iter()
            .any(|(path, d)| d.shallow(depth) && self.may_ask(path))
            || (open && depth == Depth::Page && self.work_asked.is_none() && self.may_count())
            || self
                .volumes
                .iter()
                .any(|(id, v)| v.shallow(depth) && self.may_ask_volume(id))
            || self.encryption_due(self.sampled)
    }

    /// Whether BitLocker was asked for on this visit to the page.
    fn encryption_asked(&self) -> Option<&BTreeSet<String>> {
        let (when, of) = self.encryption_asked.as_ref()?;
        self.page_since.is_some_and(|t| *when >= t).then_some(of)
    }

    /// Whether to ask for it now: once a visit, and again only for a volume that came since.
    fn encryption_due(&self, now: Duration) -> bool {
        self.page_since.is_some()
            && !self.encryption_unlisted
            // One that is out may bring a drive that isn't known.
            && self.list.waiting.is_none()
            && self
                .encryption_asked()
                .is_none_or(|of| !self.listed.1.is_subset(of))
            && self
                .encryption_slept
                .is_none_or(|t| now.saturating_sub(t) >= CHECK_EVERY)
            && !self.distrust.any_out()
            && !self.distrust.asking_all()
            && self.no_encryption(now).is_none()
    }

    /// Why BitLocker isn't asked for: the question goes to every drive and volume there is, so
    /// each has to be one that may be asked. What isn't known counts as one that may not.
    fn no_encryption(&self, now: Duration) -> Option<Why> {
        if !self.probe.elevated() {
            // What a start as administrator wouldn't change comes first: nobody is sent there
            // for nothing. A drive that failed or sleeps may answer that next start.
            let settled = !self.distrust.any_failed() && !self.distrust.any_gone();
            return Some(match self.unfit(now) {
                Some(why @ (Why::AllNotAsked | Why::Older(_))) => why,
                Some(why @ (Why::AllNotOpen | Why::Reading)) if settled => why,
                _ => Why::AsAdmin,
            });
        }
        if self.distrust.any_failed() {
            return Some(Why::AllFailed);
        }
        if !self.may_count() {
            // As the counters: a drive that said it is gone may be back.
            let late = self
                .page_since
                .is_some_and(|t| now.saturating_sub(t) > WORK_KEPT);
            return Some(if late { Why::Paused } else { Why::Reading });
        }
        self.unfit(now)
    }

    /// The drive or volume that can't be asked, as far as the last list goes.
    fn unfit(&self, now: Duration) -> Option<Why> {
        let Some((Some(disks), Some(volumes))) = &self.list.value else {
            return Some(Why::Reading);
        };
        // The lists are cut at these.
        if disks.is_empty() || disks.len() > MAX_DRIVES || volumes.len() >= MAX_VOLUMES {
            return Some(Why::AllNotOpen);
        }
        let other = |d: &DriveState| {
            d.known
                .as_ref()
                .is_some_and(|f| !trusted(&d.device, &f.descriptor))
        };
        if self.drives.values().any(other) {
            return Some(match untrusted(&self.probe) {
                Why::NotAsked => Why::AllNotAsked,
                older => older,
            });
        }
        if self.drives.values().any(|d| d.known.is_none()) {
            return Some(Why::Reading);
        }
        let asleep = |d: &DriveState| {
            d.known
                .as_ref()
                .is_some_and(|f| f.quiet == Some(Why::Asleep))
        };
        let slept = self
            .encryption_slept
            .is_some_and(|t| now.saturating_sub(t) < CHECK_EVERY);
        if slept || self.drives.values().any(asleep) {
            return Some(Why::AllAsleep);
        }
        let open = |(id, s): (&String, &VolumeState)| {
            let v = s.value.as_ref();
            let on = self.distrust.drives_of(id);
            match (v, on) {
                (None, _) if !self.distrust.unsure(id) => Some(Why::Reading),
                (Some(v), Some(on))
                    if !on.is_empty() && on.iter().all(|p| self.drives.contains_key(p)) =>
                {
                    match v.space {
                        Err(Why::Reading) => Some(Why::Reading),
                        _ if v.asleep => Some(Why::AllAsleep),
                        _ => (!v.device.mounted).then_some(Why::AllNotOpen),
                    }
                }
                _ => Some(Why::AllNotOpen),
            }
        };
        self.volumes.iter().find_map(open)
    }

    /// The volume's BitLocker state as Windows gave it on this visit, or why there is none.
    fn encryption_of(&self, v: &Volume, now: Duration) -> Fact<Encryption> {
        // The volume's own reason says more than another's. Without administrator rights only one
        // that they wouldn't change counts.
        let elevated = self.probe.elevated();
        let own = self.why_volume(&v.id).filter(|w| *w != Why::Unsure);
        if let Some(why) = own.filter(|_| elevated) {
            return Err(why);
        }
        if self.encryption_asked().is_some_and(|of| of.contains(&v.id)) {
            if let Some(why) = self.encryption.trouble(now) {
                return Err(why);
            }
            if self.encryption.waiting.is_some() {
                return Err(Why::Reading);
            }
            return match &self.encryption.value {
                Some(Ok(all)) => {
                    let own = |e: &&Encryption| {
                        e.volume
                            .as_ref()
                            .is_some_and(|id| id.eq_ignore_ascii_case(&v.id))
                    };
                    all.iter().find(own).cloned().ok_or(Why::LeftOut)
                }
                Some(Err(why)) => Err(*why),
                None => Err(Why::Reading),
            };
        }
        if v.asleep && elevated {
            return Err(Why::Asleep);
        }
        let on = self.distrust.drives_of(&v.id).unwrap_or_default();
        let own = on.iter().filter_map(|p| self.drives.get(p));
        for (d, f) in own.filter_map(|d| Some((d, d.known.as_ref()?))) {
            if !trusted(&d.device, &f.descriptor) {
                return Err(untrusted(&self.probe));
            }
        }
        if v.space == Err(Why::NotMounted) {
            return Err(Why::NotMounted);
        }
        Err(self.no_encryption(now).unwrap_or(Why::Reading))
    }

    fn may_ask(&self, key: &str) -> bool {
        self.distrust.why_not(key, self.me).is_none()
    }

    /// Whether the counters, which ask every drive, may be read as far as the list goes: once a
    /// drive said that it is gone, only right after a list that would tell if it is back.
    fn may_count(&self) -> bool {
        !self.distrust.any_gone() || self.fresh == Some(self.sampled)
    }

    /// Why the counters' last values aren't now's, when they had to wait for a list.
    fn no_counters(&self, now: Duration) -> Option<Why> {
        if !self.distrust.any_gone() {
            return None;
        }
        let last = self.work_asked.max(self.page_since)?;
        if now.saturating_sub(last) > WORK_KEPT {
            return Some(Why::Paused);
        }
        // Read before the page was left and opened again.
        (self.work_asked < self.page_since).then_some(Why::Reading)
    }

    /// Whether every drive is listed, has answered, and none failed, in this program's life:
    /// only then is something asked that may turn out to be on any of them.
    fn all_answered(&self) -> bool {
        self.list.value.as_ref().is_some_and(|l| l.0.is_some())
            && !self.distrust.any_failed()
            && self
                .drives
                .iter()
                .all(|(path, d)| d.known.is_some() && self.may_ask(path))
    }

    /// Whether the volume may be asked: its drives are known, answered and are trusted still; or
    /// all drives there are did and are.
    fn may_ask_volume(&self, id: &str) -> bool {
        match self.distrust.drives_of(id) {
            Some(on) if !on.is_empty() => on.iter().all(|path| {
                self.may_ask(path) && self.drives.get(path).is_some_and(|d| d.known.is_some())
            }),
            Some(_) => self.all_answered() && self.may_ask(id),
            None => self.all_answered() && self.may_ask(id) && !self.distrust.unsure(id),
        }
    }

    /// Starts what is due: one thread at most for each drive.
    fn ask(&mut self, now: Duration, depth: Depth) {
        let (page, shown) = (depth == Depth::Page, depth);
        // The counters and BitLocker ask every drive: nothing else is asked until they answered.
        if self.distrust.asking_all() {
            return;
        }
        let numbers: Numbers = self
            .drives
            .iter()
            .filter_map(|(path, d)| Some((d.known.as_ref()?.number.ok()?, path.clone())))
            .collect();
        self.ask_places(now, depth, &numbers);
        // Each due volume, in the queue of the first of its drives.
        let mut due: BTreeMap<String, Vec<(Volume, BTreeSet<String>)>> = BTreeMap::new();
        for (id, v) in &mut self.volumes {
            if !v.due(now, depth) {
                continue;
            }
            let Some(on) = self.distrust.drives_of(id) else {
                continue;
            };
            let before = v
                .value
                .clone()
                .unwrap_or_else(|| blank_volume(id, Why::Reading));
            if let Some(first) = on.first() {
                due.entry(first.clone()).or_default().push((before, on));
            }
        }
        self.ask_own(now, depth, &numbers);
        let answered: BTreeSet<String> = self
            .drives
            .iter()
            .filter(|(_, d)| d.known.is_some())
            .map(|(path, _)| path.clone())
            .collect();
        for (path, d) in &mut self.drives {
            if d.queue.waiting.is_some() {
                continue;
            }
            let Some(out) = self.distrust.take(vec![path.clone()], self.me) else {
                continue;
            };
            let first = d.shallow(depth);
            let removable = |f: &DriveFacts| f.descriptor.as_ref().is_ok_and(|d| d.removable);
            let media = !first
                && page
                && now.saturating_sub(d.media_asked) >= MEDIA_EVERY
                && d.known.as_deref().is_some_and(removable);
            let again =
                !first && (media || d.recheck || now.saturating_sub(d.checked) >= CHECK_EVERY);
            let temperature = !first && page && d.temperature_due(now);
            let (mut outs, mut keys, mut volumes) = (vec![out], vec![path.clone()], Vec::new());
            // The volumes, once their drives have all answered. One that is on several is asked
            // while none of the others is asked anything.
            for (v, on) in due.remove(path).filter(|_| !first).into_iter().flatten() {
                let others: Vec<String> =
                    on.iter().filter(|p| !keys.contains(p)).cloned().collect();
                if !others.iter().all(|p| answered.contains(p)) {
                    continue;
                }
                if !others.is_empty() {
                    let Some(out) = self.distrust.take(others.clone(), self.me) else {
                        continue;
                    };
                    outs.push(out);
                    keys.extend(others);
                }
                if let Some(s) = self.volumes.get_mut(&v.id) {
                    s.asked = Some(now);
                }
                volumes.push((v, on));
            }
            if !(first || again || temperature || !volumes.is_empty()) {
                continue;
            }
            if first || again {
                (d.checked, d.recheck) = (now, false);
            }
            if first || media {
                d.media_asked = now;
            }
            if temperature {
                (d.worked, d.temperature_asked) = (false, now);
            }
            (d.keys, d.asked_depth) = (keys.clone(), depth.max_of(d.depth, d.known.is_some()));
            let (device, before) = (d.device.clone(), d.known.clone());
            let (distrust, numbers, depth) =
                (self.distrust.clone(), numbers.clone(), d.asked_depth);
            d.queue.ask(&self.probe, now, outs, move |p| {
                let mut q = Asker {
                    probe: p,
                    distrust: &distrust,
                    keys: &keys[..1],
                    trusted: false,
                    removable: false,
                    placing: false,
                    ended: Cell::new(None),
                };
                let mut a = Answer {
                    facts: None,
                    temperature: None,
                    volumes: Vec::new(),
                };
                a.facts = match &before {
                    Some(b) if !first => again
                        .then(|| read_again(&mut q, &device, depth, b, media))
                        .flatten(),
                    _ => Some(read_drive(&mut q, &device, depth)),
                };
                // Changed: what follows is asked when that is taken in.
                if a.facts.is_some() {
                    a.volumes = volumes.into_iter().map(|(v, _)| (v.id, None)).collect();
                    return a;
                }
                if temperature && let Some(b) = &before {
                    a.temperature = Some(if q.asleep(&device.path) {
                        Err(Why::Asleep)
                    } else {
                        q.trusted = trusted(&device, &b.descriptor);
                        q.get(&device.path, TEMPERATURE, decode::temperature)
                    });
                }
                for (v, on) in volumes {
                    let on_keys: Vec<String> = on.iter().cloned().collect();
                    let mut q = Asker {
                        probe: p,
                        distrust: &distrust,
                        keys: &on_keys,
                        trusted: false,
                        removable: false,
                        placing: false,
                        ended: Cell::new(None),
                    };
                    let id = v.id.clone();
                    a.volumes
                        .push((id, read_volume(&mut q, &v, &on, &numbers, shown)));
                }
                a
            });
        }
        if self.encryption_due(now) && self.ask_encryption(now) {
            return;
        }
        // Last, and only when none of the above is out.
        if self.work_due(now, depth)
            && let Some(out) = self.distrust.take(vec![COUNTERS.into()], self.me)
        {
            self.work_asked = Some(now);
            let distrust = self.distrust.clone();
            self.work.ask(&self.probe, now, vec![out], move |p| {
                let ask = || p.activity();
                distrust.question(p, Whom::Every, "performance counters", ask, |a| {
                    came(a.is_some())
                })
            });
        }
    }

    /// Asks for every volume's BitLocker state, once Windows still lists what is known and each
    /// drive was seen to be awake; whether that was started. A drive that is plugged in after
    /// the look, a moment before the question, is asked with the others: nothing can rule that
    /// out.
    fn ask_encryption(&mut self, now: Duration) -> bool {
        let Some(out) = self.distrust.take(vec![LOOK.into()], self.me) else {
            return false;
        };
        self.encryption_asked = Some((now, self.listed.1.clone()));
        self.encryption_slept = None;
        let distrust = self.distrust.clone();
        let (known, me) = (self.listed.clone(), self.me);
        self.encryption.ask(&self.probe, now, vec![out], move |p| {
            if !same_as_listed(p, &distrust, &known) {
                return Err(Why::Reading);
            }
            let Some(_out) = distrust.take_bitlocker(me) else {
                return Err(Why::Reading);
            };
            let paths = known.0;
            // What isn't told counts as asleep.
            if !paths.iter().all(|d| distrust.awake(p, d) == Some(true)) {
                return Err(Why::AllAsleep);
            }
            let said = |a: &Result<Vec<Encryption>, WmiError>| came(a.is_ok());
            distrust
                .question(p, Whom::Every, "BitLocker", || p.bitlocker(), said)
                .map_err(|e| match e {
                    WmiError::Missing => Why::Missing,
                    WmiError::Denied => Why::Refused,
                    WmiError::Failed(_) => Why::Failed,
                    WmiError::TimedOut => {
                        // On a drive, but which one isn't known.
                        distrust.add(&[BITLOCKER.into()]);
                        Why::TimedOut
                    }
                })
        });
        true
    }

    /// Whether the counters may be read, and it is time to.
    fn work_due(&self, now: Duration, depth: Depth) -> bool {
        depth == Depth::Page
            && self
                .work_asked
                .is_none_or(|t| now.saturating_sub(t) >= WORK_EVERY)
            && self.may_count()
            && self.all_answered()
            && !self.distrust.any_out()
    }

    /// Asks which drives new volumes are on. Any of them may turn out to be on any drive, so
    /// this waits until every drive has answered and none is being asked, and holds them all.
    fn ask_places(&mut self, now: Duration, depth: Depth, numbers: &Numbers) {
        if self.places.waiting.is_some() || !self.all_answered() {
            return;
        }
        let new: Vec<String> = self
            .volumes
            .iter()
            .filter(|(id, v)| v.due(now, depth) && self.distrust.drives_of(id).is_none())
            .filter(|(id, _)| !self.distrust.unsure(id))
            .map(|(id, _)| id.clone())
            .collect();
        if new.is_empty() {
            return;
        }
        let keys: Vec<String> = self.drives.keys().chain(&new).cloned().collect();
        let Some(out) = self.distrust.take(keys.clone(), self.me) else {
            return;
        };
        for id in &new {
            if let Some(v) = self.volumes.get_mut(id) {
                v.asked = Some(now);
            }
        }
        let (distrust, numbers) = (self.distrust.clone(), numbers.clone());
        self.places.ask(&self.probe, now, vec![out], move |p| {
            new.into_iter()
                .map(|id| {
                    let mut q = Asker {
                        probe: p,
                        distrust: &distrust,
                        keys: &keys,
                        trusted: false,
                        removable: false,
                        placing: true,
                        ended: Cell::new(None),
                    };
                    let v = place_volume(&mut q, &id, &numbers);
                    (id, v)
                })
                .collect()
        });
    }

    /// Asks the volumes that are on no drive, each on its own: what is under them isn't known,
    /// so only while no drive failed.
    fn ask_own(&mut self, now: Duration, depth: Depth, numbers: &Numbers) {
        if !self.all_answered() {
            return;
        }
        for (id, v) in &mut self.volumes {
            if !v.due(now, depth) || v.own.waiting.is_some() {
                continue;
            }
            if self.distrust.drives_of(id).is_none_or(|on| !on.is_empty()) {
                continue;
            }
            let keys = vec![id.clone()];
            let Some(out) = self.distrust.take(keys.clone(), self.me) else {
                continue;
            };
            v.asked = Some(now);
            let before = v
                .value
                .clone()
                .unwrap_or_else(|| blank_volume(id, Why::Reading));
            let (distrust, numbers) = (self.distrust.clone(), numbers.clone());
            v.own.ask(&self.probe, now, vec![out], move |p| {
                let mut q = Asker {
                    probe: p,
                    distrust: &distrust,
                    keys: &keys,
                    trusted: false,
                    removable: false,
                    placing: false,
                    ended: Cell::new(None),
                };
                read_volume(&mut q, &before, &BTreeSet::new(), &numbers, depth)
            });
        }
    }

    /// Takes in what came by `deadline`; whether anything did. What is too late failed: its
    /// thread stops before its next question, if it ever wakes.
    fn take(&mut self, now: Duration, deadline: Instant) -> bool {
        let mut came = false;
        if self.work.take(deadline) {
            came = true;
            let work = self.work.value.iter().flatten().flatten();
            for a in work.filter(|a| a.read + a.written > 0.0) {
                for d in self.drives.values_mut() {
                    d.worked |= d
                        .known
                        .as_ref()
                        .is_some_and(|f| f.number.as_ref() == Ok(&a.disk));
                }
            }
        } else if self.work.trouble(now) == Some(Why::TimedOut) {
            self.distrust.add(&[COUNTERS.into()]);
        }
        if self.encryption.take(deadline) {
            came = true;
            if self.encryption.value == Some(Err(Why::AllAsleep)) {
                (self.encryption_asked, self.encryption_slept) = (None, Some(now));
            }
            if self.encryption.value == Some(Err(Why::Reading)) {
                (self.encryption_asked, self.encryption_unlisted) = (None, true);
            }
        } else if self.encryption.trouble(now) == Some(Why::TimedOut)
            && self.distrust.asking_bitlocker()
        {
            self.distrust.add(&[BITLOCKER.into()]);
        }
        if self.places.take(deadline) {
            came = true;
            for (id, v) in self.places.value.take().into_iter().flatten() {
                let placed = self.distrust.drives_of(&id).is_some();
                if let Some(s) = self.volumes.get_mut(&id) {
                    // Its values come next.
                    s.asked = s.asked.filter(|_| !placed);
                    s.value = Some(v);
                }
            }
        } else if self.places.trouble(now) == Some(Why::TimedOut) {
            let all: Vec<String> = self.drives.keys().cloned().collect();
            self.distrust.add(&all);
        }
        for (path, d) in &mut self.drives {
            if d.queue.take(deadline) {
                came = true;
                let Some(a) = d.queue.value.take() else {
                    continue;
                };
                if let Some(f) = a.facts {
                    (d.known, d.depth) = (Some(Arc::new(f)), d.asked_depth);
                    // Its temperature came with them.
                    (d.temperature, d.temperature_asked) = (None, now);
                    for (id, v) in &mut self.volumes {
                        let on = self.distrust.drives_of(id);
                        if on.is_some_and(|on| on.contains(path)) {
                            v.asked = None;
                        }
                    }
                }
                if a.temperature.is_some() {
                    d.temperature = a.temperature;
                }
                for (id, v) in a.volumes {
                    if let Some(s) = self.volumes.get_mut(&id) {
                        s.keep(v);
                    }
                }
            } else if d.queue.trouble(now) == Some(Why::TimedOut) {
                self.distrust.add(&d.keys);
            }
        }
        for (id, v) in &mut self.volumes {
            if v.own.take(deadline) {
                came = true;
                if let Some(got) = v.own.value.take() {
                    v.keep(got);
                }
            } else if v.own.trouble(now) == Some(Why::TimedOut) {
                self.distrust.add(std::slice::from_ref(id));
            }
        }
        came
    }

    /// Drops the drives and volumes that went away and takes in the new ones.
    fn keep_listed(&mut self) {
        let Some((disks, volumes)) = &self.list.value else {
            return;
        };
        let mut listed = self.listed.clone();
        if let Some(disks) = disks {
            listed.0 = disks.iter().map(|d| d.path.clone()).collect();
        }
        if let Some(volumes) = volumes {
            listed.1 = volumes.iter().map(|(id, _)| id.clone()).collect();
        }
        if listed != self.listed {
            for d in self.drives.values_mut() {
                d.recheck = true;
            }
            self.listed = listed;
        }
        if let Some(disks) = disks {
            self.distrust.listed(&self.listed.0, &self.listed.1);
            let new = disks.iter().any(|d| !self.drives.contains_key(&d.path));
            // A drive that came may be one that went, under another path. When none came, the
            // volumes of one that went are left alone: asking them would only find it gone.
            if new {
                self.moved.extend(self.distrust.left_behind(&self.listed.0));
            }
            for id in self.distrust.forget(&mut self.moved, &self.listed.0) {
                if let Some(v) = self.volumes.get_mut(&id) {
                    (v.asked, v.value, v.known) = (None, None, None);
                }
            }
            // One whose drive wasn't there may be on a new one.
            for (id, v) in &mut self.volumes {
                if new && self.distrust.drives_of(id).is_none() {
                    v.asked = None;
                }
            }
            self.drives
                .retain(|path, _| disks.iter().any(|d| d.path == *path));
            for d in disks.iter().take(MAX_DRIVES) {
                self.drives
                    .entry(d.path.clone())
                    .and_modify(|s| s.device = d.clone())
                    .or_insert_with(|| DriveState::new(d.clone()));
            }
        }
        if let Some(volumes) = volumes {
            self.volumes
                .retain(|id, _| volumes.iter().any(|(v, _)| v == id));
            for (id, mounts) in volumes {
                let v = self.volumes.entry(id.clone()).or_default();
                v.mounts.clone_from(mounts);
            }
        }
    }

    fn snapshot(&self, now: Duration, depth: Depth) -> Snapshot {
        let listed = |there: Option<bool>| match (&self.list.value, there) {
            (Some(_), Some(true)) => Ok(()),
            (Some(_), _) => Err(Why::Failed),
            (None, _) => Err(self
                .list
                .trouble(now)
                .unwrap_or_else(|| self.distrust.why_no_lists())),
        };
        let value = self.list.value.as_ref();
        let mut drives: Vec<Drive> = self
            .drives
            .iter()
            .map(|(path, d)| self.drive(path, d, now, depth))
            .collect();
        drives.sort_by_cached_key(|d| (d.facts.number.unwrap_or(u32::MAX), d.device.path.clone()));
        let mut volumes: Vec<Volume> = self
            .volumes
            .iter()
            .filter(|(_, v)| !v.optical())
            .map(|(id, v)| self.volume(id, v, now))
            .collect();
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
        // Letters first, in order; then by where the volume is.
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
        }
    }

    fn drive(&self, path: &str, d: &DriveState, now: Duration, depth: Depth) -> Drive {
        let why = d
            .queue
            .trouble(now)
            .or_else(|| self.distrust.why_not(path, self.me));
        let facts = match &d.known {
            Some(f) if !d.shallow(depth) || why.is_none() => f.clone(),
            // Known from the Summary page, and not asked for the rest any more.
            Some(f) => Arc::new(DriveFacts {
                number: f.number,
                descriptor: f.descriptor.clone(),
                ..DriveFacts::all(why.unwrap_or(Why::Reading))
            }),
            None => Arc::new(DriveFacts::all(why.unwrap_or(Why::Reading))),
        };
        // Values that stopped coming aren't shown as if they were now's.
        let temperature = match (why, &d.temperature) {
            (Some(why), _) if facts.temperature.is_ok() => Err(why),
            (_, Some(t)) => t.clone(),
            (_, None) => facts.temperature.clone(),
        };
        let failed = self.distrust.any_failed().then_some(Why::Stopped);
        let none = failed.or_else(|| self.no_counters(now));
        let activity = match (none, &self.work.value, facts.number) {
            (Some(why), ..) => Err(why),
            (_, Some(None), _) => Err(Why::NotGiven),
            (_, None, _) => Err(Why::Reading),
            (_, Some(Some(a)), _) if a.is_empty() => Err(Why::Reading),
            (_, Some(Some(_)), Err(why)) => Err(why),
            (_, Some(Some(a)), Ok(n)) => {
                a.iter().find(|a| a.disk == n).copied().ok_or(Why::NotGiven)
            }
        };
        Drive {
            device: d.device.clone(),
            facts,
            temperature,
            activity,
        }
    }

    /// Why the volume isn't asked: it or a drive of its failed or is still being asked, or it
    /// may be on one that did.
    fn why_volume(&self, id: &str) -> Option<Why> {
        let known = self.distrust.drives_of(id);
        let doubt = known.is_none() && self.distrust.unsure(id);
        let on = known.unwrap_or_default();
        let own = self.distrust.why_not(id, self.me);
        own.or_else(|| on.iter().find_map(|p| self.distrust.why_not(p, self.me)))
            .or_else(|| {
                let gone = on.iter().any(|p| !self.drives.contains_key(p));
                gone.then_some(Why::Gone)
            })
            .or_else(|| {
                let any = doubt
                    || self.distrust.any_failed()
                    || self.drives.keys().any(|path| !self.may_ask(path));
                (on.is_empty() && any).then_some(if doubt && !self.distrust.any_failed() {
                    Why::MaybeUnplugged
                } else {
                    Why::Unsure
                })
            })
    }

    /// The volume as last read.
    fn volume(&self, id: &str, s: &VolumeState, now: Duration) -> Volume {
        let mut v = s
            .value
            .clone()
            .unwrap_or_else(|| blank_volume(id, Why::Reading));
        v.mounts.clone_from(&s.mounts);
        v.windows = self
            .windows
            .as_ref()
            .is_some_and(|w| v.mounts.iter().any(|m| m.eq_ignore_ascii_case(w)));
        if v.asleep
            && let Some(k) = &s.known
        {
            (v.info, v.space) = (k.info.clone(), k.space);
        }
        if let Some(why) = s.own.trouble(now).or_else(|| self.why_volume(id)) {
            // What went wrong says more than that it isn't asked again.
            fn stop<T>(f: &mut Fact<T>, why: Why) {
                let left_alone =
                    why == Why::Unplugged && matches!(f, Err(Why::Distrusted | Why::Gone));
                if left_alone || matches!(f, Ok(_) | Err(Why::Reading)) {
                    *f = Err(why);
                }
            }
            if v.extents == Err(Why::Reading) {
                v.extents = Err(why);
            }
            stop(&mut v.info, why);
            stop(&mut v.space, why);
            stop(&mut v.dirty, why);
        }
        v.bitlocker = self.encryption_of(&v, now);
        v
    }
}

impl Depth {
    /// The depth to read a drive at that was read at `before` already.
    fn max_of(self, before: Depth, known: bool) -> Depth {
        if known && before == Depth::Page {
            Depth::Page
        } else {
            self
        }
    }
}

impl DriveState {
    fn new(device: DiskDevice) -> DriveState {
        DriveState {
            device,
            queue: Slot::default(),
            keys: Vec::new(),
            asked_depth: Depth::Letters,
            depth: Depth::Letters,
            known: None,
            temperature: None,
            temperature_asked: Duration::ZERO,
            worked: false,
            checked: Duration::ZERO,
            recheck: false,
            media_asked: Duration::ZERO,
        }
    }

    /// Whether less is known of it than `depth` shows.
    fn shallow(&self, depth: Depth) -> bool {
        self.known.is_none() || (depth == Depth::Page && self.depth == Depth::Letters)
    }

    fn temperature_due(&self, now: Duration) -> bool {
        // Only a drive that gave one before is asked again.
        let Some(facts) = self.known.as_ref().filter(|f| f.temperature.is_ok()) else {
            return false;
        };
        let still = facts.seek_penalty == Ok(false);
        let every = if still {
            TEMPERATURE_EVERY
        } else {
            TEMPERATURE_EVERY_SPINNING
        };
        (still || self.worked) && now.saturating_sub(self.temperature_asked) >= every
    }
}

impl Volume {
    /// Its kind of drive, for its icon.
    pub fn kind(&self) -> crate::live::DriveKind {
        if self.device.removable {
            crate::live::DriveKind::Removable
        } else {
            crate::live::DriveKind::Fixed
        }
    }

    /// Its first drive letter: "C:".
    pub fn letter(&self) -> Option<&str> {
        self.mounts
            .iter()
            .filter(|m| is_letter(m))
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
