//! exFAT: a file is a set of entries (one for the file, one for its data, one for each 15 letters of
//! its name), and deleting it clears one bit in each. A file marked as lying in one stretch has no
//! chain in the table; of another, the table may still have the chain.

use std::collections::{HashSet, VecDeque};
use std::io::{Read, Seek};

use crate::bytes;
use crate::disk::{Disk, Place};
use crate::fat::{chain, folder, most_clusters, pieces};
use crate::finish::{Raw, Raws};
use crate::map::{Account, Space};
use crate::recycle;
use crate::time::When;
use crate::tree::{Folder, Link};
use crate::{Step, Watch};

const ENTRY: usize = 32;
/// The bit that says an entry is in use.
const USED: u8 = 0x80;
const BITMAP: u8 = 0x81;
const FILE: u8 = 0x85;
const DATA: u8 = 0xC0;
const NAME: u8 = 0xC1;
const MOST_FOLDERS: usize = 1_000_000;
/// A folder may have 256 MB, by Microsoft's specification.
const LARGEST_FOLDER: u64 = 256 << 20;

pub struct Volume {
    cluster: u64,
    total: u64,
    table: u64,
    heap: u64,
    root: u64,
}

impl Volume {
    pub fn of(boot: &[u8; 512], disk: u64) -> Option<Volume> {
        if boot.get(3..11) != Some(b"EXFAT   ") {
            return None;
        }
        let (sector, per) = (bytes::u8(boot, 108)?, bytes::u8(boot, 109)?);
        if !(9..=12).contains(&sector) || per > 25 - sector {
            return None;
        }
        let long = |at| bytes::u32(boot, at).map(u64::from);
        let cluster = 1u64 << (sector + per);
        let (first, size, heap) = (
            long(80)? << sector,
            long(84)? << sector,
            long(88)? << sector,
        );
        // The second of two tables can be the one in use.
        let second = bytes::u16(boot, 106)? & 1 == 1 && bytes::u8(boot, 110)? == 2;
        let table = first + if second { size } else { 0 };
        let total = long(92)?
            .min(disk.checked_sub(heap)? / cluster)
            .min((size / 4).checked_sub(2)?);
        let root = long(96)?.checked_sub(2)?;
        (first > 0 && heap >= first && root < total).then_some(Volume {
            cluster,
            total,
            table,
            heap,
            root,
        })
    }
}

struct Next {
    no: u64,
    clusters: Vec<u64>,
    live: bool,
}

/// Goes through the folders from the root down. None without the root's bitmap entry.
pub fn scan<R: Read + Seek>(
    disk: &mut Disk<R>,
    v: &Volume,
    raw: &mut Raws,
    watch: Watch,
) -> Option<Space> {
    let mut space = Space::new(v.heap, v.cluster, v.total, Account::AllFree);
    raw.start(0, v.total);
    let most = most_clusters(&space, LARGEST_FOLDER);
    let (root, ends) = chain(disk, v.table, &space, v.root, most, &mut raw.steps);
    // Cut at a limit: there may be more.
    raw.full |= !ends && (root.len() as u64 == most || raw.steps == 0);
    let top = folder(disk, &space, &root);
    let marks = top.as_chunks::<ENTRY>().0.iter();
    let bitmap = marks.take_while(|e| e[0] != 0).find(|e| e[0] == BITMAP)?;
    let (first, len) = (bytes::u32(bitmap, 20)?, bytes::u64(bitmap, 24)?);
    let len = len.min(v.total.div_ceil(8));
    let first = u64::from(first).checked_sub(2)?;
    let (all, _) = chain(
        disk,
        v.table,
        &space,
        first,
        space.clusters(len),
        &mut raw.steps,
    );
    let account = Account::Bitmap {
        pieces: pieces(&space, &all),
        valid: len,
    };
    space = Space::new(v.heap, v.cluster, v.total, account);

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
        let (entries, mut i) = (b.as_chunks::<ENTRY>().0, 0);
        // One at a time: a list of all sets of a large folder would be larger than the folder.
        while let Some(s) = next_set(entries, &mut i, next.live, &mut raw.damaged) {
            if !s.folder {
                add(disk, v, &space, s, next.no, raw);
                continue;
            }
            let Some(c) = s.first.checked_sub(2).filter(|c| *c < space.total) else {
                continue;
            };
            if seen.contains(&c) {
                continue;
            }
            if seen.len() >= MOST_FOLDERS {
                raw.full = true;
                continue;
            }
            let mut clusters = folder_clusters(disk, v, &space, &s, most, &mut raw.steps);
            raw.full |= space.clusters(s.size) > most || raw.steps == 0;
            if !s.live {
                // As far as its place is still free.
                let free = clusters
                    .iter()
                    .take_while(|c| !space.is_used(disk, **c))
                    .count();
                clusters.truncate(free);
            }
            if clusters.is_empty() {
                continue;
            }
            seen.insert(c);
            raw.folder(
                s.first,
                Folder {
                    name: s.name,
                    parent: Link {
                        no: next.no,
                        use_no: 0,
                    },
                    use_no: 0,
                    live: s.live,
                },
            );
            queue.push_back(Next {
                no: s.first,
                clusters,
                live: s.live,
            });
        }
    }
    Some(space)
}

/// The entries of one file or folder.
struct Set {
    name: String,
    live: bool,
    folder: bool,
    /// Its checksum was right.
    sound: bool,
    /// Its clusters are one stretch, without a chain.
    one: bool,
    first: u64,
    size: u64,
    valid: u64,
    created: Option<When>,
    changed: Option<When>,
}

/// The next set of a folder's entries from number `i` on, which moves past it; in a deleted folder all
/// are deleted.
fn next_set(entries: &[[u8; ENTRY]], i: &mut usize, live: bool, damaged: &mut u64) -> Option<Set> {
    while let Some(e) = entries.get(*i).filter(|e| e[0] != 0) {
        if e[0] | USED != FILE {
            *i += 1;
            continue;
        }
        let used = e[0] & USED;
        let set = entries.get(*i..*i + 1 + usize::from(e[1]));
        // Later entries have to belong to it: a part used again by another file isn't.
        let whole = set.filter(|s| {
            let kinds = |(n, e): (usize, &[u8; ENTRY])| {
                e[0] & USED == used
                    && match n {
                        0 => true,
                        1 => e[0] | USED == DATA,
                        _ => e[0] & 0x40 != 0,
                    }
            };
            (2..=18).contains(&e[1]) && s.iter().enumerate().all(kinds)
        });
        if let Some(s) = whole.and_then(|s| read(s, live && used != 0)) {
            *i += 1 + usize::from(e[1]);
            return Some(s);
        }
        // One of a deleted file, half overwritten, is no fault of the drive.
        *damaged += u64::from(used != 0);
        *i += 1;
    }
    None
}

fn read(s: &[[u8; ENTRY]], live: bool) -> Option<Set> {
    let (e, data) = (&s[0], &s[1]);
    // Counted over the entries as they were in use.
    let mut sum = 0u16;
    for (n, e) in s.iter().enumerate() {
        for (i, b) in e.iter().enumerate() {
            let b = if i == 0 { b | USED } else { *b };
            if n > 0 || !(2..4).contains(&i) {
                sum = sum.rotate_right(1).wrapping_add(u16::from(b));
            }
        }
    }
    let letters = usize::from(data[3]);
    let names = s[2..].iter().filter(|e| e[0] | USED == NAME);
    let units: Vec<u8> = names.flat_map(|e| &e[2..]).copied().collect();
    let name = bytes::text(units.get(..2 * letters)?);
    let flags = data[1];
    (!name.is_empty()).then_some(Set {
        name,
        live,
        folder: bytes::u16(e, 4)? & 0x10 != 0,
        sound: bytes::u16(e, 2)? == sum,
        one: flags & 2 != 0,
        first: u64::from(bytes::u32(data, 20)?),
        size: bytes::u64(data, 24)?,
        valid: bytes::u64(data, 8)?,
        created: When::exfat(bytes::u32(e, 8)?, e[22]),
        changed: When::exfat(bytes::u32(e, 12)?, e[23]),
    })
}

/// The clusters of folder `s`, `most` at most. Each takes one of `steps`: many folders that all claim
/// the whole drive end there.
fn folder_clusters<R: Read + Seek>(
    disk: &mut Disk<R>,
    v: &Volume,
    space: &Space,
    s: &Set,
    most: u64,
    steps: &mut u64,
) -> Vec<u64> {
    let count = space.clusters(s.size);
    let Some(first) = s.first.checked_sub(2).filter(|c| *c < space.total) else {
        return Vec::new();
    };
    let wanted = count.min(most);
    if !s.one {
        let (all, ends) = chain(disk, v.table, space, first, wanted, steps);
        if s.live || (ends && all.len() as u64 == count) {
            return all;
        }
    }
    let there = wanted.min(space.total - first).min(*steps);
    *steps -= there;
    (first..first + there).collect()
}

fn add<R: Read + Seek>(
    disk: &mut Disk<R>,
    v: &Volume,
    space: &Space,
    s: Set,
    folder: u64,
    raw: &mut Raws,
) {
    if s.live && recycle::pair(&s.name).is_none() {
        return;
    }
    let count = space.clusters(s.size);
    let first = s.first.checked_sub(2).filter(|c| *c < space.total);
    // The chain, where there is one: a live file's as it is, a deleted one's when it is whole.
    let chained = first.filter(|_| !s.one).and_then(|c| {
        let (all, ends) = chain(disk, v.table, space, c, count, &mut raw.steps);
        let whole = ends && all.len() as u64 == count;
        (s.live || whole).then(|| (pieces(space, &all), whole, s.live))
    });
    // Else one stretch, which needs no list of its clusters however long it says it is.
    let (found, whole, sure) = chained.unwrap_or_else(|| {
        let there = first.map_or(0, |c| count.min(space.total - c));
        let piece = first.and_then(|c| space.piece(c, there));
        (piece.into_iter().collect(), there == count, s.one)
    });
    raw.add(Raw {
        name: s.name,
        first_letter_gone: false,
        parent: Link {
            no: folder,
            use_no: 0,
        },
        size: s.size,
        created: s.created,
        changed: s.changed,
        place: if found.is_empty() {
            Place::Unknown
        } else {
            Place::Pieces {
                pieces: found,
                valid: s.valid.min(s.size),
            }
        },
        packed: None,
        damaged: !s.sound || (s.size > 0 && !whole) || s.valid > s.size,
        sure,
        doubtful: false,
        live: s.live,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boot_sector_that_cant_be_is_refused() {
        let disk = crate::made_up::Made::default().exfat();
        let boot: [u8; 512] = disk[..512].try_into().unwrap();
        let len = disk.len() as u64;
        assert!(Volume::of(&boot, len).is_some());
        for (what, at, bytes) in [
            ("sectors of 2^8", 108, &[8][..]),
            ("clusters of 2^34", 109, &[25]),
            ("a table at the start", 80, &[0; 4]),
            ("no table", 84, &[0; 4]),
            ("files before the table", 88, &[0; 4]),
            ("files past the end", 88, &[0xFF; 4]),
            ("no cluster", 92, &[0; 4]),
            ("a root before the start", 96, &[1, 0, 0, 0]),
            ("a root past the end", 96, &[0xFF; 4]),
        ] {
            let mut b = boot;
            b[at..at + bytes.len()].copy_from_slice(bytes);
            assert!(Volume::of(&b, len).is_none(), "{what}");
        }
    }
}
