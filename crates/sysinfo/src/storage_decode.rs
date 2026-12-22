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

/// `N` bytes from `at`; none past the end (or past what an address can hold).
fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    bytes(b, at).map(u16::from_le_bytes)
}

fn i16_at(b: &[u8], at: usize) -> Option<i16> {
    bytes(b, at).map(i16::from_le_bytes)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    bytes(b, at).map(u32::from_le_bytes)
}

/// A 64-bit place or length, which Windows keeps signed: none when negative.
fn u63_at(b: &[u8], at: usize) -> Option<u64> {
    u64::try_from(bytes(b, at).map(i64::from_le_bytes)?).ok()
}

/// A 128-bit counter, held at what 64 bits hold.
fn counter(b: &[u8], at: usize) -> Option<u64> {
    let n = bytes(b, at).map(u128::from_le_bytes)?;
    Some(u64::try_from(n).unwrap_or(u64::MAX))
}

/// A drive's text: printable ASCII only, its ends trimmed; none when nothing is left.
fn text(b: &[u8]) -> Option<String> {
    let s: String = b
        .iter()
        .take_while(|&&c| c != 0)
        .filter(|&&c| (0x20..0x7F).contains(&c))
        .take(crate::board::MAX_TEXT)
        .map(|&c| c as char)
        .collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Text whose characters come in swapped pairs, as ATA has them.
fn swapped(b: &[u8]) -> Option<String> {
    let pairs: Vec<u8> = b
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|p| [p[1], p[0]])
        .collect();
    text(&pairs)
}

pub fn descriptor(b: &[u8]) -> Option<Descriptor> {
    let bus = u32_at(b, 28)?;
    // An offset of 0 means the drive didn't give it; one into the header is no text.
    let at = |field: usize| {
        let o = u32_at(b, field)? as usize;
        (o >= 32).then(|| b.get(o..).and_then(text)).flatten()
    };
    Some(Descriptor {
        bus,
        removable: b[10] != 0,
        vendor: at(12),
        model: at(16),
        firmware: at(20),
        serial: at(24).map(unhex),
    })
}

/// Windows 7 gives an ATA drive's 20-character serial number as 40 hexadecimal digits, its
/// characters in swapped pairs: as text again. Any other serial stays as it is.
fn unhex(s: String) -> String {
    let digits: Option<Vec<u8>> = s.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    digits
        .filter(|d| d.len() == 40)
        .and_then(|d| {
            let b: Vec<u8> = d
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| p[0] << 4 | p[1])
                .collect();
            b.iter()
                .all(|c| (0x20..0x7F).contains(c))
                .then(|| swapped(&b))
                .flatten()
        })
        .unwrap_or(s)
}

/// A yes-or-no property (seek penalty, TRIM).
pub fn flag(b: &[u8]) -> Option<bool> {
    b.get(8).map(|&v| v != 0)
}

pub fn sectors(b: &[u8]) -> Option<Sectors> {
    let s = Sectors {
        logical: u32_at(b, 16)?,
        physical: u32_at(b, 20)?,
    };
    (s.logical > 0 && s.physical > 0).then_some(s)
}

/// The drive's size in bytes (`DISK_GEOMETRY_EX`).
pub fn size(b: &[u8]) -> Option<u64> {
    u63_at(b, 24)
}

/// `STORAGE_DEVICE_NUMBER`'s drive number.
pub fn number(b: &[u8]) -> Option<u32> {
    u32_at(b, 4).filter(|&n| n != u32::MAX)
}

pub fn extents(b: &[u8]) -> Option<Vec<Extent>> {
    let n = u32_at(b, 0)? as usize;
    if n > MAX_EXTENTS {
        return None;
    }
    (0..n)
        .map(|k| {
            let at = 8 + 24 * k;
            Some(Extent {
                disk: u32_at(b, at)?,
                offset: u63_at(b, at + 8)?,
                length: u63_at(b, at + 16)?,
            })
        })
        .collect()
}

/// A GUID's number, from how Windows keeps it (its first three parts little-endian).
fn guid(b: [u8; 16]) -> u128 {
    let mut b = b;
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    u128::from_be_bytes(b)
}

fn guid_text(g: u128) -> String {
    let h = format!("{g:032X}");
    format!(
        "{{{}-{}-{}-{}-{}}}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

pub fn layout(b: &[u8]) -> Option<Layout> {
    let gpt = match u32_at(b, 0)? {
        0 => false,
        1 => true,
        2 => {
            return Some(Layout {
                style: Style::Raw,
                partitions: Vec::new(),
                cut: false,
            });
        }
        _ => return None,
    };
    let count = u32_at(b, 4)? as usize;
    let style = if gpt {
        Style::Gpt(guid_text(guid(bytes(b, 8)?)))
    } else {
        Style::Mbr(u32_at(b, 8)?)
    };
    let mut partitions = Vec::new();
    let mut cut = count > MAX_PARTITIONS;
    for k in 0..count.min(MAX_PARTITIONS) {
        let at = 48 + 144 * k;
        let Some(p) = b.get(at..at + 144) else {
            cut = true;
            break;
        };
        // An MBR has four places, used or not; type 0 is an unused one.
        let kind = if gpt {
            bytes(p, 32)
                .map(guid)
                .filter(|&g| g != 0)
                .map(PartitionKind::Gpt)
        } else {
            Some(p[32]).filter(|&t| t != 0).map(PartitionKind::Mbr)
        };
        if let (Some(kind), Some(offset), Some(length), Some(number)) =
            (kind, u63_at(p, 8), u63_at(p, 16), u32_at(p, 24))
        {
            partitions.push(Partition {
                number,
                offset,
                length,
                kind,
                active: !gpt && p[33] != 0,
            });
        }
    }
    partitions.sort_by_key(|p| p.offset);
    Some(Layout {
        style,
        partitions,
        cut,
    })
}

/// A temperature a working drive can have. 0 is what drives without a sensor give.
fn plausible(t: i16) -> Option<i16> {
    (t != 0 && (-60..=200).contains(&t)).then_some(t)
}

/// Kelvins as the NVMe records have them.
fn kelvin(k: u16) -> Option<i16> {
    i16::try_from(i32::from(k) - 273).ok().and_then(plausible)
}

pub fn temperature(b: &[u8]) -> Option<Temperature> {
    let count = u16_at(b, 12)? as usize;
    let mut sensors = (0..count.min(MAX_SENSORS))
        .map_while(|k| i16_at(b, 24 + 16 * k + 2))
        .map(plausible);
    // The first is the drive as a whole.
    let now = sensors.next()??;
    Some(Temperature {
        now,
        critical: i16_at(b, 8).and_then(plausible),
        warning: i16_at(b, 10).and_then(plausible),
        others: sensors.flatten().collect(),
    })
}

/// The drive's own record in a `STORAGE_PROTOCOL_DATA_DESCRIPTOR`, `want` bytes long.
pub fn protocol(b: &[u8], want: usize) -> Option<&[u8]> {
    // Its place is counted from the protocol data's own start, 8 bytes in, and comes after it.
    let offset = u32_at(b, 8 + 16)? as usize;
    let given = u32_at(b, 8 + 20)? as usize;
    if offset < 40 || given < want {
        return None;
    }
    let start = offset.checked_add(8)?;
    b.get(start..start.checked_add(want)?)
}

/// A record that is all one byte: a drive or bridge that answered without an answer.
fn blank(b: &[u8]) -> bool {
    b.iter().all(|&c| c == b[0]) || b.is_empty()
}

pub fn ata_identity(b: &[u8]) -> Option<AtaIdentity> {
    let b = b.get(..512).filter(|b| !blank(b))?;
    let word = |n: usize| u16_at(b, n * 2).filter(|&w| w != u16::MAX);
    // One bit per generation the drive has; the generation in use as a number.
    let speeds = word(76).map_or(0, |w| w >> 1 & 0b111);
    Some(AtaIdentity {
        model: swapped(&b[54..94]),
        firmware: swapped(&b[46..54]),
        serial: swapped(&b[20..40]),
        speed: word(77)
            .map(|w| (w >> 1 & 0b111) as u8)
            .filter(|s| (1..=3).contains(s)),
        speed_max: (speeds != 0).then(|| (16 - speeds.leading_zeros()) as u8),
        rotation: match word(217) {
            Some(1) => Some(Rotation::None),
            Some(n @ 0x401..=0xFFFE) => Some(Rotation::Rpm(n)),
            _ => None,
        },
        form: match word(168).map_or(0, |w| w & 0xF) {
            1 => Some("5.25 inch"),
            2 => Some("3.5 inch"),
            3 => Some("2.5 inch"),
            4 => Some("1.8 inch"),
            5 => Some("smaller than 1.8 inch"),
            6 => Some("mSATA"),
            7 => Some("M.2"),
            8 => Some("MicroSSD"),
            9 => Some("CFast"),
            _ => None,
        },
    })
}

pub fn nvme_identity(b: &[u8]) -> Option<NvmeIdentity> {
    let b = b.get(..4096).filter(|b| !blank(b))?;
    let v = u32_at(b, 80)?;
    let (major, minor, third) = (v >> 16, v >> 8 & 0xFF, v & 0xFF);
    Some(NvmeIdentity {
        serial: text(&b[4..24]),
        model: text(&b[24..64]),
        firmware: text(&b[64..72]),
        version: (major > 0).then(|| match third {
            0 => format!("{major}.{minor}"),
            t => format!("{major}.{minor}.{t}"),
        }),
        warning: u16_at(b, 266).and_then(kelvin),
        critical: u16_at(b, 268).and_then(kelvin),
    })
}

pub fn nvme_health(b: &[u8]) -> Option<NvmeHealth> {
    let b = b.get(..512).filter(|b| !blank(b))?;
    // Data counts in thousands of 512-byte sectors.
    let data = |at| counter(b, at).map(|n| n.saturating_mul(512_000));
    Some(NvmeHealth {
        warnings: b[0],
        temperature: u16_at(b, 1).and_then(kelvin),
        spare: b[3],
        spare_threshold: b[4],
        used: b[5],
        read: data(32)?,
        written: data(48)?,
        power_cycles: counter(b, 112)?,
        power_on_hours: counter(b, 128)?,
        unsafe_shutdowns: counter(b, 144)?,
        media_errors: counter(b, 160)?,
    })
}

pub fn smart(b: &[u8]) -> Option<Smart> {
    let fails = u32_at(b, 0)? != 0;
    let sound = |d: &&[u8]| !blank(d) && d.iter().fold(0u8, |a, &x| a.wrapping_add(x)) == 0;
    let attributes = b
        .get(4..516)
        .filter(sound)
        .map(|d| {
            // Thirty places of 12 bytes, after a 2-byte revision; id 0 is an unused one.
            d[2..362]
                .as_chunks::<12>()
                .0
                .iter()
                .filter(|a| a[0] != 0)
                .map(|a| Attribute {
                    id: a[0],
                    value: a[3],
                    worst: a[4],
                    raw: u64::from_le_bytes([a[5], a[6], a[7], a[8], a[9], a[10], 0, 0]),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Smart { fails, attributes })
}
