//! FAT32: deleting a file overwrites the first byte of its folder entry (and of the entries with its
//! long name) with `0xE5` and frees its chain in the table. The entry keeps the first cluster and the
//! size; that the other clusters follow the first one is an assumption.

use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek};

use crate::bytes;
use crate::disk::{Disk, Place};
use crate::finish::{Raw, Raws};
use crate::map::{Account, Space};
use crate::recycle;
use crate::time::When;
use crate::tree::{Folder, Link};
use crate::{Step, Watch};

/// A folder may have 65,536 entries of 32 bytes, by Microsoft's specification.
pub const LARGEST_FOLDER: u64 = 2 << 20;
const ENTRY: usize = 32;
const GONE: u8 = 0xE5;
/// The most folders gone through.
const MOST_FOLDERS: usize = 1_000_000;

pub struct Volume {
    cluster: u64,
    total: u64,
    table: u64,
    heap: u64,
    root: u64,
}

impl Volume {
    pub fn of(boot: &[u8; 512], disk: u64) -> Option<Volume> {
        let word = |at| bytes::u16(boot, at).map(u64::from);
        let long = |at| bytes::u32(boot, at).map(u64::from);
        let (sector, per) = (word(11)?, u64::from(bytes::u8(boot, 13)?));
        let sane = (512..=4096).contains(&sector) && sector.is_power_of_two();
        // FAT12 and FAT16 have a root folder of a fixed size and a 16-bit table size.
        if bytes::u16(boot, 510)? != 0xAA55
            || !sane
            || !per.is_power_of_two()
            || (word(17)?, word(22)?) != (0, 0)
        {
            return None;
        }
        let (reserved, tables, size) = (word(14)?, u64::from(bytes::u8(boot, 16)?), long(36)?);
        if reserved == 0 || !(1..=4).contains(&tables) || size == 0 {
            return None;
        }
        // With mirroring off, the table in use is the one named.
        let ext = word(40)?;
        let used = if ext & 0x80 != 0 { ext & 15 } else { 0 };
        let heap = reserved + tables * size;
        let sectors = long(32)?.min(disk / sector);
        let total = (sectors.checked_sub(heap)? / per).min((size * sector / 4).checked_sub(2)?);
        let root = long(44)?.checked_sub(2)?;
        (used < tables && root < total).then_some(Volume {
            cluster: sector * per,
            total,
            table: (reserved + used * size) * sector,
            heap: heap * sector,
            root,
        })
    }
}

/// The clusters that follow `first` in the table at byte `table` (its entry 0), `most` at most and as
/// long as there are `steps`; whether they end as they should.
pub fn chain<R: Read + Seek>(
    disk: &mut Disk<R>,
    table: u64,
    space: &Space,
    first: u64,
    most: u64,
    steps: &mut u64,
) -> (Vec<u64>, bool) {
    let (mut found, mut c) = (Vec::new(), first);
    // A chain that comes back to a cluster it had goes in a circle: it meets the last one marked,
    // which moves on whenever the way has doubled.
    let (mut mark, mut next_mark) = (None, 1);
    while c < space.total {
        if mark == Some(c) {
            let mut seen = HashSet::new();
            found.retain(|c| seen.insert(*c));
            return (found, false);
        }
        if found.len() == next_mark {
            (mark, next_mark) = (Some(c), next_mark * 2);
        }
        if found.len() as u64 >= most || *steps == 0 {
            return (found, false);
        }
        *steps -= 1;
        found.push(c);
        let mut entry = [0; 4];
        if disk.read(table + (c + 2) * 4, &mut entry).is_err() {
            return (found, false);
        }
        match u32::from_le_bytes(entry) & 0x0FFF_FFFF {
            0x0FFF_FFF8.. => return (found, true),
            next => match u64::from(next).checked_sub(2) {
                Some(n) => c = n,
                None => return (found, false),
            },
        }
    }
    (found, false)
}

/// The clusters as few pieces as they make.
pub fn pieces(space: &Space, clusters: &[u64]) -> Vec<crate::Piece> {
    let mut all = Vec::new();
    for run in clusters.chunk_by(|a, b| a + 1 == *b) {
        all.extend(space.piece(run[0], run.len() as u64));
    }
    all
}

/// The bytes of a folder's clusters, up to the first that can't be read. How many there are the caller
/// bounds ([`most_clusters`]).
pub fn folder<R: Read + Seek>(disk: &mut Disk<R>, space: &Space, clusters: &[u64]) -> Vec<u8> {
    let mut b = Vec::new();
    for c in clusters {
        let from = b.len();
        b.resize(from + space.cluster as usize, 0);
        let read = space.at(*c).map(|at| disk.read(at, &mut b[from..]));
        if !matches!(read, Some(Ok(()))) {
            b.truncate(from);
            break;
        }
    }
    b
}

/// How many clusters a folder of `largest` bytes at most has.
pub fn most_clusters(space: &Space, largest: u64) -> u64 {
    (largest / space.cluster).max(1)
}

struct Next {
    no: u64,
    clusters: Vec<u64>,
    live: bool,
}

/// Goes through the folders from the root down, the deleted ones too as long as their place is free.
pub fn scan<R: Read + Seek>(disk: &mut Disk<R>, v: &Volume, raw: &mut Raws, watch: Watch) -> Space {
    let first = Account::Table { at: v.table + 8 };
    let mut space = Space::new(v.heap, v.cluster, v.total, first);
    // Folders are numbered by their first cluster as entries write it, the root 0.
    raw.start(0, v.total);
    let most = most_clusters(&space, LARGEST_FOLDER);
    let (root, ends) = chain(disk, v.table, &space, v.root, most, &mut raw.steps);
    // Cut at a limit: there may be more.
    raw.full |= !ends && (root.len() as u64 == most || raw.steps == 0);
    let mut seen: HashSet<u64> = HashSet::from([v.root]);
    let mut queue = VecDeque::from([Next {
        no: 0,
        clusters: root,
        live: true,
    }]);
    let mut done = 0;
    while let Some(next) = queue.pop_front() {
        if done % 64 == 0 && !watch(Step::Records, done, done + 1 + queue.len() as u64) {
            raw.stopped = true;
            break;
        }
        done += 1;
        let b = folder(disk, &space, &next.clusters);
        for e in entries(&b, next.live) {
            let cluster = e.cluster.checked_sub(2);
            if !e.folder {
                add(disk, v, &space, &e, next.no, raw);
                continue;
            }
            let Some(c) = cluster.filter(|c| *c < space.total) else {
                continue;
            };
            if seen.contains(&c) {
                continue;
            }
            if seen.len() >= MOST_FOLDERS {
                raw.full = true;
                continue;
            }
            let clusters = if e.live {
                let (all, ends) = chain(disk, v.table, &space, c, most, &mut raw.steps);
                raw.full |= !ends && (all.len() as u64 == most || raw.steps == 0);
                all
            } else {
                deleted(disk, &mut space, c, most)
            };
            // A deleted one whose place is used again has no files to show, and its number is
            // another folder's now.
            if clusters.is_empty() {
                continue;
            }
            seen.insert(c);
            raw.folder(
                e.cluster,
                Folder {
                    name: e.name,
                    parent: Link {
                        no: next.no,
                        use_no: 0,
                    },
                    use_no: 0,
                    live: e.live,
                },
            );
            queue.push_back(Next {
                no: e.cluster,
                clusters,
                live: e.live,
            });
        }
    }
    space
}

/// The clusters of a deleted folder: the first, when it is free and still begins as that folder does,
/// and those after it as long as they are free and hold entries.
fn deleted<R: Read + Seek>(
    disk: &mut Disk<R>,
    space: &mut Space,
    first: u64,
    most: u64,
) -> Vec<u64> {
    let mut found = Vec::new();
    for c in first..first.saturating_add(most) {
        if space.is_used(disk, c) {
            break;
        }
        let b = folder(disk, space, &[c]);
        let own = |b: &[u8]| {
            let e = b.get(..ENTRY)?;
            let no = u64::from(bytes::u16(e, 20)?) << 16 | u64::from(bytes::u16(e, 26)?);
            Some(e.starts_with(b".          ") && e[11] & 0x10 != 0 && no == first + 2)
        };
        let sound = if c == first {
            own(&b) == Some(true)
        } else {
            b.as_chunks::<ENTRY>().0.iter().all(plausible)
        };
        if !sound {
            break;
        }
        found.push(c);
        // An entry never used: the folder ended here.
        if b.as_chunks::<ENTRY>().0.iter().any(|e| e[0] == 0) {
            break;
        }
    }
    found
}

/// Whether 32 bytes can be an entry: no attribute that isn't one, and a name of allowed characters.
fn plausible(e: &[u8; ENTRY]) -> bool {
    if e[0] == 0 {
        return e.iter().all(|b| *b == 0);
    }
    if e[11] == 0x0F {
        return e[12] == 0 && e[26..28] == [0, 0];
    }
    let name = e[1..11]
        .iter()
        .all(|b| *b >= 0x20 && !b"\"*+,./:;<=>?[\\]|".contains(b));
    e[11] & 0xC0 == 0 && name
}

struct Entry {
    name: String,
    first_letter_gone: bool,
    live: bool,
    folder: bool,
    cluster: u64,
    size: u64,
    created: Option<When>,
    changed: Option<When>,
}

/// The files and folders of a folder's bytes; in a deleted folder all are deleted.
fn entries(b: &[u8], live: bool) -> Vec<Entry> {
    let mut all = Vec::new();
    // The entries of a long name so far, as they lie: its end first.
    let mut long: Vec<&[u8; ENTRY]> = Vec::new();
    for e in b.as_chunks::<ENTRY>().0 {
        if e[0] == 0 {
            break;
        }
        if e[11] & 0x3F == 0x0F {
            // Another name begins: a mark on its first entry, which deleting overwrites.
            let begins = e[0] != GONE && e[0] & 0x40 != 0;
            let same = long
                .last()
                .is_none_or(|l| l[13] == e[13] && (l[0] == GONE) == (e[0] == GONE));
            if begins || !same || long.len() == 20 {
                long.clear();
            }
            long.push(e);
            continue;
        }
        let name = std::mem::take(&mut long);
        // A volume's label, and the folder itself and the one above.
        if e[11] & 0x08 != 0 || e[0] == b'.' {
            continue;
        }
        let gone = e[0] == GONE;
        let (word, half) = (
            |at| bytes::u16(e, at).unwrap_or(0),
            bytes::u32(e, 28).unwrap_or(0),
        );
        let long_name = long_name(&name, e);
        all.push(Entry {
            first_letter_gone: gone && long_name.is_none(),
            name: long_name.unwrap_or_else(|| short_name(e)),
            live: live && !gone,
            folder: e[11] & 0x10 != 0,
            cluster: u64::from(word(20)) << 16 | u64::from(word(26)),
            size: u64::from(half),
            created: When::dos(word(16), word(14)),
            changed: When::dos(word(24), word(22)),
        });
    }
    all
}

/// The long name `parts` hold (its end first), when it is the one of the short entry `e`.
fn long_name(parts: &[&[u8; ENTRY]], e: &[u8; ENTRY]) -> Option<String> {
    let mut units = Vec::new();
    for p in parts.iter().rev() {
        units.extend_from_slice(&p[1..11]);
        units.extend_from_slice(&p[14..26]);
        units.extend_from_slice(&p[28..32]);
    }
    let end = units.as_chunks::<2>().0.iter().position(|c| *c == [0, 0]);
    // Only its last entry has room left.
    if end.is_some_and(|n| n.div_ceil(13) < parts.len()) {
        return None;
    }
    let name = bytes::text(&units[..end.map_or(units.len(), |n| 2 * n)]);
    let first = name.chars().next()?;
    // Each part has the checksum of the short name. A deleted one lost its first letter: the long
    // name's own, or for a letter short names can't have, any.
    let mut short: [u8; 11] = e[..11].try_into().ok()?;
    let check = parts[0][13];
    let fits = |s: &[u8; 11]| {
        let sum = |sum: u8, b: &u8| sum.rotate_right(1).wrapping_add(*b);
        s.iter().fold(0, sum) == check
    };
    if e[0] != GONE {
        return fits(&short).then_some(name);
    }
    short[0] = u8::try_from(first.to_ascii_uppercase()).unwrap_or(b'_');
    let plain = first.is_ascii_alphanumeric();
    (!plain || fits(&short)).then_some(name)
}

/// `BOAT    JPG` as `BOAT.JPG`, in the case Windows noted for it.
fn short_name(e: &[u8; ENTRY]) -> String {
    let part = |b: &[u8], lower: bool| -> String {
        let one = |b: &u8| match *b {
            c @ 0x20..=0x7E if lower => c.to_ascii_lowercase() as char,
            c @ 0x20..=0x7E => c as char,
            // A letter of the code page the PC had then: which one, nothing says.
            _ => '_',
        };
        let s: String = b.iter().map(one).collect();
        s.trim_end().to_owned()
    };
    let (base, ext) = (
        part(&e[..8], e[12] & 8 != 0),
        part(&e[8..11], e[12] & 16 != 0),
    );
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

fn add<R: Read + Seek>(
    disk: &mut Disk<R>,
    v: &Volume,
    space: &Space,
    e: &Entry,
    folder: u64,
    raw: &mut Raws,
) {
    if e.live && recycle::pair(&e.name).is_none() {
        return;
    }
    let count = space.clusters(e.size);
    let first = e.cluster.checked_sub(2);
    let mut damaged = false;
    let pieces = match first {
        Some(c) if count > 0 && e.live => {
            let (all, ends) = chain(disk, v.table, space, c, count, &mut raw.steps);
            damaged = !ends || all.len() as u64 != count;
            pieces(space, &all)
        }
        Some(c) if count > 0 && c < space.total => {
            // Up to the drive's end, when the size goes past it.
            damaged = count > space.total - c;
            space
                .piece(c, count.min(space.total - c))
                .into_iter()
                .collect()
        }
        _ => Vec::new(),
    };
    raw.add(Raw {
        name: e.name.clone(),
        first_letter_gone: e.first_letter_gone,
        parent: Link {
            no: folder,
            use_no: 0,
        },
        size: e.size,
        created: e.created,
        changed: e.changed,
        place: if pieces.is_empty() {
            Place::Unknown
        } else {
            Place::Pieces {
                pieces,
                valid: e.size,
            }
        },
        packed: None,
        damaged,
        sure: e.live,
        // Windows clears the upper half of a deleted file's first cluster: on a volume where that
        // half matters, a 0 there may be such a one.
        doubtful: !e.live && space.total > 0xFFFF && e.cluster <= 0xFFFF,
        live: e.live,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boot_sector_that_cant_be_is_refused() {
        let disk = crate::made_up::Made::default().fat32();
        let boot: [u8; 512] = disk[..512].try_into().unwrap();
        let len = disk.len() as u64;
        assert!(Volume::of(&boot, len).is_some());
        for (what, at, bytes) in [
            ("no mark at its end", 510, &[0, 0][..]),
            ("sectors of 0", 11, &[0, 0]),
            ("clusters of 0", 13, &[0]),
            ("clusters of 3", 13, &[3]),
            ("a root folder of a fixed size", 17, &[1, 0]),
            ("no table", 16, &[0]),
            ("a table of 0", 36, &[0; 4]),
            ("a table larger than the drive", 36, &[0xFF; 4]),
            ("a root before the start", 44, &[1, 0, 0, 0]),
            ("a root past the end", 44, &[0xFF; 4]),
            ("a table that isn't there", 40, &[0x8F, 0]),
        ] {
            let mut b = boot;
            b[at..at + bytes.len()].copy_from_slice(bytes);
            assert!(Volume::of(&b, len).is_none(), "{what}");
        }
    }

    #[test]
    fn a_short_name_keeps_its_case() {
        let mut e = [0u8; ENTRY];
        e[..11].copy_from_slice(b"BOAT    JPG");
        assert_eq!(short_name(&e), "BOAT.JPG");
        e[12] = 8 | 16;
        assert_eq!(short_name(&e), "boat.jpg");
        e[..11].copy_from_slice(b"\xE5OAT\x81      ");
        assert_eq!(short_name(&e), "_oat_");
    }
}
