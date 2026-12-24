//! Reads the picture a program carries as its icon: from an icon file (`.ico`), a program or
//! library (`.exe`, `.dll`, `.mun`: their icon resources), or a Firefox add-on (`.xpi`).
//!
//! The files come from anywhere, and Mister Cleaner may run as administrator, so nothing they say
//! is believed: every place and size is checked against the file's real length before anything is
//! read or kept, and one icon costs at most [`MOST_READ`] bytes of reading. A file is never read
//! whole. There is no `unsafe` and no call to Windows here.
//!
//! A file usually holds its icon at several sizes. [`icon`] gives the one that looks best at the
//! size asked: that very size when it is there, else one to be made smaller, twice as large or
//! more when there is one (reduced by less, thin lines go soft). A picture is only ever made
//! larger when the file has nothing larger.

use std::cmp::Reverse;
use std::io::{Read, Seek, SeekFrom};

pub mod addon;
mod dib;
#[cfg(any(test, feature = "made-up"))]
pub mod made_up;
mod pe;
mod pixels;

pub use pixels::{Pixels, fit, png, png_size};

/// The most bytes read from a file for one icon.
pub const MOST_READ: u64 = 16 << 20;
/// The largest stored picture read, in bytes: 256 x 256 in full colour is 270 KB.
const MOST_PICTURE: u64 = 4 << 20;
/// The longest side of a picture that is unpacked. Icons end at 256.
pub const MOST_SIDE: u32 = 1024;
/// The most sizes of one icon looked at. Real ones have about ten.
const MOST_SIZES: usize = 128;

/// Why a file gave no icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoIcon {
    /// Neither an icon file nor a 32-bit or 64-bit program: another reader may know it.
    OtherKind,
    /// A good file without that icon.
    NotThere,
    /// Damaged, or it says something impossible of itself, or it couldn't be read.
    Broken,
}

type Res<T> = Result<T, NoIcon>;

/// The icon of `file` that shows best at `px` x `px`, at the size it is stored in ([`fit`] brings
/// it to `px`). `index` is as Windows counts: 0 the first, 1 the second, a negative one the
/// resource with that number. An icon file has one icon, whatever `index` says.
pub fn icon<R: Read + Seek>(file: &mut R, index: i32, px: u32) -> Res<Pixels> {
    let mut bytes = Bytes::new(file)?;
    let start = bytes.up_to(0, 4)?;
    let sizes = if start.starts_with(b"MZ") {
        pe::sizes(&mut bytes, index)?
    } else if start == [0, 0, 1, 0] {
        ico_sizes(&mut bytes)?
    } else {
        return Err(NoIcon::OtherKind);
    };
    // Each stored size as its own picture says it is: the list beside it is often wrong.
    let mut looks: Vec<(Look, Place)> = Vec::new();
    for place in sizes.into_iter().take(MOST_SIZES) {
        let Ok(head) = bytes.up_to(place.at, place.len.min(40)) else {
            continue;
        };
        if let Some(look) = Look::of(&head) {
            looks.push((look, place));
        }
    }
    looks.sort_by_key(|(look, _)| look.rank(px));
    // A damaged picture leaves the next best one its turn.
    for (look, place) in looks {
        let Ok(data) = bytes.at(place.at, place.len) else {
            continue;
        };
        let got = if look.png {
            pixels::png(&data)
        } else {
            dib::picture(&data)
        };
        if let Some(p) = got.filter(Pixels::shows) {
            return Ok(p);
        }
    }
    Err(NoIcon::Broken)
}

/// Where a stored picture is in the file.
#[derive(Clone, Copy, Debug)]
struct Place {
    at: u64,
    len: u64,
}

/// An icon file's sizes.
fn ico_sizes<R: Read + Seek>(bytes: &mut Bytes<R>) -> Res<Vec<Place>> {
    let count = u64::from(u16_at(&bytes.at(4, 2)?, 0)?).min(MOST_SIZES as u64);
    let list = bytes.at(6, count * 16)?;
    list.as_chunks::<16>()
        .0
        .iter()
        .map(|e| {
            Ok(Place {
                at: u32_at(e, 12)?.into(),
                len: u32_at(e, 8)?.into(),
            })
        })
        .collect()
}

/// What a stored picture is, by its own first bytes.
#[derive(Clone, Copy, Debug)]
struct Look {
    side: u32,
    bits: u16,
    png: bool,
}

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

impl Look {
    fn of(head: &[u8]) -> Option<Look> {
        let (w, h, bits, png) = if head.starts_with(&PNG) {
            let side = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
            (side(16)?, side(20)?, 32, true)
        } else {
            let h = dib::Header::of(head)?;
            (h.w, h.h, h.bits, false)
        };
        let fits = |s: u32| (1..=MOST_SIDE).contains(&s);
        (fits(w) && fits(h)).then_some(Look {
            side: w.max(h),
            bits,
            png,
        })
    }

    /// How well it shows at `px`, the best lowest: the size itself; one twice as large or more,
    /// the smallest of those; one larger; all in full colour, then the same with few colours; only
    /// then one that has to be made larger, the largest.
    fn rank(&self, px: u32) -> (u8, u32, Reverse<u16>) {
        let side = self.side;
        let few = if self.bits < 24 { 3 } else { 0 };
        let (class, by) = if side == px {
            (few, 0)
        } else if side >= px.saturating_mul(2) {
            (few + 1, side)
        } else if side > px {
            (few + 2, MOST_SIDE - side)
        } else {
            (6 + few / 3, MOST_SIDE - side)
        };
        (class, by, Reverse(self.bits))
    }
}

/// A file read in pieces, each checked against its length first, [`MOST_READ`] bytes in all.
struct Bytes<'a, R> {
    from: &'a mut R,
    len: u64,
    left: u64,
}

impl<'a, R: Read + Seek> Bytes<'a, R> {
    fn new(from: &'a mut R) -> Res<Bytes<'a, R>> {
        let len = from.seek(SeekFrom::End(0)).map_err(|_| NoIcon::Broken)?;
        Ok(Bytes {
            from,
            len,
            left: MOST_READ,
        })
    }

    /// The `len` bytes at `at`, all of them there.
    fn at(&mut self, at: u64, len: u64) -> Res<Vec<u8>> {
        let end = at.checked_add(len).ok_or(NoIcon::Broken)?;
        if end > self.len || len > MOST_PICTURE || len > self.left {
            return Err(NoIcon::Broken);
        }
        self.left -= len;
        let mut out = vec![0; usize::try_from(len).map_err(|_| NoIcon::Broken)?];
        self.from
            .seek(SeekFrom::Start(at))
            .and_then(|_| self.from.read_exact(&mut out))
            .map_err(|_| NoIcon::Broken)?;
        Ok(out)
    }

    /// The `len` bytes at `at`, or as many as there are.
    fn up_to(&mut self, at: u64, len: u64) -> Res<Vec<u8>> {
        self.at(at, len.min(self.len.saturating_sub(at)))
    }
}

fn u16_at(b: &[u8], at: usize) -> Res<u16> {
    let b = b.get(at..).and_then(|b| b.first_chunk());
    b.map(|b| u16::from_le_bytes(*b)).ok_or(NoIcon::Broken)
}

fn u32_at(b: &[u8], at: usize) -> Res<u32> {
    let b = b.get(at..).and_then(|b| b.first_chunk());
    b.map(|b| u32::from_le_bytes(*b)).ok_or(NoIcon::Broken)
}

#[cfg(test)]
mod tests;
