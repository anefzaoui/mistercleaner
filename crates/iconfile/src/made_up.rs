//! Icon files, programs and add-ons made in memory, for tests and the example's pictures: the
//! programs have headers and icon resources and nothing to run.

use std::io::Write;

/// What a picture shows at a pixel: red, green, blue, and how solid it is.
pub type Paint<'a> = &'a dyn Fn(u32, u32) -> [u8; 4];

/// A picture stored as a bitmap in `bits` a pixel, with its mask. With 256 colours or fewer the
/// table has the colours in the order the picture first uses them; those past its end are the last.
pub fn bitmap(side: u32, bits: u16, paint: Paint) -> Vec<u8> {
    let deep = usize::from(bits);
    let mut table: Vec<[u8; 3]> = Vec::new();
    let mut rows = Vec::new();
    let mut mask = Vec::new();
    for y in (0..side).rev() {
        let mut row = vec![0u8; (side as usize * deep).div_ceil(32) * 4];
        let mut hidden = vec![0u8; (side as usize).div_ceil(32) * 4];
        for x in 0..side {
            let [r, g, b, a] = paint(x, y);
            let x = x as usize;
            if a == 0 {
                hidden[x / 8] |= 0x80 >> (x % 8);
            }
            match bits {
                32 => row[x * 4..x * 4 + 4].copy_from_slice(&[b, g, r, a]),
                24 => row[x * 3..x * 3 + 3].copy_from_slice(&[b, g, r]),
                16 => {
                    let five = |v: u8| u16::from(v) * 31 / 255;
                    let v = five(r) << 10 | five(g) << 5 | five(b);
                    row[x * 2..x * 2 + 2].copy_from_slice(&v.to_le_bytes());
                }
                _ => {
                    let c = if a == 0 { [0; 3] } else { [r, g, b] };
                    let at = table.iter().position(|t| *t == c).unwrap_or_else(|| {
                        if table.len() < 1 << deep {
                            table.push(c);
                        }
                        table.len() - 1
                    });
                    row[x * deep / 8] |= (at << (8 - deep - x * deep % 8)) as u8;
                }
            }
        }
        rows.extend(row);
        mask.extend(hidden);
    }
    let mut out = Vec::new();
    for v in [
        40,
        side,
        side * 2,
        1 | u32::from(bits) << 16,
        0,
        0,
        0,
        0,
        0,
        0,
    ] {
        out.extend(v.to_le_bytes());
    }
    if bits <= 8 {
        table.resize(1 << deep, [0; 3]);
        out.extend(table.iter().flat_map(|[r, g, b]| [*b, *g, *r, 0]));
    }
    out.extend(rows);
    out.extend(mask);
    out
}

/// A picture stored as PNG.
pub fn png(side: u32, paint: Paint) -> Vec<u8> {
    let im = image::RgbaImage::from_fn(side, side, |x, y| image::Rgba(paint(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    im.write_to(&mut out, image::ImageFormat::Png)
        .expect("a picture written to memory");
    out.into_inner()
}

/// The first 12 bytes of a list's entry: a picture's size as the list has it.
fn entry(picture: &[u8]) -> Vec<u8> {
    let at = |i: usize| u32::from_le_bytes(picture[i..i + 4].try_into().expect("four bytes"));
    let (side, bits) = if picture.starts_with(&super::PNG) {
        (at(16).swap_bytes(), 32)
    } else {
        (at(4), picture[14])
    };
    let side = u8::try_from(side).unwrap_or(0);
    let mut out = vec![side, side, 0, 0, 1, 0, bits, 0];
    out.extend((picture.len() as u32).to_le_bytes());
    out
}

fn list_head(pictures: usize) -> Vec<u8> {
    vec![0, 0, 1, 0, pictures as u8, 0]
}

/// An icon file of `pictures`.
pub fn ico(pictures: &[Vec<u8>]) -> Vec<u8> {
    let mut out = list_head(pictures.len());
    let mut at = 6 + 16 * pictures.len();
    for p in pictures {
        out.extend(entry(p));
        out.extend((at as u32).to_le_bytes());
        at += p.len();
    }
    out.extend(pictures.concat());
    out
}

/// A folder of the resources: its entries, each a number and what it leads to.
fn folder(entries: &[(u32, u32)]) -> Vec<u8> {
    let mut out = vec![0; 12];
    out.extend(0u16.to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    for (number, to) in entries {
        out.extend(number.to_le_bytes());
        out.extend(to.to_le_bytes());
    }
    out
}

const IN_MEMORY: u32 = 0x1000;
const IN_FILE: u32 = 0x400;

/// A program with `icons`, each with its resource's number and its pictures; `wide`: 64-bit.
pub fn program(icons: &[(u16, Vec<Vec<u8>>)], wide: bool) -> Vec<u8> {
    // The resources' data by kind and number: every picture (3), then every icon's list (14).
    let mut pictures: Vec<(u32, Vec<u8>)> = Vec::new();
    let mut lists: Vec<(u32, Vec<u8>)> = Vec::new();
    for (number, stored) in icons {
        let mut list = list_head(stored.len());
        for p in stored {
            pictures.push((pictures.len() as u32 + 1, p.clone()));
            list.extend(entry(p));
            list.extend((pictures.len() as u16).to_le_bytes());
        }
        lists.push(((*number).into(), list));
    }
    let kinds = [(3u32, pictures), (14, lists)];
    // The top folder; a folder of numbers for each kind; a folder of one language and the data's
    // entry for each resource; the data.
    const HIGH: u32 = 0x8000_0000;
    let folder_len = |n: usize| 16 + 8 * n as u32;
    let all: usize = kinds.iter().map(|k| k.1.len()).sum();
    let mut kind_at = folder_len(kinds.len());
    let mut one_at = kind_at + kinds.iter().map(|k| folder_len(k.1.len())).sum::<u32>();
    let mut data_at = one_at + all as u32 * (folder_len(1) + 16);
    let (mut top, mut seconds) = (Vec::new(), Vec::new());
    let (mut ones, mut data) = (Vec::new(), Vec::new());
    for (kind, resources) in &kinds {
        top.push((*kind, HIGH | kind_at));
        kind_at += folder_len(resources.len());
        let mut numbers = Vec::new();
        for (number, bytes) in resources {
            numbers.push((*number, HIGH | one_at));
            ones.extend(folder(&[(0x409, one_at + folder_len(1))]));
            for v in [IN_MEMORY + data_at, bytes.len() as u32, 0, 0] {
                ones.extend(v.to_le_bytes());
            }
            one_at += folder_len(1) + 16;
            data.extend(bytes);
            data.resize(data.len().next_multiple_of(4), 0);
            data_at += (bytes.len() as u32).next_multiple_of(4);
        }
        seconds.extend(folder(&numbers));
    }
    let resources = [folder(&top), seconds, ones, data].concat();
    let len = resources.len() as u32;
    let filled = len.next_multiple_of(0x200);

    let mut out = b"MZ".to_vec();
    out.resize(0x3c, 0);
    out.extend(0x40u32.to_le_bytes());
    out.extend(b"PE\0\0");
    let machine: u16 = if wide { 0x8664 } else { 0x14c };
    let optional: u16 = if wide { 240 } else { 224 };
    out.extend(machine.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend([0; 12]);
    out.extend(optional.to_le_bytes());
    out.extend(0x0102u16.to_le_bytes());
    let mut o = vec![0u8; optional.into()];
    let mut put = |at: usize, b: &[u8]| o[at..at + b.len()].copy_from_slice(b);
    put(0, &(if wide { 0x20bu16 } else { 0x10b }).to_le_bytes());
    put(if wide { 24 } else { 28 }, &0x40_0000u32.to_le_bytes());
    put(32, &0x1000u32.to_le_bytes());
    put(36, &0x200u32.to_le_bytes());
    put(40, &6u16.to_le_bytes());
    put(48, &6u16.to_le_bytes());
    let end = IN_MEMORY + len.next_multiple_of(0x1000);
    put(56, &end.to_le_bytes());
    put(60, &IN_FILE.to_le_bytes());
    put(68, &2u16.to_le_bytes());
    let tables = if wide { 112 } else { 96 };
    put(tables - 4, &16u32.to_le_bytes());
    put(tables + 16, &IN_MEMORY.to_le_bytes());
    put(tables + 20, &len.to_le_bytes());
    out.extend(o);
    out.extend(b".rsrc\0\0\0");
    for v in [len, IN_MEMORY, filled, IN_FILE, 0, 0, 0, 0x4000_0040] {
        out.extend(v.to_le_bytes());
    }
    out.resize(IN_FILE as usize, 0);
    out.extend(resources);
    out.resize((IN_FILE + filled) as usize, 0);
    out
}

/// A zip file of `files`: names and bytes, each packed or stored as it is.
pub fn zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, bytes, pack) in files {
        let data = if *pack {
            let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
            z.write_all(bytes).expect("packed in memory");
            z.finish().expect("packed in memory")
        } else {
            bytes.to_vec()
        };
        // From the version needed to the lengths of the name and the extras: the same in both.
        let mut same = 20u16.to_le_bytes().to_vec();
        same.extend([0, 0, if *pack { 8 } else { 0 }, 0, 0, 0, 0, 0]);
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        for v in [crc.sum(), data.len() as u32, bytes.len() as u32] {
            same.extend(v.to_le_bytes());
        }
        same.extend((name.len() as u16).to_le_bytes());
        same.extend([0, 0]);
        list.extend(b"PK\x01\x02\x14\0");
        list.extend(&same);
        list.extend([0; 10]);
        list.extend((out.len() as u32).to_le_bytes());
        list.extend(name.as_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&same);
        out.extend(name.as_bytes());
        out.extend(data);
    }
    let (at, n) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([n, n].concat());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    out
}
