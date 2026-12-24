//! Which clusters are in use now, by the file system's own account: NTFS' and exFAT's bitmap, FAT32's
//! table. Read a stretch at a time; each stretch's sum is kept, so that counting a file's clusters
//! costs two stretches at most however long the file says it is.

use std::collections::HashMap;
use std::io::{Read, Seek};

use crate::disk::{Disk, Piece, Stream};

/// How many clusters a stretch has, and how many stretches are kept whole.
const STRETCH: u64 = 32_768;
const KEPT: usize = 16;

#[derive(Clone, Debug)]
pub enum Account {
    /// A bit for each cluster, the lowest bit first.
    Bitmap { pieces: Vec<Piece>, valid: u64 },
    /// FAT32's table from the entry of the first cluster on: 0 is free.
    Table { at: u64 },
    /// There is no file system to say.
    AllFree,
}

/// The part of a volume that holds files, in clusters counted from 0.
#[derive(Clone, Debug)]
pub struct Space {
    /// Where cluster 0 starts on the disk.
    pub heap: u64,
    /// A cluster's size, never 0.
    pub cluster: u64,
    pub total: u64,
    account: Account,
    sums: HashMap<u64, u32>,
    /// The stretches read last, the newest at the end, a bit for each cluster.
    kept: Vec<(u64, Vec<u8>)>,
}

impl Space {
    pub fn new(heap: u64, cluster: u64, total: u64, account: Account) -> Space {
        Space {
            heap,
            cluster,
            total,
            account,
            sums: HashMap::new(),
            kept: Vec::new(),
        }
    }

    /// Where cluster `c` starts on the disk; none past the last one.
    pub fn at(&self, c: u64) -> Option<u64> {
        let at = c.checked_mul(self.cluster)?.checked_add(self.heap)?;
        (c < self.total).then_some(at)
    }

    /// `count` clusters from `first` as a piece; none when one of them isn't there.
    pub fn piece(&self, first: u64, count: u64) -> Option<Piece> {
        let last = first.checked_add(count.checked_sub(1)?)?;
        self.at(last)?;
        Some(Piece {
            at: self.at(first),
            len: count.checked_mul(self.cluster)?,
        })
    }

    /// The clusters a file of `size` bytes takes.
    pub fn clusters(&self, size: u64) -> u64 {
        size.div_ceil(self.cluster)
    }

    /// Whether cluster `c` is in use. One that can't be told counts as in use.
    pub fn is_used<R: Read + Seek>(&mut self, disk: &mut Disk<R>, c: u64) -> bool {
        if c >= self.total {
            return true;
        }
        let bits = self.stretch(disk, c / STRETCH);
        let i = (c % STRETCH) as usize;
        bits[i / 8] >> (i % 8) & 1 == 1
    }

    /// How many of `count` clusters from `first` are in use.
    pub fn used<R: Read + Seek>(&mut self, disk: &mut Disk<R>, first: u64, count: u64) -> u64 {
        let end = first.saturating_add(count).min(self.total);
        // What isn't on the drive is no free place.
        let mut used = first.saturating_add(count) - end.max(first);
        let mut c = first;
        while c < end {
            let (no, within) = (c / STRETCH, c % STRETCH);
            let n = (STRETCH - within).min(end - c);
            used += if n == STRETCH {
                self.sum(disk, no)
            } else {
                let bits = self.stretch(disk, no);
                let one = |i: &u64| bits[*i as usize / 8] >> (i % 8) & 1 == 1;
                (within..within + n).filter(one).count() as u64
            };
            c += n;
        }
        used
    }

    /// The first cluster in use from `c` on, `most` clusters further at most.
    pub fn free_until<R: Read + Seek>(&mut self, disk: &mut Disk<R>, c: u64, most: u64) -> u64 {
        let end = c.saturating_add(most).min(self.total);
        let mut c = c;
        while c < end && !self.is_used(disk, c) {
            c += 1;
        }
        c
    }

    fn sum<R: Read + Seek>(&mut self, disk: &mut Disk<R>, no: u64) -> u64 {
        if let Some(n) = self.sums.get(&no) {
            return u64::from(*n);
        }
        let n = self.stretch(disk, no).iter().map(|b| b.count_ones()).sum();
        self.sums.insert(no, n);
        u64::from(n)
    }

    /// Stretch `no`, a bit for each cluster.
    fn stretch<R: Read + Seek>(&mut self, disk: &mut Disk<R>, no: u64) -> &[u8] {
        if let Some(i) = self.kept.iter().position(|k| k.0 == no) {
            let last = self.kept.len() - 1;
            self.kept[i..].rotate_left(1);
            return &self.kept[last].1;
        }
        // Used until the disk says otherwise: nothing is called free that couldn't be read.
        let mut bits = vec![0xFF; (STRETCH / 8) as usize];
        // The last stretch may have fewer clusters, and the file system's account end with it.
        let there = self.total.saturating_sub(no * STRETCH).min(STRETCH);
        match &self.account {
            Account::Bitmap { pieces, valid } => {
                let n = there.div_ceil(8) as usize;
                let mut read = vec![0; n];
                let mut s = Stream::new(pieces, *valid);
                let at = no * STRETCH / 8;
                let known = at + n as u64 <= *valid;
                if known && s.read(disk, at, &mut read).is_ok() {
                    bits[..n].copy_from_slice(&read);
                }
            }
            Account::AllFree => bits.fill(0),
            Account::Table { at } => {
                let mut table = vec![0; there as usize * 4];
                if disk.read(at + no * STRETCH * 4, &mut table).is_ok() {
                    for (i, e) in table.as_chunks::<4>().0.iter().enumerate() {
                        if u32::from_le_bytes(*e) & 0x0FFF_FFFF == 0 {
                            bits[i / 8] &= !(1 << (i % 8));
                        }
                    }
                }
            }
        }
        if self.kept.len() == KEPT {
            self.kept.remove(0);
        }
        self.kept.push((no, bits));
        &self.kept[self.kept.len() - 1].1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn disk(bytes: Vec<u8>) -> Disk<Cursor<Vec<u8>>> {
        Disk::new(Cursor::new(bytes)).unwrap()
    }

    fn bitmap(bytes: usize) -> Account {
        let piece = Piece {
            at: Some(0),
            len: bytes as u64,
        };
        Account::Bitmap {
            pieces: vec![piece],
            valid: bytes as u64,
        }
    }

    #[test]
    fn counting_a_stretch_or_a_part_gives_the_same() {
        let bytes: Vec<u8> = (0..20_000u32).map(|i| (i * 37 % 256) as u8).collect();
        let total = 159_990;
        let set = |c: u64| bytes[c as usize / 8] >> (c % 8) & 1 == 1;
        let mut d = disk(bytes.clone());
        let mut s = Space::new(0, 512, total, bitmap(bytes.len()));
        for (first, count) in [(0, total), (5, 70_000), (32_768, 32_768), (159_000, 990)] {
            let one_by_one = (first..first + count).filter(|c| set(*c)).count() as u64;
            assert_eq!(s.used(&mut d, first, count), one_by_one, "{first}+{count}");
        }
        assert_eq!(s.is_used(&mut d, 1), set(1));
        // What isn't there is never free.
        assert!(s.is_used(&mut d, total));
        assert_eq!(s.used(&mut d, total, 7), 7);
        assert_eq!(s.used(&mut d, u64::MAX - 1, 1), 1);
    }

    #[test]
    fn what_cant_be_read_counts_as_used() {
        let mut s = Space::new(0, 512, 100, bitmap(4));
        let mut d = disk(vec![0; 4]);
        assert_eq!(s.used(&mut d, 0, 100), 100);
        let mut s = Space::new(0, 512, 100, Account::Table { at: 0 });
        assert_eq!(s.used(&mut d, 0, 100), 100);
    }

    #[test]
    fn a_table_entry_of_zero_is_free() {
        let entries = [0u32, 5, 0xF000_0000, 0x0FFF_FFFF, 0];
        let bytes = entries.iter().flat_map(|e| e.to_le_bytes()).collect();
        let mut d = disk(bytes);
        let mut s = Space::new(0, 512, 5, Account::Table { at: 0 });
        let used: Vec<bool> = (0..5).map(|c| s.is_used(&mut d, c)).collect();
        assert_eq!(used, [false, true, false, true, false]);
        assert_eq!(s.free_until(&mut d, 2, 9), 3);
        assert_eq!(s.free_until(&mut d, 4, 9), 5);
    }

    #[test]
    fn a_piece_lies_inside() {
        let s = Space::new(1000, 512, 10, bitmap(2));
        let last = s.piece(8, 2).unwrap();
        assert_eq!((last.at, last.len), (Some(1000 + 8 * 512), 1024));
        assert_eq!(s.piece(8, 3), None);
        assert_eq!(s.piece(8, 0), None);
        assert_eq!(s.piece(u64::MAX, 2), None);
        assert_eq!(s.at(10), None);
    }
}
