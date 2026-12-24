//! Drives that don't exist. The page shows them until the app has its helper for jobs that need an
//! administrator, and the tests read them: each answers as Windows does, in the same bytes, in parts,
//! and from a little before the place asked for.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::raw::Extent;
use crate::{Answer, Bitmap, Drive, Kind, Seen, Volume};

/// Clusters in a megabyte, at 4 KB each.
const MB: u64 = 256;
const GB: u64 = 1024 * MB;

/// A made-up drive's content.
#[derive(Clone, Debug)]
pub struct Disk {
    bitmap: Bitmap,
    cluster: u64,
    /// NTFS' zone for its file table; none on another file system.
    zone: Option<Range<u64>>,
    files: Vec<(Seen, Vec<Extent>)>,
    /// How many bytes of the bitmap, and how many extents, an answer holds.
    parts: (usize, usize),
}

impl Disk {
    pub fn new(clusters: u64) -> Disk {
        Disk {
            bitmap: Bitmap::free(clusters),
            cluster: 4096,
            zone: Some(0..0),
            files: Vec::new(),
            parts: (1 << 20, 512),
        }
    }

    /// Answers hold no more than this many bytes of the bitmap and this many extents.
    pub fn parts(mut self, bytes: usize, extents: usize) -> Disk {
        self.parts = (bytes, extents);
        self
    }

    pub fn zone(mut self, zone: Option<Range<u64>>) -> Disk {
        self.zone = zone;
        self
    }

    /// A file at `path` whose extents are `(lcn, length)`, one after the other; an LCN of none is a
    /// hole.
    pub fn file(mut self, path: &str, extents: &[(Option<u64>, u64)]) -> Disk {
        self.add(path, extents);
        self
    }

    fn add(&mut self, path: &str, extents: &[(Option<u64>, u64)]) {
        let mut vcn = 0;
        let mut all = Vec::new();
        for &(lcn, len) in extents {
            all.push(Extent { vcn, lcn, len });
            vcn += len;
            if let Some(l) = lcn {
                self.bitmap.take(l..l + len);
            }
        }
        let seen = Seen {
            path: path.into(),
            id: Some(self.files.len() as u128),
            size: vcn * self.cluster,
        };
        self.files.push((seen, all));
    }

    /// Clusters in use that belong to no file anybody may read.
    pub fn taken(mut self, at: Range<u64>) -> Disk {
        self.bitmap.take(at);
        self
    }

    fn size(&self) -> (u64, u64) {
        let all = self.bitmap.clusters();
        let used = self.bitmap.used(0..all);
        (all * self.cluster, (all - used) * self.cluster)
    }
}

fn put(out: &mut Vec<u8>, n: i64) {
    out.extend(n.to_le_bytes());
}

impl Volume for Disk {
    fn bitmap(&self, from: u64) -> Result<Answer, u32> {
        let clusters = self.bitmap.clusters();
        // Rounded down further than to a byte, as Windows may.
        let start = from.min(clusters) / 64 * 64;
        // A part always gets past the place asked for.
        let most = self.parts.0.max(16) as u64;
        let bytes = (clusters - start).div_ceil(8);
        let mut out = Vec::new();
        put(&mut out, start as i64);
        put(&mut out, (clusters - start) as i64);
        out.extend(self.bitmap.bytes(start, most as usize));
        Ok(if bytes > most {
            Answer::More(out)
        } else {
            Answer::Whole(out)
        })
    }

    fn ntfs(&self) -> Result<Option<Vec<u8>>, u32> {
        let Some(zone) = &self.zone else {
            return Ok(None);
        };
        let mut out = vec![0; 96];
        let mut set = |at: usize, n: u64| out[at..at + 8].copy_from_slice(&n.to_le_bytes());
        set(16, self.bitmap.clusters());
        set(80, zone.start);
        set(88, zone.end);
        Ok(Some(out))
    }

    fn cluster(&self) -> u64 {
        self.cluster
    }

    fn files(&self, each: &mut dyn FnMut(Seen) -> bool) -> Result<(), u32> {
        for (seen, _) in &self.files {
            if !each(seen.clone()) {
                break;
            }
        }
        Ok(())
    }

    fn extents(&self, file: &Seen, from: u64) -> Result<Option<Answer>, u32> {
        // ERROR_FILE_NOT_FOUND.
        let (_, all) = self.files.iter().find(|f| f.0.id == file.id).ok_or(2_u32)?;
        // From the start of the extent that holds the place asked for.
        let Some(first) = all.iter().position(|e| e.vcn + e.len > from) else {
            return Ok(None);
        };
        // The one asked for may be known already; the next one is new.
        let n = (all.len() - first).min(self.parts.1.max(2));
        let mut out = Vec::new();
        out.extend((n as u32).to_le_bytes());
        out.extend([0; 4]);
        put(&mut out, all[first].vcn as i64);
        for e in &all[first..first + n] {
            put(&mut out, (e.vcn + e.len) as i64);
            put(&mut out, e.lcn.map_or(-1, |l| l as i64));
        }
        Ok(Some(if first + n < all.len() {
            Answer::More(out)
        } else {
            Answer::Whole(out)
        }))
    }
}

/// The same numbers each time (SplitMix64): a picture taken twice is the same picture.
pub(crate) struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n.max(1)
    }

    pub fn from(&mut self, r: Range<u64>) -> u64 {
        r.start + self.below(r.end - r.start)
    }
}

/// A made-up drive, and what is on it when its files are looked at.
pub struct MadeUp {
    pub drive: Drive,
    pub disk: Arc<Disk>,
}

/// Files that lie in pieces: path, size in MB, pieces.
type Broken = (&'static str, u64, u64);

const DATA: [Broken; 24] = [
    (r"\Videos\Summer by the lake.mp4", 6_810, 214),
    (r"\Videos\School play.mkv", 4_420, 96),
    (r"\Videos\Garden, time lapse.mp4", 9_730, 388),
    (r"\Virtual machines\Test PC.vhdx", 38_400, 1_207),
    (r"\Games\Paper Harbour\world.pak", 21_300, 640),
    (r"\Games\Paper Harbour\sounds.pak", 3_150, 41),
    (r"\Games\Tin Rocket\levels.dat", 7_900, 175),
    (r"\Mail\Archive.pst", 5_240, 932),
    (r"\Mail\Outbox.pst", 310, 58),
    (r"\Music\Kitchen recordings.wav", 1_480, 22),
    (r"\Music\Choir, evening.flac", 412, 7),
    (r"\Photos\Catalogue.db", 890, 316),
    (r"\Photos\2024\Harbour panorama.tif", 640, 12),
    (r"\Photos\2025\Lighthouse.raw", 96, 3),
    (r"\Documents\House plans.pdf", 84, 5),
    (r"\Documents\Accounts.xlsx", 12, 4),
    (r"\Documents\Family history.docx", 38, 9),
    (r"\Downloads\Map of the coast.zip", 2_260, 64),
    (r"\Downloads\Fonts.7z", 540, 15),
    (r"\Projects\Weather station\log.csv", 1_130, 471),
    (r"\Projects\Weather station\model.step", 74, 2),
    (r"\Backups\Phone, June.tar", 17_600, 283),
    (r"\Backups\Phone, May.tar", 16_900, 34),
    (r"\pagefile.sys", 4_096, 3),
];

const BACKUP: [Broken; 6] = [
    (r"\Images\Office PC, full.img", 148_000, 611),
    (r"\Images\Office PC, week 48.img", 26_400, 87),
    (r"\Images\Office PC, week 49.img", 31_800, 102),
    (r"\Letters\Letters.zip", 420, 6),
    (r"\Letters\Index.db", 65, 19),
    (r"\Scans\Recipes.pdf", 210, 2),
];

/// The made-up PC's drives. The first call makes them, which takes a moment.
pub fn drives() -> &'static [MadeUp] {
    static ALL: OnceLock<Vec<MadeUp>> = OnceLock::new();
    ALL.get_or_init(make)
}

fn make() -> Vec<MadeUp> {
    let data = fill(931 * GB, 7, 2_400, &DATA, 100);
    let backup = fill(465 * GB, 11, 700, &BACKUP, 8);
    let tidy = fill(232 * GB, 5, 500, &[], 60);
    let marked = fill(298 * GB, 3, 600, &DATA[..6], 90);
    vec![
        MadeUp::new(
            "C:",
            "Windows",
            Kind::Ssd,
            "NTFS",
            fill(476 * GB, 2, 900, &[], 120),
        ),
        MadeUp::new("D:", "Data", Kind::HardDisk, "NTFS", data),
        MadeUp::new("E:", "Backup", Kind::HardDisk, "NTFS", backup),
        MadeUp::new("F:", "Music", Kind::HardDisk, "NTFS", tidy),
        MadeUp::new("G:", "Old PC", Kind::HardDisk, "NTFS", marked).marked(),
        MadeUp::new(
            "H:",
            "Stick",
            Kind::Unknown,
            "FAT32",
            fill(29 * GB, 4, 60, &[], 90),
        ),
    ]
}

impl MadeUp {
    fn new(name: &str, label: &str, kind: Kind, file_system: &str, disk: Disk) -> MadeUp {
        let (size, free) = disk.size();
        let disk = if file_system == "NTFS" {
            disk
        } else {
            disk.zone(None)
        };
        MadeUp {
            drive: Drive {
                name: name.into(),
                label: label.into(),
                kind,
                file_system: file_system.into(),
                size,
                free,
                writable: true,
                dirty: Some(false),
                encrypting: Some(false),
            },
            disk: Arc::new(disk),
        }
    }

    fn marked(mut self) -> MadeUp {
        self.drive.dirty = Some(true);
        self
    }
}

/// A drive of `clusters` with a file table, `whole` files in one piece and the `broken` ones in
/// theirs, `gap` (of 1000) of the space between two of them left free now and then, and a free end.
fn fill(clusters: u64, seed: u64, whole: u64, broken: &[Broken], gap: u64) -> Disk {
    let mut dice = Dice(seed);
    let table = clusters / 16..clusters / 16 + 420 * MB;
    let zone = table.end..table.end + clusters / 40;
    let mut disk = Disk::new(clusters).zone(Some(zone.clone()));
    let mut at = 2 * MB;
    disk.add(r"\$Boot", &[(Some(0), 2)]);
    // Pieces in the order they are put on the drive; a file's own stay in their order.
    let mut waiting: Vec<(usize, u64)> = Vec::new();
    for (i, &(_, mb, pieces)) in broken.iter().enumerate() {
        let each = (mb * MB / pieces).max(1);
        waiting.extend((0..pieces).map(|_| (i, each)));
    }
    let of_broken = waiting.len() as u64;
    for i in (1..waiting.len()).rev() {
        waiting.swap(i, dice.below(i as u64 + 1) as usize);
    }
    let sizes: u64 = waiting.iter().map(|w| w.1).sum();
    // What is left for the whole files once a part of the drive stays free.
    let used = clusters - clusters / 1000 * gap.min(120) * 4;
    let average = (used.saturating_sub(sizes + 420 * MB) / whole.max(1)).max(8);
    let mut lies: Vec<Vec<(Option<u64>, u64)>> = vec![Vec::new(); broken.len()];
    let mut files = 0;
    let place = |len: u64, at: &mut u64| -> Option<u64> {
        // Around the file table and its zone.
        if *at < zone.end && *at + len > table.start {
            *at = zone.end;
        }
        let start = *at;
        *at += len;
        (*at <= clusters).then_some(start)
    };
    let mut left = whole + of_broken;
    while left > 0 {
        left -= 1;
        // Broken pieces lie together in places, as they do on a drive that was nearly full once.
        let crowded = (at / (clusters / 23)).is_multiple_of(3);
        let next = if dice.below(100) < if crowded { 88 } else { 30 } {
            waiting.pop()
        } else {
            None
        };
        if let Some((i, len)) = next {
            if let Some(start) = place(len, &mut at) {
                lies[i].push((Some(start), len));
            }
            // A little of something else after each, or two pieces would be one.
            at += dice.from(1..24);
        } else if files < whole {
            files += 1;
            let len = dice.from(average / 4..average * 7 / 4 + 1);
            if let Some(start) = place(len, &mut at) {
                disk.add(&format!(r"\Files\{files:05}.dat"), &[(Some(start), len)]);
            }
        } else {
            left += 1;
            if waiting.is_empty() {
                break;
            }
        }
        if dice.below(1000) < gap * 3 {
            at += dice.from(average / 8..average + 1);
        }
    }
    for (i, &(path, ..)) in broken.iter().enumerate() {
        disk.add(path, &lies[i]);
    }
    disk.add(r"\$MFT", &[(Some(table.start), table.end - table.start)]);
    disk
}
