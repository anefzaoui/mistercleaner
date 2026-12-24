//! Reading: the disk itself, and a file's bytes from the pieces it lies in.

use std::io::{self, ErrorKind, Read, Seek, SeekFrom};

/// What is read at once, and kept: whole blocks at whole multiples, as a drive opened raw asks for.
const BLOCK: usize = 64 << 10;
/// How many blocks are kept.
const KEPT: usize = 32;
/// What is asked for on its own where a whole block can't be read.
const SMALL: u64 = 4096;

/// A disk that is searched. It has no way to write.
pub struct Disk<R> {
    source: R,
    len: u64,
    kept: Vec<Block>,
    clock: u64,
    unreadable: u64,
}

struct Block {
    no: u64,
    used: u64,
    bytes: Vec<u8>,
}

impl<R: Read + Seek> Disk<R> {
    /// A disk as long as `source` says.
    pub fn new(mut source: R) -> io::Result<Disk<R>> {
        let len = source.seek(SeekFrom::End(0))?;
        Ok(Disk::with_len(source, len))
    }

    /// A disk whose length the caller knows: a drive opened raw doesn't say it by seeking.
    pub fn with_len(source: R, len: u64) -> Disk<R> {
        Disk {
            source,
            len,
            kept: Vec::new(),
            clock: 0,
            unreadable: 0,
        }
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many reads failed.
    pub fn unreadable(&self) -> u64 {
        self.unreadable
    }

    /// Fills `buf` from byte `at`; an error when a part of it is past the end or can't be read.
    pub fn read(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = at.checked_add(buf.len() as u64);
        if end.is_none_or(|end| end > self.len) {
            return Err(ErrorKind::UnexpectedEof.into());
        }
        let mut done = 0;
        while done < buf.len() {
            let now = at + done as u64;
            let (no, within) = (now / BLOCK as u64, (now % BLOCK as u64) as usize);
            let n = (BLOCK - within).min(buf.len() - done);
            let part = &mut buf[done..done + n];
            match self.block(no) {
                Ok(b) => part.copy_from_slice(&b[within..within + n]),
                Err(_) => {
                    if let Err(e) = self.around(now, part) {
                        self.unreadable += 1;
                        return Err(e);
                    }
                }
            }
            done += n;
        }
        Ok(())
    }

    /// Block `no`, kept or read now.
    fn block(&mut self, no: u64) -> io::Result<&[u8]> {
        self.clock += 1;
        let i = match self.kept.iter().position(|b| b.no == no) {
            Some(i) => i,
            None => {
                let at = no * BLOCK as u64;
                let mut bytes = if self.kept.len() < KEPT {
                    Vec::new()
                } else {
                    let oldest = (0..KEPT).min_by_key(|i| self.kept[*i].used).unwrap_or(0);
                    self.kept.swap_remove(oldest).bytes
                };
                bytes.resize((self.len - at).min(BLOCK as u64) as usize, 0);
                self.source.seek(SeekFrom::Start(at))?;
                self.source.read_exact(&mut bytes)?;
                self.kept.push(Block { no, used: 0, bytes });
                self.kept.len() - 1
            }
        };
        self.kept[i].used = self.clock;
        Ok(&self.kept[i].bytes)
    }

    /// Reads only what is around `buf`: a block with one bad sector still gives the others.
    fn around(&mut self, at: u64, buf: &mut [u8]) -> io::Result<()> {
        let from = at / SMALL * SMALL;
        let to = (at + buf.len() as u64)
            .next_multiple_of(SMALL)
            .min(self.len);
        let mut bytes = vec![0; (to - from) as usize];
        self.source.seek(SeekFrom::Start(from))?;
        self.source.read_exact(&mut bytes)?;
        let skip = (at - from) as usize;
        buf.copy_from_slice(&bytes[skip..skip + buf.len()]);
        Ok(())
    }
}

/// A stretch of a file: where it lies on the disk, or nowhere (it reads as zeros).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Piece {
    pub at: Option<u64>,
    pub len: u64,
}

/// Where a file's content is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// Nothing says where it was.
    Unknown,
    /// Inside its own NTFS record.
    Record {
        /// The record's place and size on the disk.
        at: u64,
        size: u32,
        /// The content's place in the record.
        from: u32,
        len: u32,
    },
    /// In whole clusters, in this order. Past the first `valid` bytes it reads as zeros.
    Pieces { pieces: Vec<Piece>, valid: u64 },
}

/// Reads a file's bytes; reading on from where it read last costs no search.
#[derive(Clone, Copy)]
pub struct Stream<'a> {
    pieces: &'a [Piece],
    valid: u64,
    piece: usize,
    /// Where in the file that piece starts.
    start: u64,
}

impl<'a> Stream<'a> {
    pub fn new(pieces: &'a [Piece], valid: u64) -> Stream<'a> {
        Stream {
            pieces,
            valid,
            piece: 0,
            start: 0,
        }
    }

    /// Fills `buf` from the file's byte `at`.
    pub fn read<R: Read + Seek>(
        &mut self,
        disk: &mut Disk<R>,
        at: u64,
        buf: &mut [u8],
    ) -> io::Result<()> {
        if at < self.start {
            (self.piece, self.start) = (0, 0);
        }
        let mut done = 0;
        while done < buf.len() {
            let now = at
                .checked_add(done as u64)
                .ok_or(ErrorKind::UnexpectedEof)?;
            let part = &mut buf[done..];
            if now >= self.valid {
                part.fill(0);
                return Ok(());
            }
            let piece = self.pieces.get(self.piece);
            let piece = piece.ok_or(ErrorKind::UnexpectedEof)?;
            let within = now - self.start;
            if within >= piece.len {
                self.start += piece.len;
                self.piece += 1;
                continue;
            }
            let n = (piece.len - within)
                .min(self.valid - now)
                .min(part.len() as u64) as usize;
            match piece.at {
                Some(at) => {
                    let at = at.checked_add(within).ok_or(ErrorKind::UnexpectedEof)?;
                    disk.read(at, &mut part[..n])?;
                }
                None => part[..n].fill(0),
            }
            done += n;
        }
        Ok(())
    }
}

impl crate::Found {
    /// Reads the file's content from byte `at`; how many bytes there were, less than `buf` holds only
    /// at the file's end. What was compressed or encrypted is read as it lies there.
    pub fn read<R: Read + Seek>(
        &self,
        disk: &mut Disk<R>,
        at: u64,
        buf: &mut [u8],
    ) -> io::Result<usize> {
        let left = self.size.saturating_sub(at).min(buf.len() as u64) as usize;
        let buf = &mut buf[..left];
        match &self.place {
            _ if left == 0 => {}
            Place::Unknown => return Err(ErrorKind::NotFound.into()),
            Place::Record {
                at: record,
                size,
                from,
                len,
            } => {
                let whole = crate::ntfs::record_at(disk, *record, *size)?;
                let from = *from as usize;
                let content = whole.get(from..from + *len as usize);
                let part = content.and_then(|c| c.get(at as usize..at as usize + left));
                buf.copy_from_slice(part.ok_or(ErrorKind::InvalidData)?);
            }
            Place::Pieces { pieces, valid } => {
                Stream::new(pieces, *valid).read(disk, at, buf)?;
            }
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A disk that fails wherever byte `bad` is asked for.
    struct Bad(Cursor<Vec<u8>>, u64);

    impl Read for Bad {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let at = self.0.position();
            if (at..at + buf.len() as u64).contains(&self.1) {
                return Err(io::Error::other("bad sector"));
            }
            self.0.read(buf)
        }
    }

    impl Seek for Bad {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }

    fn numbers(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 % 251) as u8).collect()
    }

    #[test]
    fn any_part_reads_as_it_is_and_nothing_past_the_end() {
        let bytes = numbers(300_001);
        let mut disk = Disk::new(Cursor::new(bytes.clone())).unwrap();
        for (at, n) in [(0, 1), (65_535, 2), (65_530, 200_000), (300_000, 1), (7, 0)] {
            let mut buf = vec![0; n];
            disk.read(at as u64, &mut buf).unwrap();
            assert_eq!(buf, bytes[at..at + n], "{n} at {at}");
        }
        assert!(disk.read(300_000, &mut [0; 2]).is_err());
        assert!(disk.read(u64::MAX, &mut [0; 2]).is_err());
        assert_eq!(disk.unreadable(), 0);
    }

    #[test]
    fn a_bad_sector_costs_only_itself() {
        let bytes = numbers(200_000);
        let mut disk = Disk::new(Bad(Cursor::new(bytes.clone()), 70_000)).unwrap();
        let mut buf = [0; 100];
        assert!(disk.read(69_950, &mut buf).is_err());
        assert_eq!(disk.unreadable(), 1);
        disk.read(80_000, &mut buf).unwrap();
        assert_eq!(buf, bytes[80_000..80_100]);
    }

    #[test]
    fn a_file_is_read_across_its_pieces() {
        let bytes = numbers(10_000);
        let mut disk = Disk::new(Cursor::new(bytes.clone())).unwrap();
        let piece = |at, len| Piece { at, len };
        let pieces = [
            piece(Some(5000), 100),
            piece(None, 50),
            piece(Some(10), 100),
        ];
        let mut s = Stream::new(&pieces, 200);
        let mut whole = vec![9; 260];
        s.read(&mut disk, 0, &mut whole).unwrap();
        assert_eq!(whole[..100], bytes[5000..5100]);
        assert_eq!(whole[100..150], [0; 50]);
        assert_eq!(whole[150..200], bytes[10..60]);
        // Never written: zeros, whatever lies there.
        assert_eq!(whole[200..], [0; 60]);
        let mut back = [0; 20];
        s.read(&mut disk, 90, &mut back).unwrap();
        assert_eq!(back, whole[90..110]);
        // Pieces that end before the file does.
        assert!(
            Stream::new(&pieces, 1000)
                .read(&mut disk, 240, &mut [0; 20])
                .is_err()
        );
    }
}
