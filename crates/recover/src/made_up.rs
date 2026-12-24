//! Small made-up disks, built in code: what the tests search, and the app's development pictures.
//! Nothing here is read from a real drive.
//!
//! The same files and folders are written as NTFS, FAT32 or exFAT, so that the three readers can be
//! held against each other. Written from the public descriptions of the formats, apart from the
//! readers.

use crate::Packed;
use crate::time::civil;

pub const CLUSTER: usize = 4096;
/// How many clusters a disk has: 4 MB.
pub const CLUSTERS: usize = 1024;
/// The first cluster given to a file; the ones before are the file system's.
pub const FIRST: u64 = 200;
/// The root folder's number.
pub const ROOT: usize = 0;
/// 2026-05-04 03:02:01 UTC as a Windows file time.
pub const CHANGED: u64 = 134_223_373_210_000_000;

const SECTOR: usize = 512;

/// A file or folder.
#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub parent: usize,
    pub folder: bool,
    pub deleted: bool,
    pub content: Vec<u8>,
    /// Where it lies, in this order.
    pub clusters: Vec<u64>,
    pub changed: u64,
    /// NTFS: in the file's own record.
    pub inside: bool,
    /// NTFS: a part of its runs in another record, named by a list.
    pub spread: bool,
    pub packed: Option<Packed>,
}

/// A disk to be.
#[derive(Clone, Debug)]
pub struct Made {
    pub items: Vec<Item>,
    /// Clusters some other file uses now.
    pub used: Vec<u64>,
    /// Content in free clusters that no record tells of.
    pub loose: Vec<(Vec<u64>, Vec<u8>)>,
    next: u64,
}

impl Default for Made {
    fn default() -> Made {
        let root = Item {
            name: ".".into(),
            parent: ROOT,
            folder: true,
            deleted: false,
            content: Vec::new(),
            clusters: Vec::new(),
            changed: CHANGED,
            inside: false,
            spread: false,
            packed: None,
        };
        Made {
            items: vec![root],
            used: Vec::new(),
            loose: Vec::new(),
            next: FIRST,
        }
    }
}

impl Made {
    pub fn folder(&mut self, parent: usize, name: &str, deleted: bool) -> usize {
        let clusters = self.room(1);
        self.items.push(Item {
            name: name.into(),
            parent,
            deleted,
            clusters,
            ..self.items[ROOT].clone()
        });
        self.items.len() - 1
    }

    /// A file in the next free clusters.
    pub fn file(&mut self, parent: usize, name: &str, content: Vec<u8>, deleted: bool) -> usize {
        let clusters = self.room(content.len().div_ceil(CLUSTER));
        self.items.push(Item {
            name: name.into(),
            parent,
            folder: false,
            deleted,
            content,
            clusters,
            ..self.items[ROOT].clone()
        });
        self.items.len() - 1
    }

    /// The Recycle Bin of an account, and in it the file that was at `path`: its number.
    pub fn binned(&mut self, bin: usize, path: &str, content: Vec<u8>, emptied: bool) -> usize {
        let ext = path.rsplit_once('.').map_or("", |p| p.1);
        let code = format!("Q{:05}", self.items.len());
        let record = bin_record(2, path, content.len() as u64, CHANGED);
        let i = self.file(bin, &format!("$I{code}.{ext}"), record, emptied);
        self.items[i].inside = true;
        self.file(bin, &format!("$R{code}.{ext}"), content, emptied)
    }

    fn room(&mut self, n: usize) -> Vec<u64> {
        let first = self.next;
        self.next += n as u64;
        assert!(self.next < CLUSTERS as u64, "the made-up disk is full");
        (first..self.next).collect()
    }

    /// The clusters in use: the file system's own, the live files' and `used`.
    fn in_use(&self, own: u64, folders: bool) -> Vec<bool> {
        let mut map = vec![false; CLUSTERS];
        map[..own as usize].fill(true);
        let live = self.items.iter().filter(|i| !i.deleted);
        // On NTFS (`folders` false) small files and folders lie in their records.
        for i in live.filter(|i| folders || !(i.folder || i.inside)) {
            for c in &i.clusters {
                map[*c as usize] = true;
            }
        }
        for c in &self.used {
            map[*c as usize] = true;
        }
        map
    }

    fn bitmap(&self, own: u64, folders: bool) -> Vec<u8> {
        let mut bits = vec![0u8; CLUSTERS / 8];
        for (c, used) in self.in_use(own, folders).into_iter().enumerate() {
            bits[c / 8] |= u8::from(used) << (c % 8);
        }
        bits
    }

    /// Writes the files' content where it lies; what is used by another now holds something else.
    fn contents(&self, disk: &mut [u8], heap: usize) {
        let files = self.items.iter().filter(|i| !i.folder);
        let files = files.map(|i| (&i.clusters, &i.content));
        for (clusters, content) in files.chain(self.loose.iter().map(|(a, b)| (a, b))) {
            for (part, c) in content.chunks(CLUSTER).zip(clusters) {
                put(disk, heap + *c as usize * CLUSTER, part);
            }
        }
        for c in &self.used {
            disk[heap + *c as usize * CLUSTER..][..CLUSTER].fill(0xA7);
        }
    }

    pub fn ntfs(&self) -> Vec<u8> {
        const RECORDS: usize = 4 * CLUSTER;
        let mut disk = vec![0; CLUSTERS * CLUSTER];
        put(&mut disk, 3, b"NTFS    ");
        put(&mut disk, 11, &(SECTOR as u16).to_le_bytes());
        disk[13] = (CLUSTER / SECTOR) as u8;
        put(
            &mut disk,
            40,
            &((CLUSTERS * CLUSTER / SECTOR) as u64).to_le_bytes(),
        );
        put(&mut disk, 48, &4u64.to_le_bytes());
        // Records of 2^10 bytes.
        disk[64] = (-10i8) as u8;
        put(&mut disk, 510, &[0x55, 0xAA]);
        self.contents(&mut disk, 0);
        let bits = self.bitmap(FIRST, false);
        put(&mut disk, CLUSTER, &bits);

        let first_spread = 24 + self.items.len();
        let mut spread = Vec::new();
        for (n, i) in self.items.iter().enumerate().skip(1) {
            let mut r = Record::new(if i.deleted { 2 } else { 1 }, !i.deleted, i.folder);
            r.standard(i.changed);
            // The root is record 5 in its 5th use; every other parent was in its first.
            let parent = match i.parent {
                ROOT => 5 << 48 | 5,
                p => 1 << 48 | (24 + p as u64),
            };
            r.name(parent, &i.name);
            let flags = match i.packed {
                Some(Packed::Compressed) => 1,
                Some(Packed::Encrypted) => 0x4000,
                None => 0,
            };
            let size = i.content.len() as u64;
            if i.folder {
            } else if i.inside {
                r.here(0x80, &i.content, flags);
            } else if i.spread {
                let (a, b) = i.clusters.split_at(i.clusters.len() / 2);
                let other = first_spread + spread.len();
                let mut list = Vec::new();
                for (start, of) in [(0, 24 + n), (a.len(), other)] {
                    let mut e = [0u8; 32];
                    put(&mut e, 0, &0x80u32.to_le_bytes());
                    put(&mut e, 4, &32u16.to_le_bytes());
                    put(&mut e, 8, &(start as u64).to_le_bytes());
                    put(&mut e, 16, &(1 << 48 | of as u64).to_le_bytes());
                    list.extend(e);
                }
                r.here(0x20, &list, 0);
                r.runs(0, a, size, flags);
                let mut more = Record::new(2, !i.deleted, false);
                put(
                    &mut more.0,
                    32,
                    &(1u64 << 48 | (24 + n as u64)).to_le_bytes(),
                );
                more.runs(a.len() as u64, b, 0, flags);
                spread.push(more);
            } else {
                r.runs(0, &i.clusters, size, flags);
            }
            put(&mut disk, RECORDS + (24 + n) * 1024, &r.done());
        }
        let count = first_spread + spread.len();
        for (n, r) in spread.into_iter().enumerate() {
            put(&mut disk, RECORDS + (first_spread + n) * 1024, &r.done());
        }
        let clusters = count.div_ceil(CLUSTER / 1024) as u64;
        assert!(4 + clusters <= FIRST, "too many files");
        let own = [
            (
                0usize,
                "$MFT",
                (4..4 + clusters).collect(),
                clusters * CLUSTER as u64,
            ),
            (5, ".", Vec::new(), 0),
            (6, "$Bitmap", vec![1], bits.len() as u64),
        ];
        for (no, name, at, size) in own {
            let mut r = Record::new(no.max(1) as u16, true, no == 5);
            r.standard(CHANGED);
            r.name(5 << 48 | 5, name);
            if no != 5 {
                r.runs(0, &at, size, 0);
            }
            put(&mut disk, RECORDS + no * 1024, &r.done());
        }
        disk
    }

    /// The table both FAT32 and exFAT have: each live item's chain.
    fn table(&self, own: &[(u64, u64)]) -> Vec<u32> {
        const LAST: u32 = 0x0FFF_FFFF;
        let mut table = vec![0; CLUSTERS + 2];
        table[..2].fill(LAST);
        for (c, next) in own {
            table[*c as usize + 2] = if *next == 0 { LAST } else { *next as u32 + 2 };
        }
        for i in self.items.iter().filter(|i| !i.deleted) {
            for (n, c) in i.clusters.iter().enumerate() {
                let next = i.clusters.get(n + 1);
                table[*c as usize + 2] = next.map_or(LAST, |c| *c as u32 + 2);
            }
        }
        for c in &self.used {
            table[*c as usize + 2] = LAST;
        }
        table
    }

    /// Each folder's items.
    fn children(&self, of: usize) -> impl Iterator<Item = (usize, &Item)> {
        let all = self.items.iter().enumerate().skip(1);
        all.filter(move |(_, i)| i.parent == of)
    }

    pub fn fat32(&self) -> Vec<u8> {
        const RESERVED: usize = 32;
        const TABLE: usize = 16;
        const HEAP: usize = (RESERVED + 2 * TABLE) * SECTOR;
        let mut disk = vec![0; HEAP + CLUSTERS * CLUSTER];
        put(&mut disk, 0, &[0xEB, 0x58, 0x90]);
        put(&mut disk, 3, b"MSDOS5.0");
        put(&mut disk, 11, &(SECTOR as u16).to_le_bytes());
        disk[13] = (CLUSTER / SECTOR) as u8;
        disk[14] = RESERVED as u8;
        disk[16] = 2;
        let sectors = (disk.len() / SECTOR) as u32;
        put(&mut disk, 32, &sectors.to_le_bytes());
        put(&mut disk, 36, &(TABLE as u32).to_le_bytes());
        put(&mut disk, 44, &2u32.to_le_bytes());
        put(&mut disk, 82, b"FAT32   ");
        put(&mut disk, 510, &[0x55, 0xAA]);
        for (n, e) in self.table(&[(0, 0)]).iter().enumerate() {
            put(&mut disk, RESERVED * SECTOR + 4 * n, &e.to_le_bytes());
            put(
                &mut disk,
                (RESERVED + TABLE) * SECTOR + 4 * n,
                &e.to_le_bytes(),
            );
        }
        self.contents(&mut disk, HEAP);
        for (n, folder) in self.items.iter().enumerate().filter(|(_, i)| i.folder) {
            let mut b = Vec::new();
            let own = folder.clusters.first().copied().unwrap_or(0);
            if n != ROOT {
                let up = self.items[folder.parent].clusters.first();
                b.extend(short(b".          ", 0x10, own + 2, 0, folder.changed));
                b.extend(short(
                    b"..         ",
                    0x10,
                    up.map_or(0, |c| c + 2),
                    0,
                    folder.changed,
                ));
            }
            for (n, i) in self.children(n) {
                b.extend(fat_entries(n, i));
            }
            assert!(b.len() <= CLUSTER, "too many files in {}", folder.name);
            if !self.used.contains(&own) {
                put(&mut disk, HEAP + own as usize * CLUSTER, &b);
            }
        }
        disk
    }

    pub fn exfat(&self) -> Vec<u8> {
        const TABLE: usize = 24;
        const SIZE: usize = 16;
        const HEAP: usize = (TABLE + SIZE) * SECTOR;
        let mut disk = vec![0; HEAP + CLUSTERS * CLUSTER];
        put(&mut disk, 3, b"EXFAT   ");
        let sectors = (disk.len() / SECTOR) as u64;
        put(&mut disk, 72, &sectors.to_le_bytes());
        for (at, v) in [
            (80, TABLE),
            (84, SIZE),
            (88, TABLE + SIZE),
            (92, CLUSTERS),
            (96, 3),
        ] {
            put(&mut disk, at, &(v as u32).to_le_bytes());
        }
        // Sectors of 2^9 bytes, clusters of 2^3 sectors, one table.
        put(&mut disk, 108, &[9, 3, 1]);
        put(&mut disk, 510, &[0x55, 0xAA]);
        // The bitmap in cluster 0, the root in cluster 1.
        let mut table = self.table(&[(0, 0), (1, 0)]);
        for i in self.items.iter().filter(|i| one_stretch(i)) {
            // Those have no chain.
            for c in &i.clusters {
                if !self.used.contains(c) {
                    table[*c as usize + 2] = 0;
                }
            }
        }
        // Deleting a file leaves its chain.
        for i in self.items.iter().filter(|i| i.deleted && !one_stretch(i)) {
            for (n, c) in i.clusters.iter().enumerate() {
                let next = i.clusters.get(n + 1).map_or(u32::MAX, |c| *c as u32 + 2);
                table[*c as usize + 2] = next;
            }
        }
        for (n, e) in table.iter().enumerate() {
            put(&mut disk, TABLE * SECTOR + 4 * n, &e.to_le_bytes());
        }
        self.contents(&mut disk, HEAP);
        let bits = self.bitmap(2, true);
        put(&mut disk, HEAP, &bits);
        for (n, folder) in self.items.iter().enumerate().filter(|(_, i)| i.folder) {
            let mut b = Vec::new();
            if n == ROOT {
                let mut e = [0u8; 32];
                e[0] = 0x81;
                put(&mut e, 20, &2u32.to_le_bytes());
                put(&mut e, 24, &(bits.len() as u64).to_le_bytes());
                b.extend(e);
            }
            for (_, i) in self.children(n) {
                b.extend(exfat_set(i));
            }
            assert!(b.len() <= CLUSTER, "too many files in {}", folder.name);
            let at = folder.clusters.first().copied().unwrap_or(1);
            if !self.used.contains(&at) {
                put(&mut disk, HEAP + at as usize * CLUSTER, &b);
            }
        }
        disk
    }
}

fn put(disk: &mut [u8], at: usize, b: &[u8]) {
    disk[at..at + b.len()].copy_from_slice(b);
}

fn one_stretch(i: &Item) -> bool {
    i.clusters.windows(2).all(|w| w[0] + 1 == w[1])
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The Recycle Bin's `$I` record, in its first form (Windows 7 and 8.1) or its second (10 and 11).
pub fn bin_record(form: u64, path: &str, size: u64, deleted: u64) -> Vec<u8> {
    let mut b = Vec::new();
    for v in [form, size, deleted] {
        b.extend(v.to_le_bytes());
    }
    let mut name = utf16(path);
    name.extend([0, 0]);
    if form == 1 {
        name.resize(520, 0);
    } else {
        b.extend((name.len() as u32 / 2).to_le_bytes());
    }
    b.extend(name);
    b
}

/// An NTFS record of 1 KB.
struct Record(Vec<u8>);

impl Record {
    fn new(use_no: u16, live: bool, folder: bool) -> Record {
        let mut b = vec![0; 56];
        put(&mut b, 0, b"FILE");
        put(&mut b, 4, &48u16.to_le_bytes());
        put(&mut b, 6, &3u16.to_le_bytes());
        put(&mut b, 16, &use_no.to_le_bytes());
        put(&mut b, 20, &56u16.to_le_bytes());
        b[22] = u8::from(live) | u8::from(folder) << 1;
        Record(b)
    }

    fn attribute(&mut self, kind: u32, resident: bool, flags: u16, rest: &[u8]) {
        let len = (16 + rest.len()).next_multiple_of(8);
        let mut a = vec![0; len];
        put(&mut a, 0, &kind.to_le_bytes());
        put(&mut a, 4, &(len as u32).to_le_bytes());
        a[8] = u8::from(!resident);
        put(&mut a, 12, &flags.to_le_bytes());
        put(&mut a, 16, rest);
        self.0.extend(a);
    }

    fn here(&mut self, kind: u32, content: &[u8], flags: u16) {
        let mut rest = (content.len() as u32).to_le_bytes().to_vec();
        rest.extend([24, 0, 0, 0]);
        rest.extend(content);
        self.attribute(kind, true, flags, &rest);
    }

    fn standard(&mut self, changed: u64) {
        let mut b = [0; 48];
        for at in [0, 8, 16, 24] {
            put(&mut b, at, &changed.to_le_bytes());
        }
        self.here(0x10, &b, 0);
    }

    fn name(&mut self, parent: u64, name: &str) {
        let name = utf16(name);
        let mut b = vec![0; 66];
        put(&mut b, 0, &parent.to_le_bytes());
        b[64] = (name.len() / 2) as u8;
        b[65] = 1;
        b.extend(name);
        self.here(0x30, &b, 0);
    }

    fn runs(&mut self, start: u64, clusters: &[u64], size: u64, flags: u16) {
        let mut b = Vec::new();
        for v in [
            start,
            start + clusters.len() as u64 - u64::from(!clusters.is_empty()),
        ] {
            b.extend(v.to_le_bytes());
        }
        b.extend([64, 0, 0, 0, 0, 0, 0, 0]);
        let room = (clusters.len() * CLUSTER) as u64;
        for v in [room, size, size] {
            b.extend(v.to_le_bytes());
        }
        let mut last = 0i64;
        for run in clusters.chunk_by(|a, b| a + 1 == *b) {
            // Two bytes for each number.
            b.push(0x22);
            b.extend((run.len() as u16).to_le_bytes());
            b.extend(((run[0] as i64 - last) as i16).to_le_bytes());
            last = run[0] as i64;
        }
        b.push(0);
        self.attribute(0x80, false, flags, &b);
    }

    fn done(mut self) -> Vec<u8> {
        self.0.extend([0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0]);
        assert!(self.0.len() <= 1024, "too much for a record");
        let used = self.0.len() as u32;
        put(&mut self.0, 24, &used.to_le_bytes());
        self.0.resize(1024, 0);
        // The fixups: the number at each sector's end, what was there at the record's start.
        put(&mut self.0, 48, &7u16.to_le_bytes());
        for (n, end) in [510, 1022].into_iter().enumerate() {
            self.0.copy_within(end..end + 2, 50 + 2 * n);
            put(&mut self.0, end, &7u16.to_le_bytes());
        }
        self.0
    }
}

/// A live file's record.
pub fn a_record() -> Vec<u8> {
    let mut r = Record::new(1, true, false);
    r.standard(CHANGED);
    r.name(5 << 48 | 5, "Boat.txt");
    r.here(0x80, b"A boat.", 0);
    r.done()
}

/// FAT's date and time of a Windows file time.
fn dos(t: u64) -> (u16, u16) {
    let secs = (t / 10_000_000) as i64 - 11_644_473_600;
    let ((y, m, d), s) = (civil(secs.div_euclid(86_400)), secs.rem_euclid(86_400));
    let date = (y - 1980) << 9 | m << 5 | d;
    let time = (s / 3600) << 11 | (s / 60 % 60) << 5 | (s % 60 / 2);
    (date as u16, time as u16)
}

fn short(name: &[u8; 11], attributes: u8, cluster: u64, size: u32, changed: u64) -> [u8; 32] {
    let mut e = [0; 32];
    e[..11].copy_from_slice(name);
    e[11] = attributes;
    let (date, time) = dos(changed);
    for (at, v) in [
        (14, time),
        (16, date),
        (20, (cluster >> 16) as u16),
        (22, time),
        (24, date),
        (26, cluster as u16),
    ] {
        put(&mut e, at, &v.to_le_bytes());
    }
    put(&mut e, 28, &size.to_le_bytes());
    e
}

fn fat_entries(n: usize, i: &Item) -> Vec<u8> {
    let (base, ext) = i.name.rsplit_once('.').unwrap_or((&i.name, ""));
    let plain = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    };
    let is_short = base.len() <= 8 && ext.len() <= 3 && plain(base) && plain(ext);
    let mut name = [b' '; 11];
    if is_short {
        name[..base.len()].copy_from_slice(base.as_bytes());
        name[8..8 + ext.len()].copy_from_slice(ext.as_bytes());
    } else {
        let first = i.name.bytes().next().filter(u8::is_ascii_alphanumeric);
        name[0] = first.map_or(b'_', |b| b.to_ascii_uppercase());
        name[1..8].copy_from_slice(format!("{n:07}").as_bytes());
        for (at, b) in ext
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .take(3)
            .enumerate()
        {
            name[8 + at] = b.to_ascii_uppercase();
        }
    }
    let mut all = Vec::new();
    if !is_short {
        let check = name
            .iter()
            .fold(0u8, |s, b| s.rotate_right(1).wrapping_add(*b));
        let mut units = utf16(&i.name);
        let parts = units.len().div_ceil(26);
        if units.len() % 26 != 0 {
            units.extend([0, 0]);
            units.resize(parts * 26, 0xFF);
        }
        for (k, u) in units.chunks(26).enumerate().rev() {
            let mut e = [0; 32];
            e[0] = (k as u8 + 1) | if k + 1 == parts { 0x40 } else { 0 };
            (e[11], e[13]) = (0x0F, check);
            for (at, part) in [(1, &u[..10]), (14, &u[10..22]), (28, &u[22..])] {
                put(&mut e, at, part);
            }
            all.push(e);
        }
    }
    let cluster = i.clusters.first().map_or(0, |c| c + 2);
    let attributes = if i.folder { 0x10 } else { 0x20 };
    all.push(short(
        &name,
        attributes,
        cluster,
        i.content.len() as u32,
        i.changed,
    ));
    if i.deleted {
        for e in &mut all {
            e[0] = 0xE5;
        }
    }
    all.concat()
}

fn exfat_set(i: &Item) -> Vec<u8> {
    let name = utf16(&i.name);
    let names = name.len().div_ceil(30);
    let mut all = vec![[0u8; 32]; 2 + names];
    let (date, time) = dos(i.changed);
    let stamp = u32::from(date) << 16 | u32::from(time);
    let size = if i.folder { CLUSTER } else { i.content.len() } as u64;
    let e = &mut all[0];
    (e[0], e[1], e[4]) = (0x85, 1 + names as u8, if i.folder { 0x10 } else { 0x20 });
    put(e, 8, &stamp.to_le_bytes());
    put(e, 12, &stamp.to_le_bytes());
    // Both in universal time.
    (e[22], e[23]) = (0x80, 0x80);
    let d = &mut all[1];
    (d[0], d[1], d[3]) = (
        0xC0,
        if one_stretch(i) { 3 } else { 1 },
        (name.len() / 2) as u8,
    );
    put(d, 8, &size.to_le_bytes());
    put(
        d,
        20,
        &i.clusters
            .first()
            .map_or(0, |c| *c as u32 + 2)
            .to_le_bytes(),
    );
    put(d, 24, &size.to_le_bytes());
    for (e, part) in all[2..].iter_mut().zip(name.chunks(30)) {
        e[0] = 0xC1;
        put(e, 2, part);
    }
    let mut b = all.concat();
    let sum = b.iter().enumerate().filter(|(n, _)| !(2..4).contains(n));
    let sum = sum.fold(0u16, |s, (_, b)| {
        s.rotate_right(1).wrapping_add(u16::from(*b))
    });
    put(&mut b, 2, &sum.to_le_bytes());
    if i.deleted {
        for e in b.chunks_mut(32) {
            e[0] &= 0x7F;
        }
    }
    b
}

/// Small files of known kinds, each sound from its start to its end.
pub mod files {
    use crate::kinds::crc32;

    /// One of each kind the deep scan knows, by a name with its ending.
    pub fn all() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("a.jpg", jpeg(9000)),
            ("a.png", png(40, 30)),
            ("a.gif", gif()),
            ("a.bmp", bmp(20, 10)),
            ("a.webp", riff(b"WEBP", 3000)),
            ("a.pdf", pdf()),
            ("a.zip", zip(&["boat.txt", "lamp.txt"])),
            ("a.docx", zip(&["[Content_Types].xml", "word/document.xml"])),
            ("a.7z", seven_zip()),
            ("a.mp4", mp4(5000)),
            ("a.wav", riff(b"WAVE", 7000)),
            ("a.avi", riff(b"AVI ", 7000)),
        ]
    }

    /// Bytes without a pattern, the same for the same `n`.
    pub fn noise(n: usize) -> Vec<u8> {
        let mut x = 0x9E37_79B9u32;
        let next = move || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        };
        std::iter::repeat_with(next).take(n).collect()
    }

    /// A JPEG's parts with `n` bytes of picture data (which show no picture).
    pub fn jpeg(n: usize) -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8];
        b.extend([0xFF, 0xE0, 0, 16]);
        b.extend(*b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        b.extend([0xFF, 0xDB, 0, 67]);
        b.extend([1; 65]);
        b.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
        for (i, v) in noise(n).into_iter().enumerate() {
            b.push(v);
            if v == 0xFF {
                b.push(0);
            }
            if i % 1000 == 999 {
                b.extend([0xFF, 0xD0 + (i / 1000 % 8) as u8]);
            }
        }
        b.extend([0xFF, 0xD9]);
        b
    }

    /// A picture that shows: a red boat on water under a light sky.
    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut rows = Vec::new();
        for y in 0..h {
            rows.push(0);
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let hull = (0.55..0.70).contains(&fy) && (fx - 0.5).abs() < 0.32 - (fy - 0.55);
                let sail = (0.15..0.52).contains(&fy) && fx > 0.48 && fx - 0.48 < (fy - 0.15) * 0.7;
                rows.extend(if hull {
                    [178, 58, 51]
                } else if sail {
                    [250, 250, 245]
                } else if fy > 0.64 {
                    [40, 96, 150 + (fy * 40.0) as u8]
                } else {
                    [150 + (fy * 90.0) as u8, 200, 235]
                });
            }
        }
        // Zlib without packing: stored blocks and a checksum.
        let mut data = vec![0x78, 0x01];
        let blocks = rows.chunks(65_535).count();
        for (i, part) in rows.chunks(65_535).enumerate() {
            data.push(u8::from(i + 1 == blocks));
            data.extend((part.len() as u16).to_le_bytes());
            data.extend((!(part.len() as u16)).to_le_bytes());
            data.extend(part);
        }
        let (mut a, mut s) = (1u32, 0u32);
        for v in &rows {
            a = (a + u32::from(*v)) % 65_521;
            s = (s + a) % 65_521;
        }
        data.extend((s << 16 | a).to_be_bytes());
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut head = [w.to_be_bytes(), h.to_be_bytes()].concat();
        head.extend([8, 2, 0, 0, 0]);
        for (name, content) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
            b.extend((content.len() as u32).to_be_bytes());
            let from = b.len();
            b.extend(name);
            b.extend(content);
            let crc = crc32(&b[from..]);
            b.extend(crc.to_be_bytes());
        }
        b
    }

    fn gif() -> Vec<u8> {
        let mut b = b"GIF89a\x02\0\x02\0\x80\0\0\0\0\0\xFF\xFF\xFF".to_vec();
        b.extend(*b"\x21\xF9\x04\0\0\0\0\0");
        b.extend(*b"\x2C\0\0\0\0\x02\0\x02\0\0\x02\x03\x44\x02\x05\0\x3B");
        b
    }

    fn bmp(w: u32, h: u32) -> Vec<u8> {
        let row = (w * 3).next_multiple_of(4);
        let size = 54 + row * h;
        let mut b = b"BM".to_vec();
        for v in [size, 0, 54, 40, w, h, 24 << 16 | 1, 0, row * h, 0, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        b.resize(size as usize, 0x80);
        b
    }

    fn riff(kind: &[u8; 4], n: usize) -> Vec<u8> {
        let mut b = b"RIFF".to_vec();
        b.extend((n as u32 + 4).to_le_bytes());
        b.extend(kind);
        b.extend(noise(n));
        b
    }

    /// Saved twice: the first end mark isn't the last.
    pub fn pdf() -> Vec<u8> {
        let mut b = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
        b.extend(*b"xref\n0 1\ntrailer\n<< >>\nstartxref\n45\n%%EOF\n");
        b.extend(*b"2 0 obj\n<< >>\nendobj\nxref\n0 1\nstartxref\n90\n%%EOF");
        b
    }

    fn zip(names: &[&str]) -> Vec<u8> {
        let (mut b, mut list) = (Vec::new(), Vec::new());
        for name in names {
            let content = noise(300);
            let mut both = 20u16.to_le_bytes().to_vec();
            both.extend([0; 8]);
            both.extend(crc32(&content).to_le_bytes());
            both.extend([(content.len() as u32).to_le_bytes(); 2].concat());
            both.extend((name.len() as u16).to_le_bytes());
            both.extend([0, 0]);
            list.extend(*b"PK\x01\x02\x14\0");
            list.extend(&both);
            list.extend([0; 10]);
            list.extend((b.len() as u32).to_le_bytes());
            list.extend(name.as_bytes());
            b.extend(*b"PK\x03\x04");
            b.extend(&both);
            b.extend(name.as_bytes());
            b.extend(content);
        }
        let from = b.len() as u32;
        b.extend(&list);
        b.extend(*b"PK\x05\x06\0\0\0\0");
        b.extend([(names.len() as u16).to_le_bytes(); 2].concat());
        b.extend((list.len() as u32).to_le_bytes());
        b.extend(from.to_le_bytes());
        b.extend([0, 0]);
        b
    }

    fn seven_zip() -> Vec<u8> {
        let mut rest = 500u64.to_le_bytes().to_vec();
        rest.extend(40u64.to_le_bytes());
        rest.extend([0; 4]);
        let mut b = b"7z\xBC\xAF\x27\x1C\0\x04".to_vec();
        b.extend(crc32(&rest).to_le_bytes());
        b.extend(rest);
        b.extend(noise(540));
        b
    }

    pub fn mp4(n: usize) -> Vec<u8> {
        let mut b = Vec::new();
        for (name, content) in [
            (b"ftyp", b"isom\0\0\x02\0isomiso2".to_vec()),
            (b"moov", noise(200)),
            (b"mdat", noise(n)),
        ] {
            b.extend((content.len() as u32 + 8).to_be_bytes());
            b.extend(name);
            b.extend(content);
        }
        b
    }
}
