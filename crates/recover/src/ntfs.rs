//! NTFS: every file has a record in the master file table, and deleting one only marks the record as
//! free. Until it is used again it still has the names, dates, size and places of the file.
//!
//! What is read: the table's own record (0) and its extents, the volume's bitmap (6), and of every
//! other record its standard information, names, unnamed data (in the record or in runs, also from
//! an attribute list) and reparse point.

use std::collections::HashSet;
use std::io::{self, ErrorKind, Read, Seek};

use crate::bytes;
use crate::disk::{Disk, Piece, Place, Stream};
use crate::finish::{Raw, Raws};
use crate::map::{Account, Space};
use crate::recycle;
use crate::time::When;
use crate::tree::{Folder, Link};
use crate::{Packed, Step, Watch};

/// The records with a fixed number.
const BITMAP: u64 = 6;
const ROOT: u64 = 5;
/// The first record that can be a person's.
const FIRST: u64 = 24;

/// A record is 1 KB, or 4 KB on drives with sectors that large.
const RECORD: std::ops::RangeInclusive<u32> = 512..=64 << 10;
/// Fixups are for each 512 bytes, whatever the drive's sectors are.
const STRIDE: usize = 512;
/// The largest attribute list read, as Windows' own limit.
const LONGEST_LIST: u64 = 256 << 10;
/// Records asked for by one attribute list at most.
const MOST_EXTENTS: usize = 4096;

const STANDARD: u32 = 0x10;
const LIST: u32 = 0x20;
const NAME: u32 = 0x30;
const DATA: u32 = 0x80;
const REPARSE: u32 = 0xC0;
const END: u32 = 0xFFFF_FFFF;

/// The start of the volume, as its first sector gives it.
pub struct Volume {
    cluster: u64,
    total: u64,
    record: u32,
    table: u64,
}

impl Volume {
    pub fn of(boot: &[u8; 512], disk: u64) -> Option<Volume> {
        if boot.get(3..11) != Some(b"NTFS    ") {
            return None;
        }
        let sector = u64::from(bytes::u16(boot, 11)?);
        let per = u32::from(bytes::u8(boot, 13)?);
        // Above 128, the number of zeros after the 1: clusters of more than 64 KB.
        let per = if per > 128 {
            1u64.checked_shl(256 - per)?
        } else {
            u64::from(per)
        };
        let cluster = sector.checked_mul(per)?;
        let sane = (256..=4096).contains(&sector) && sector.is_power_of_two();
        if !sane || !per.is_power_of_two() || cluster > 2 << 20 {
            return None;
        }
        // Never more than the disk has, whatever the sector says.
        let total = (bytes::u64(boot, 40)? / per).min(disk / cluster);
        let size = bytes::u8(boot, 64)? as i8;
        let record = if size < 0 {
            1u32.checked_shl(u32::from(size.unsigned_abs()))?
        } else {
            u32::try_from(cluster * size as u64).ok()?
        };
        if !RECORD.contains(&record) || !record.is_power_of_two() {
            return None;
        }
        let table = bytes::u64(boot, 48)?;
        (table < total).then_some(Volume {
            cluster,
            total,
            record,
            table: table * cluster,
        })
    }
}

/// The record at byte `at`, its fixups checked and undone.
pub fn record_at<R: Read + Seek>(disk: &mut Disk<R>, at: u64, size: u32) -> io::Result<Vec<u8>> {
    if !RECORD.contains(&size) {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut b = vec![0; size as usize];
    disk.read(at, &mut b)?;
    if fix(&mut b).is_none() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(b)
}

/// The last two bytes of each 512 hold a number that is the same in all of them when the record was
/// written whole; what belongs there is kept at its start.
fn fix(b: &mut [u8]) -> Option<()> {
    if !b.starts_with(b"FILE") {
        return None;
    }
    let at = usize::from(bytes::u16(b, 4)?);
    let count = usize::from(bytes::u16(b, 6)?);
    if count != b.len() / STRIDE + 1 || at + 2 * count > STRIDE - 2 {
        return None;
    }
    let number = bytes::u16(b, at)?;
    for i in 1..count {
        let end = i * STRIDE - 2;
        if bytes::u16(b, end)? != number {
            return None;
        }
        b.copy_within(at + 2 * i..at + 2 * i + 2, end);
    }
    Some(())
}

struct Attribute<'a> {
    kind: u32,
    named: bool,
    flags: u16,
    value: Value<'a>,
}

enum Value<'a> {
    /// Its content, and where in the record it starts.
    Here(&'a [u8], u32),
    Runs {
        start: u64,
        runs: &'a [u8],
        size: u64,
        valid: u64,
    },
}

/// A record's attributes, and whether they are sound up to their end mark.
fn attributes(b: &[u8]) -> (Vec<Attribute<'_>>, bool) {
    let mut all = Vec::new();
    let mut at = usize::from(bytes::u16(b, 20).unwrap_or(0));
    let used = bytes::u32(b, 24).unwrap_or(0) as usize;
    let end = used.min(b.len());
    if at < 42 {
        return (all, false);
    }
    // Each takes 24 bytes or more: the record's size bounds the loop.
    while let Some(kind) = bytes::u32(b, at).filter(|_| at < end) {
        if kind == END {
            return (all, true);
        }
        let len = bytes::u32(b, at + 4).unwrap_or(0) as usize;
        let one = at.checked_add(len).filter(|e| len >= 24 && *e <= end);
        let Some(value) = one.and_then(|e| value(&b[at..e], at)) else {
            return (all, false);
        };
        all.push(Attribute {
            kind,
            named: b[at + 9] != 0,
            flags: bytes::u16(b, at + 12).unwrap_or(0),
            value,
        });
        at += len;
    }
    (all, false)
}

fn value(a: &[u8], at: usize) -> Option<Value<'_>> {
    if a[8] == 0 {
        let len = bytes::u32(a, 16)? as usize;
        let from = usize::from(bytes::u16(a, 20)?);
        let content = a.get(from..from.checked_add(len)?)?;
        return Some(Value::Here(content, (at + from) as u32));
    }
    Some(Value::Runs {
        start: bytes::u64(a, 16)?,
        runs: a.get(usize::from(bytes::u16(a, 32)?)..)?,
        size: bytes::u64(a, 48).unwrap_or(0),
        valid: bytes::u64(a, 56).unwrap_or(0),
    })
}

/// The runs as pieces, up to the first that is wrong; how many clusters they are; whether all were
/// right.
fn runs(b: &[u8], space: &Space) -> (Vec<Piece>, u64, bool) {
    let (mut pieces, mut count, mut lcn, mut at) = (Vec::new(), 0u64, 0i64, 0);
    let number = |at: usize, n: usize| -> Option<i64> {
        let bytes = b.get(at..at + n)?;
        let mut v = [0; 8];
        v.get_mut(..n)?.copy_from_slice(bytes);
        // The highest bit is the sign.
        let shift = 64 - 8 * n as u32;
        Some(i64::from_le_bytes(v) << shift >> shift)
    };
    loop {
        let head = match b.get(at) {
            Some(0) => return (pieces, count, true),
            Some(h) => usize::from(*h),
            None => return (pieces, count, false),
        };
        let (long, far) = (head & 15, head >> 4);
        let one = || -> Option<(Piece, u64, i64)> {
            if long == 0 || long > 8 || far > 8 {
                return None;
            }
            let n = u64::try_from(number(at + 1, long)?)
                .ok()
                .filter(|n| *n > 0)?;
            if far == 0 {
                let len = n.checked_mul(space.cluster)?;
                return Some((Piece { at: None, len }, n, lcn));
            }
            let lcn = lcn.checked_add(number(at + 1 + long, far)?)?;
            Some((space.piece(u64::try_from(lcn).ok()?, n)?, n, lcn))
        };
        let Some((piece, n, to)) = one() else {
            return (pieces, count, false);
        };
        let Some(more) = count
            .checked_add(n)
            .filter(|c| c.checked_mul(space.cluster).is_some())
        else {
            return (pieces, count, false);
        };
        (count, lcn) = (more, to);
        pieces.push(piece);
        at += 1 + long + far;
    }
}

/// The master file table: where record n is.
struct Table {
    pieces: Vec<Piece>,
    /// Where in the table each piece starts.
    starts: Vec<u64>,
    len: u64,
    record: u32,
}

impl Table {
    /// `most` is what the drive holds: a table that says it is longer is as long as that. It never
    /// has a hole, so one ends it.
    fn new(mut pieces: Vec<Piece>, size: u64, most: u64, record: u32) -> Table {
        let sound = pieces.iter().take_while(|p| p.at.is_some()).count();
        pieces.truncate(sound);
        let mut starts = Vec::with_capacity(pieces.len());
        let mut len = 0u64;
        for p in &pieces {
            starts.push(len);
            len = len.saturating_add(p.len);
        }
        Table {
            pieces,
            starts,
            len: len.min(size).min(most),
            record,
        }
    }

    fn count(&self) -> u64 {
        self.len / u64::from(self.record)
    }

    /// Where record `no` starts. None for one in two pieces: those were never seen on a real drive.
    fn at(&self, no: u64) -> Option<u64> {
        let from = no.checked_mul(u64::from(self.record))?;
        let i = self.starts.partition_point(|s| *s <= from).checked_sub(1)?;
        let within = from - self.starts[i];
        let whole = within + u64::from(self.record) <= self.pieces[i].len;
        (whole && no < self.count()).then_some(self.pieces[i].at? + within)
    }

    fn read<R: Read + Seek>(&self, disk: &mut Disk<R>, no: u64) -> Option<Vec<u8>> {
        record_at(disk, self.at(no)?, self.record).ok()
    }
}

/// A file's unnamed data.
struct Data {
    place: Place,
    size: u64,
    packed: Option<Packed>,
    whole: bool,
}

/// The number part of a reference to a record, and which use of it.
fn link(reference: u64) -> Link {
    Link {
        no: reference & 0xFFFF_FFFF_FFFF,
        use_no: (reference >> 48) as u16,
    }
}

/// The unnamed data of record `no`, whose bytes at `at` on the disk are `b`; also from the records its
/// attribute list names. None when nothing says any more what it is.
fn data<R: Read + Seek>(
    disk: &mut Disk<R>,
    table: &Table,
    space: &Space,
    (no, at): (u64, u64),
    all: &[Attribute],
) -> Option<Data> {
    // First cluster, pieces, clusters, sound.
    let mut parts: Vec<(u64, Vec<Piece>, u64, bool)> = Vec::new();
    let mut about: Option<(u64, u64, u16)> = None;
    let mut take = |a: &Attribute| {
        if let Value::Runs {
            start,
            runs: r,
            size,
            valid,
        } = a.value
        {
            let (pieces, count, sound) = runs(r, space);
            if start == 0 {
                about = Some((size, valid, a.flags));
            }
            parts.push((start, pieces, count, sound));
        }
    };
    for a in all.iter().filter(|a| a.kind == DATA && !a.named) {
        if let Value::Here(content, from) = a.value {
            return Some(Data {
                place: Place::Record {
                    at,
                    size: table.record,
                    from,
                    len: content.len() as u32,
                },
                size: content.len() as u64,
                packed: packed(a.flags),
                whole: true,
            });
        }
        take(a);
    }
    let mut whole = true;
    if let Some(l) = all.iter().find(|a| a.kind == LIST) {
        let list = list(disk, space, l);
        let (named_there, sound) = entries(list.as_deref().unwrap_or_default());
        whole = list.is_some() && sound;
        let mut asked = HashSet::new();
        for (kind, named, of) in named_there {
            if kind != DATA || named || of.no == no || !asked.insert(of.no) {
                continue;
            }
            // The record has to say that it belongs to this one.
            let other = table
                .read(disk, of.no)
                .filter(|_| asked.len() <= MOST_EXTENTS);
            let other = other.filter(|o| bytes::u64(o, 32).is_some_and(|b| link(b).no == no));
            let Some(other) = other else {
                whole = false;
                continue;
            };
            let theirs = attributes(&other).0;
            theirs
                .iter()
                .filter(|a| a.kind == DATA && !a.named)
                .for_each(&mut take);
        }
    }
    if parts.is_empty() {
        // Every file has data, an empty one too: what said where is gone or was used again.
        return None;
    }
    parts.sort_by_key(|p| p.0);
    let (mut pieces, mut next) = (Vec::new(), 0u64);
    for (start, some, count, sound) in parts {
        if start < next {
            // The same part named twice.
            continue;
        }
        if start != next {
            whole = false;
            break;
        }
        pieces.extend(some);
        next = next.saturating_add(count);
        if !sound {
            whole = false;
            break;
        }
    }
    let (size, valid, flags) = about.unwrap_or((0, 0, 0));
    let packed = packed(flags);
    whole &= about.is_some() && valid <= size;
    if packed.is_none() {
        whole &= space.clusters(size) <= next;
        cut(
            &mut pieces,
            space.clusters(size).saturating_mul(space.cluster),
        );
    }
    Some(Data {
        place: if pieces.is_empty() {
            Place::Unknown
        } else {
            Place::Pieces { pieces, valid }
        },
        size,
        packed,
        whole,
    })
}

/// Leaves out what is after the first `len` bytes: room the file had but didn't use.
fn cut(pieces: &mut Vec<Piece>, len: u64) {
    let mut left = len;
    pieces.retain_mut(|p| {
        p.len = p.len.min(left);
        left -= p.len;
        p.len > 0
    });
}

fn packed(flags: u16) -> Option<Packed> {
    if flags & 0x4000 != 0 {
        Some(Packed::Encrypted)
    } else {
        (flags & 0xFF != 0).then_some(Packed::Compressed)
    }
}

/// An attribute list's bytes.
fn list<R: Read + Seek>(disk: &mut Disk<R>, space: &Space, a: &Attribute) -> Option<Vec<u8>> {
    match a.value {
        Value::Here(content, _) => Some(content.to_vec()),
        Value::Runs {
            runs: r,
            size,
            valid,
            ..
        } => {
            let (pieces, _, sound) = runs(r, space);
            if !sound || size > LONGEST_LIST {
                return None;
            }
            let mut b = vec![0; size as usize];
            let read = Stream::new(&pieces, valid).read(disk, 0, &mut b);
            read.is_ok().then_some(b)
        }
    }
}

/// An attribute list's entries: each attribute's kind, whether it has a name, and its record; and
/// whether the list is sound to its end. One that was erased or used again isn't.
fn entries(b: &[u8]) -> (Vec<(u32, bool, Link)>, bool) {
    let (mut all, mut at) = (Vec::new(), 0);
    let one = |at: usize| {
        let kind = bytes::u32(b, at)?;
        let len = usize::from(bytes::u16(b, at + 4)?);
        let named = bytes::u8(b, at + 6)? != 0;
        let of = link(bytes::u64(b, at + 16)?);
        let sound = kind != 0 && len >= 24 && at + len <= b.len();
        sound.then_some((len, (kind, named, of)))
    };
    // Each takes 24 bytes or more.
    while let Some((len, entry)) = one(at) {
        all.push(entry);
        at += len;
    }
    let sound = at == b.len() && !all.is_empty();
    (all, sound)
}

/// The name people see, and its folder: a file can also have a short one for DOS.
fn name(all: &[Attribute]) -> Option<(String, Link)> {
    let names = all.iter().filter_map(|a| match a.value {
        Value::Here(b, _) if a.kind == NAME => {
            let chars = usize::from(bytes::u8(b, 64)?);
            let rank = match bytes::u8(b, 65)? {
                1 | 3 => 0,
                0 => 1,
                _ => 2,
            };
            let name = bytes::text(b.get(66..66 + 2 * chars)?);
            Some((rank, name, link(bytes::u64(b, 0)?)))
        }
        _ => None,
    });
    let best = names.min_by_key(|n| n.0)?;
    (!best.1.is_empty()).then_some((best.1, best.2))
}

/// What a reparse point says of a file's data: it isn't where its runs say.
enum Elsewhere {
    /// Windows' newer compression keeps it packed in a stream of its own.
    Packed,
    /// In the cloud, or in another file (a link).
    NotHere,
}

fn elsewhere(all: &[Attribute]) -> Option<Elsewhere> {
    let point = all.iter().find(|a| a.kind == REPARSE)?;
    let Value::Here(b, _) = point.value else {
        return None;
    };
    match bytes::u32(b, 0)? {
        0x8000_0017 => Some(Elsewhere::Packed),
        // A symbolic link, a junction, and the placeholders of OneDrive and its like.
        0xA000_000C | 0xA000_0003 => Some(Elsewhere::NotHere),
        tag if tag & 0xFFFF_0FFF == 0x9000_001A => Some(Elsewhere::NotHere),
        _ => None,
    }
}

/// Reads every record; the volume's clusters. None when the table's own record is damaged.
pub fn scan<R: Read + Seek>(
    disk: &mut Disk<R>,
    v: &Volume,
    raw: &mut Raws,
    watch: Watch,
) -> Option<Space> {
    raw.start(ROOT, v.total);
    let space = Space::new(0, v.cluster, v.total, Account::AllFree);
    let first = record_at(disk, v.table, v.record).ok()?;
    let own = attributes(&first).0;
    // With the pieces its own record names, the records that name the others can be read.
    let alone = Table::new(Vec::new(), 0, 0, v.record);
    let start: Vec<Attribute> = attributes(&first).0;
    let start: Vec<Attribute> = start.into_iter().filter(|a| a.kind != LIST).collect();
    let mut table = alone;
    for all in [&start, &own] {
        let d = data(disk, &table, &space, (0, v.table), all)?;
        let Place::Pieces { pieces, .. } = d.place else {
            return None;
        };
        table = Table::new(pieces, d.size, v.total * v.cluster, v.record);
    }

    // Without a bitmap nothing is called free.
    let nothing = Account::Bitmap {
        pieces: Vec::new(),
        valid: 0,
    };
    let bitmap = table.read(disk, BITMAP).and_then(|b| {
        let at = table.at(BITMAP)?;
        data(disk, &table, &space, (BITMAP, at), &attributes(&b).0)
    });
    let account = match bitmap.map(|d| d.place) {
        Some(Place::Pieces { pieces, valid }) => Account::Bitmap { pieces, valid },
        _ => {
            raw.damaged += 1;
            nothing
        }
    };

    let count = table.count();
    for no in FIRST..count {
        if no % 1024 == 0 && !watch(Step::Records, no, count) {
            raw.stopped = true;
            break;
        }
        let Some(at) = table.at(no) else { continue };
        let b = match record_at(disk, at, v.record) {
            Ok(b) => b,
            Err(_) => {
                // One never used is all zeros; anything else was a file's.
                let mut magic = [0; 4];
                if disk.read(at, &mut magic).is_err() || magic != [0; 4] {
                    raw.damaged += 1;
                }
                continue;
            }
        };
        file(disk, &table, &space, (no, at), &b, raw);
    }
    Some(Space::new(0, v.cluster, v.total, account))
}

/// Adds what record `no` tells of.
fn file<R: Read + Seek>(
    disk: &mut Disk<R>,
    table: &Table,
    space: &Space,
    (no, at): (u64, u64),
    b: &[u8],
    raw: &mut Raws,
) {
    let flags = bytes::u16(b, 22).unwrap_or(0);
    let (live, folder) = (flags & 1 != 0, flags & 2 != 0);
    if bytes::u64(b, 32) != Some(0) {
        // More of another file, named by that one's list.
        return;
    }
    let (all, sound) = attributes(b);
    let Some((name, parent)) = name(&all) else {
        raw.damaged += u64::from(!sound);
        return;
    };
    if folder {
        let use_no = bytes::u16(b, 16).unwrap_or(0);
        raw.folder(
            no,
            Folder {
                name,
                parent,
                use_no,
                live,
            },
        );
        return;
    }
    if live && recycle::pair(&name).is_none() {
        return;
    }
    let mut d = data(disk, table, space, (no, at), &all).unwrap_or(Data {
        place: Place::Unknown,
        size: 0,
        packed: None,
        whole: false,
    });
    match elsewhere(&all) {
        Some(Elsewhere::Packed) => d.packed = Some(Packed::Compressed),
        Some(Elsewhere::NotHere) if d.size == 0 => return,
        Some(Elsewhere::NotHere) => d.place = Place::Unknown,
        None => {}
    }
    let times = all.iter().find_map(|a| match a.value {
        Value::Here(t, _) if a.kind == STANDARD => Some((bytes::u64(t, 0)?, bytes::u64(t, 8)?)),
        _ => None,
    });
    raw.add(Raw {
        name,
        first_letter_gone: false,
        parent,
        size: d.size,
        created: times.and_then(|t| When::filetime(t.0)),
        changed: times.and_then(|t| When::filetime(t.1)),
        place: d.place,
        packed: d.packed,
        damaged: !sound || !d.whole,
        sure: true,
        doubtful: false,
        live,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn space() -> Space {
        Space::new(0, 4096, 1000, Account::AllFree)
    }

    #[test]
    fn runs_go_forward_back_and_nowhere() {
        // 3 clusters at 100, 2 nowhere, 5 at 90.
        let b = [0x11, 3, 100, 0x01, 2, 0x11, 5, (-10i8) as u8, 0];
        let (pieces, count, sound) = runs(&b, &space());
        assert!(sound);
        assert_eq!(count, 10);
        let at: Vec<_> = pieces.iter().map(|p| (p.at, p.len / 4096)).collect();
        assert_eq!(at, [(Some(100 * 4096), 3), (None, 2), (Some(90 * 4096), 5)]);
    }

    #[test]
    fn a_wrong_run_ends_the_list() {
        for (what, b) in [
            ("no end", &[0x11, 3, 100][..]),
            ("cut", &[0x11, 3]),
            ("past the drive", &[0x21, 3, 0xE7, 0x03, 0]),
            ("before the drive", &[0x11, 3, 0x80, 0]),
            ("no clusters", &[0x11, 0, 5, 0]),
            ("fewer than none", &[0x11, 0x80, 5, 0]),
            (
                "a count of 9 bytes",
                &[0x19, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0],
            ),
            ("no count", &[0x10, 5, 0]),
            (
                "more than there can be",
                &[0x08, 0, 0, 0, 0, 0, 0, 0, 0x7F, 0],
            ),
        ] {
            let (pieces, _, sound) = runs(b, &space());
            assert!(!sound, "{what}");
            assert!(pieces.len() <= 1, "{what}: {pieces:?}");
        }
    }

    /// A hole of nearly 2^64 bytes, or a size beyond the drive's, gives no more records to go through.
    #[test]
    fn a_table_is_no_longer_than_the_drive() {
        let piece = |at, len| Piece { at, len };
        let hole = vec![
            piece(Some(0), 8192),
            piece(None, u64::MAX / 2),
            piece(Some(0), 8192),
        ];
        assert_eq!(Table::new(hole, u64::MAX, 1 << 20, 1024).count(), 8);
        let again = vec![piece(Some(0), 1 << 20); 5000];
        assert_eq!(Table::new(again, u64::MAX, 1 << 20, 1024).count(), 1024);
    }

    #[test]
    fn a_list_that_was_erased_is_not_sound() {
        let mut b = [0; 48];
        assert_eq!(entries(&b), (Vec::new(), false));
        for at in [0, 24] {
            b[at..at + 6].copy_from_slice(&[0x80, 0, 0, 0, 24, 0]);
        }
        let (all, sound) = entries(&b);
        assert!(sound && all.len() == 2);
        b[24..].fill(0);
        let (all, sound) = entries(&b);
        assert!(!sound && all.len() == 1);
    }

    #[test]
    fn a_boot_sector_that_cant_be_is_refused() {
        let disk = crate::made_up::Made::default().ntfs();
        let boot: [u8; 512] = disk[..512].try_into().unwrap();
        let len = disk.len() as u64;
        assert!(Volume::of(&boot, len).is_some());
        for (what, at, bytes) in [
            ("another file system", 3, &b"MSDOS5.0"[..]),
            ("sectors of 0", 11, &[0, 0]),
            ("sectors of 700", 11, &[0xBC, 0x02]),
            ("clusters of 0", 13, &[0]),
            ("clusters of 3", 13, &[3]),
            ("clusters of 2^127", 13, &[129]),
            ("records of 2^128", 64, &[0x80]),
            ("records of 0", 64, &[0]),
            ("the table past the end", 48, &[0xFF; 8]),
        ] {
            let mut b = boot;
            b[at..at + bytes.len()].copy_from_slice(bytes);
            assert!(Volume::of(&b, len).is_none(), "{what}");
        }
        // More sectors than there are: only what is there counts.
        let mut b = boot;
        b[40..48].fill(0xFF);
        assert_eq!(Volume::of(&b, len).unwrap().total, len / 4096);
    }

    #[test]
    fn a_torn_record_is_no_record() {
        let mut b = crate::made_up::a_record();
        let mut torn = b.clone();
        torn[1022] ^= 1;
        assert!(fix(&mut torn).is_none());
        assert!(fix(&mut b).is_some());
        for at in [0, 4, 6] {
            let mut b = crate::made_up::a_record();
            b[at..at + 2].fill(0xFF);
            assert!(fix(&mut b).is_none(), "{at}");
        }
    }
}
