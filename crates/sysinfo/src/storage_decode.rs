//! The storage answers' decoders: Windows' structures and the drives' own records (the ATA
//! identity and SMART data, the NVMe identity and health log), from bytes. Every one is
//! untrusted: a drive's firmware or a USB bridge writes some of them. A structure cut short is
//! `None`; an offset, count or length past the buffer is never followed.

/// The most partitions, extents and temperature sensors kept.
pub const MAX_PARTITIONS: usize = 256;
pub const MAX_EXTENTS: usize = 256;
pub const MAX_SENSORS: usize = 16;

/// What the class driver remembers of a drive (`STORAGE_DEVICE_DESCRIPTOR`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    /// `STORAGE_BUS_TYPE`.
    pub bus: u32,
    pub removable: bool,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
}

/// Bytes per sector: as programs see them, and as the drive stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sectors {
    pub logical: u32,
    pub physical: u32,
}

/// Where a part of a volume is: on which drive, from which byte, how long.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extent {
    pub disk: u32,
    pub offset: u64,
    pub length: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Style {
    /// Its disk signature.
    Mbr(u32),
    /// Its disk id.
    Gpt(String),
    /// No partition table.
    Raw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionKind {
    Mbr(u8),
    /// The partition type's GUID, as a number.
    Gpt(u128),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    pub number: u32,
    pub offset: u64,
    pub length: u64,
    pub kind: PartitionKind,
    /// MBR: the partition the PC starts from.
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub style: Style,
    pub partitions: Vec<Partition>,
    /// The answer ends before the partitions it promises.
    pub cut: bool,
}

/// °C.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Temperature {
    pub now: i16,
    /// The drive's own limits.
    pub warning: Option<i16>,
    pub critical: Option<i16>,
    /// Its other sensors.
    pub others: Vec<i16>,
}

/// What an ATA drive says it is (IDENTIFY DEVICE).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AtaIdentity {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// SATA generations, 1 to 3: the link's now, and the fastest the drive has.
    pub speed: Option<u8>,
    pub speed_max: Option<u8>,
    pub rotation: Option<Rotation>,
    pub form: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    None,
    Rpm(u16),
}

/// What an NVMe controller says it is (Identify Controller).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NvmeIdentity {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
    /// "1.4".
    pub version: Option<String>,
    pub warning: Option<i16>,
    pub critical: Option<i16>,
}

/// The NVMe health log (log page 2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NvmeHealth {
    /// Critical warning bits: 1 spare low, 2 temperature, 4 reliability, 8 read-only, 16 the
    /// backup power failed.
    pub warnings: u8,
    pub temperature: Option<i16>,
    /// %, of the spare blocks; and what it warns below.
    pub spare: u8,
    pub spare_threshold: u8,
    /// % of the rated life used; past 100 when it outlives it.
    pub used: u8,
    /// Bytes.
    pub read: u64,
    pub written: u64,
    pub power_cycles: u64,
    pub power_on_hours: u64,
    pub unsafe_shutdowns: u64,
    pub media_errors: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attribute {
    pub id: u8,
    pub value: u8,
    pub worst: u8,
    /// Its 48-bit raw value, whose meaning is the maker's.
    pub raw: u64,
}

/// `IOCTL_STORAGE_PREDICT_FAILURE`'s answer: the drive's forecast, and an ATA drive's SMART
/// attributes (empty when what came isn't SMART data: its checksum says).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Smart {
    pub fails: bool,
    pub attributes: Vec<Attribute>,
}

pub fn descriptor(_b: &[u8]) -> Option<Descriptor> {
    None
}

/// A yes-or-no property (seek penalty, TRIM).
pub fn flag(_b: &[u8]) -> Option<bool> {
    None
}

pub fn sectors(_b: &[u8]) -> Option<Sectors> {
    None
}

/// The drive's size in bytes (`DISK_GEOMETRY_EX`).
pub fn size(_b: &[u8]) -> Option<u64> {
    None
}

/// `STORAGE_DEVICE_NUMBER`'s drive number.
pub fn number(_b: &[u8]) -> Option<u32> {
    None
}

pub fn extents(_b: &[u8]) -> Option<Vec<Extent>> {
    None
}

pub fn layout(_b: &[u8]) -> Option<Layout> {
    None
}

pub fn temperature(_b: &[u8]) -> Option<Temperature> {
    None
}

/// The drive's own record in a `STORAGE_PROTOCOL_DATA_DESCRIPTOR`, `want` bytes long.
pub fn protocol(_b: &[u8], _want: usize) -> Option<&[u8]> {
    None
}

pub fn ata_identity(_b: &[u8]) -> Option<AtaIdentity> {
    None
}

pub fn nvme_identity(_b: &[u8]) -> Option<NvmeIdentity> {
    None
}

pub fn nvme_health(_b: &[u8]) -> Option<NvmeHealth> {
    None
}

pub fn smart(_b: &[u8]) -> Option<Smart> {
    None
}
