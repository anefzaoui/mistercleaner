//! An icon's picture stored as a bitmap: a header, a table of colours when there are 256 or
//! fewer, the pixels, then a mask with a bit for each pixel that is see-through. Rows start at
//! the bottom.

use super::{MOST_SIDE, Pixels, u16_at, u32_at};

#[derive(Clone, Copy, Debug)]
pub struct Header {
    len: usize,
    pub w: u32,
    pub h: u32,
    pub bits: u16,
    /// Colours in the table.
    colours: usize,
    /// The first row is the top one.
    top_first: bool,
    /// The header counts the mask's rows too, as an icon's should.
    masked: bool,
}

impl Header {
    /// A header this reader can use: whole, of a sane size, not packed.
    pub fn of(b: &[u8]) -> Option<Header> {
        let at = |at| u32_at(b, at).ok();
        let len = at(0)? as usize;
        let (w, rows) = (at(4)?, at(8)?.cast_signed());
        let bits = u16_at(b, 14).ok()?;
        let packed = at(16)?;
        if !(40..=124).contains(&len) || packed != 0 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
            return None;
        }
        let masked = rows.unsigned_abs() != w;
        let h = rows.unsigned_abs() / if masked { 2 } else { 1 };
        if !(1..=MOST_SIDE).contains(&w) || !(1..=MOST_SIDE).contains(&h) {
            return None;
        }
        let used = at(32)? as usize;
        let colours = match bits {
            1 | 4 | 8 if used == 0 || used > 1 << bits => 1 << bits,
            _ => used.min(256),
        };
        Some(Header {
            len,
            w,
            h,
            bits,
            colours,
            top_first: rows < 0,
            masked,
        })
    }
}

/// The bytes of a row: whole groups of four.
fn stride(w: usize, bits: usize) -> usize {
    (w * bits).div_ceil(32) * 4
}

fn bit(row: &[u8], x: usize) -> bool {
    row.get(x / 8).is_some_and(|b| b & (0x80 >> (x % 8)) != 0)
}

/// The picture in `b`, none when it is cut short.
pub fn picture(b: &[u8]) -> Option<Pixels> {
    let head = Header::of(b)?;
    let (w, h, bits) = (head.w as usize, head.h as usize, usize::from(head.bits));
    let table = b.get(head.len..head.len + head.colours * 4)?;
    let rows = &b[head.len + table.len()..];
    let wide = stride(w, bits);
    let pixels = rows.get(..wide * h)?;
    // A mask that is missing or cut short hides nothing.
    let mask_wide = stride(w, 1);
    let mask = head
        .masked
        .then(|| rows.get(wide * h..wide * h + mask_wide * h))
        .flatten();
    // With any transparency of its own, a full-colour picture's mask isn't used, as in Windows.
    let alpha = bits == 32 && pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        let y = if head.top_first { y } else { h - 1 - y };
        let row = &pixels[y * wide..(y + 1) * wide];
        let hidden = mask.map(|m| &m[y * mask_wide..(y + 1) * mask_wide]);
        for x in 0..w {
            let of_table = |i: usize| {
                let c = table.get(i * 4..i * 4 + 3).unwrap_or(&[0; 3]);
                [c[2], c[1], c[0]]
            };
            let [r, g, b] = match bits {
                1 => of_table(usize::from(bit(row, x))),
                4 => of_table(usize::from(row[x / 2] >> (4 * (1 - x % 2)) & 15)),
                8 => of_table(row[x].into()),
                16 => {
                    let v = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]);
                    let five = |v: u16| ((v & 31) * 255 / 31) as u8;
                    [five(v >> 10), five(v >> 5), five(v)]
                }
                n => {
                    let at = x * n / 8;
                    [row[at + 2], row[at + 1], row[at]]
                }
            };
            let a = if alpha {
                row[x * 4 + 3]
            } else if hidden.is_some_and(|m| bit(m, x)) {
                // Such a pixel turns what is behind it round when it isn't black. In a two-colour
                // icon those are its lines: drawn dark, as on a light list.
                if bits == 1 && [r, g, b] != [0; 3] {
                    rgba.extend_from_slice(&[0, 0, 0, 255]);
                    continue;
                }
                0
            } else {
                255
            };
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some(Pixels {
        w: head.w,
        h: head.h,
        rgba,
    })
}
