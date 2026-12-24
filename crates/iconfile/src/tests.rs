use std::io::Cursor;

use super::made_up::{self, bitmap, ico, png, program, zip};
use super::*;

/// One colour all over, so a test can tell which stored picture it was given.
fn plain(c: [u8; 4]) -> impl Fn(u32, u32) -> [u8; 4] {
    move |_, _| c
}

/// Four quarters: red, green, blue, and nothing.
fn quarters(side: u32) -> impl Fn(u32, u32) -> [u8; 4] {
    move |x, y| match (x < side / 2, y < side / 2) {
        (true, true) => [255, 0, 0, 255],
        (false, true) => [0, 255, 0, 255],
        (true, false) => [0, 0, 255, 255],
        (false, false) => [0, 0, 0, 0],
    }
}

fn read(file: &[u8], index: i32, px: u32) -> Res<Pixels> {
    icon(&mut Cursor::new(file), index, px)
}

fn at(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * p.w + x) * 4) as usize;
    p.rgba[i..i + 4].try_into().unwrap()
}

/// Whether `p` shows [`quarters`], the right way up.
fn shows_quarters(p: &Pixels, what: &str) {
    let paint = quarters(p.w);
    for (x, y) in [(0, 0), (p.w - 1, 0), (0, p.h - 1), (p.w - 1, p.h - 1)] {
        let want = paint(x, y);
        let got = at(p, x, y);
        if want[3] == 0 {
            assert_eq!(got[3], 0, "{what} at {x}, {y}");
        } else {
            assert_eq!(got, want, "{what} at {x}, {y}");
        }
    }
}

#[test]
fn every_way_a_picture_is_stored_reads_back() {
    for side in [16, 24, 33, 48] {
        let paint = quarters(side);
        for bits in [4, 8, 16, 24, 32] {
            let file = ico(&[bitmap(side, bits, &paint)]);
            let p = read(&file, 0, side).unwrap();
            assert_eq!((p.w, p.h), (side, side), "{bits} bits");
            shows_quarters(&p, &format!("{side} px in {bits} bits"));
        }
        shows_quarters(&read(&ico(&[png(side, &paint)]), 0, side).unwrap(), "png");
    }
}

#[test]
fn a_two_colour_picture_reads_back() {
    let paint = |x: u32, y: u32| match (x + y) % 3 {
        0 => [255, 255, 255, 255],
        1 => [0, 0, 0, 255],
        _ => [0, 0, 0, 0],
    };
    let p = read(&ico(&[bitmap(32, 1, &paint)]), 0, 32).unwrap();
    for y in 0..32 {
        for x in 0..32 {
            assert_eq!(at(&p, x, y), paint(x, y), "{x}, {y}");
        }
    }
}

/// See-through edges stay so, and their colour isn't darkened.
#[test]
fn half_solid_pixels_keep_their_colour() {
    let c = [200, 100, 50, 128];
    for stored in [bitmap(16, 32, &plain(c)), png(16, &plain(c))] {
        assert_eq!(at(&read(&ico(&[stored]), 0, 16).unwrap(), 3, 3), c);
    }
}

/// A picture's side as told by its colour: each size has its own.
fn side_given(sides: &[(u32, u16)], px: u32) -> (u32, u8) {
    let stored: Vec<Vec<u8>> = sides
        .iter()
        .map(|&(side, bits)| {
            let c = [bits as u8, 0, 0, 255];
            if side >= 256 {
                png(side, &plain(c))
            } else {
                bitmap(side, bits, &plain(c))
            }
        })
        .collect();
    let p = read(&ico(&stored), 0, px).unwrap();
    (p.w, at(&p, 0, 0)[0])
}

#[test]
fn the_size_that_shows_best_is_taken() {
    let usual = [(16, 32), (24, 32), (32, 32), (48, 32), (256, 32)];
    // A list's icon (16 points) and a large one (32) at 100, 125, 150, 200 and 250 %.
    for (px, side) in [
        (16, 16),
        (20, 48),
        (24, 24),
        (32, 32),
        (40, 256),
        (48, 48),
        (64, 256),
        (80, 256),
    ] {
        assert_eq!(side_given(&usual, px).0, side, "at {px} px");
    }
    // Nothing twice as large: the largest there is.
    assert_eq!(side_given(&[(16, 32), (24, 32), (32, 32)], 20).0, 32);
    // Nothing larger at all: the largest, to be made larger.
    assert_eq!(side_given(&[(16, 32), (32, 32)], 64).0, 32);
    // Full colour before few colours, of the size itself too; few colours before too small.
    assert_eq!(side_given(&[(32, 8), (48, 32)], 32), (48, 32));
    assert_eq!(side_given(&[(32, 4), (32, 8), (32, 32)], 32), (32, 32));
    assert_eq!(side_given(&[(32, 4), (32, 8)], 32), (32, 8));
    assert_eq!(side_given(&[(16, 32), (48, 8)], 48), (48, 8));
}

#[test]
fn a_programs_icons_are_found_by_place_and_by_number() {
    let one = |c: [u8; 4]| vec![bitmap(32, 32, &plain(c)), png(256, &plain(c))];
    let (red, green, blue) = ([255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]);
    let icons = [(7, one(red)), (101, one(green)), (32512, one(blue))];
    for wide in [false, true] {
        let file = program(&icons, wide);
        for (index, want) in [
            (0, red),
            (1, green),
            (2, blue),
            (-7, red),
            (-101, green),
            (-32512, blue),
        ] {
            for (px, side) in [(32, 32), (128, 256)] {
                let p = read(&file, index, px).unwrap();
                assert_eq!((p.w, at(&p, 5, 5)), (side, want), "{index} at {px}, {wide}");
            }
        }
        for index in [3, -8, i32::MAX, i32::MIN] {
            assert_eq!(read(&file, index, 32), Err(NoIcon::NotThere), "{index}");
        }
    }
}

#[test]
fn a_file_without_an_icon_says_why() {
    assert_eq!(read(b"", 0, 16), Err(NoIcon::OtherKind));
    assert_eq!(read(b"just a text", 0, 16), Err(NoIcon::OtherKind));
    let mut dos = b"MZ".to_vec();
    dos.resize(0x3c, 0);
    dos.extend(0x40u32.to_le_bytes());
    dos.extend(b"NE and more of an old program of 16 bits");
    assert_eq!(read(&dos, 0, 16), Err(NoIcon::OtherKind));
    assert_eq!(read(&program(&[], true), 0, 16), Err(NoIcon::NotThere));
    assert_eq!(read(b"MZ", 0, 16), Err(NoIcon::Broken));
    assert_eq!(read(&ico(&[]), 0, 16), Err(NoIcon::Broken));
    // All of it see-through: nothing to show.
    let empty = ico(&[png(16, &plain([0; 4]))]);
    assert_eq!(read(&empty, 0, 16), Err(NoIcon::Broken));
}

/// A damaged picture gives its place to the next best one.
#[test]
fn one_damaged_picture_leaves_the_others() {
    let mut torn = png(32, &plain([1, 2, 3, 255]));
    let half = torn.len() / 2;
    torn[half..].fill(0xff);
    let file = ico(&[torn, bitmap(48, 32, &plain([9, 9, 9, 255]))]);
    assert_eq!(read(&file, 0, 32).unwrap().w, 48);
}

/// What it says of itself is never believed: sizes past its end, or past what an icon has.
#[test]
fn a_picture_too_large_to_be_an_icon_is_not_unpacked() {
    let mut huge = png(16, &plain([1, 2, 3, 255]));
    huge[16..24].copy_from_slice(&[0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff]);
    assert_eq!(read(&ico(&[huge]), 0, 16), Err(NoIcon::Broken));
    let long = png(MOST_SIDE + 1, &plain([1, 2, 3, 255]));
    assert_eq!(read(&ico(&[long]), 0, 16), Err(NoIcon::Broken));
    let mut wide = bitmap(16, 32, &plain([1, 2, 3, 255]));
    wide[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(read(&ico(&[wide]), 0, 16), Err(NoIcon::Broken));
    // Its place, and its length, past the end of the file.
    for field in [14, 18] {
        let mut file = ico(&[bitmap(16, 32, &plain([1, 2, 3, 255]))]);
        file[field..field + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&file, 0, 16), Err(NoIcon::Broken), "{field}");
    }
}

/// A file as long as it says, all of it zeros past what was made: no such file has to exist.
struct Endless {
    start: Vec<u8>,
    len: u64,
    at: u64,
    read: u64,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = (buf.len() as u64).min(self.len.saturating_sub(self.at)) as usize;
        for (i, b) in buf[..n].iter_mut().enumerate() {
            *b = self.start.get(self.at as usize + i).copied().unwrap_or(0);
        }
        self.at += n as u64;
        self.read += n as u64;
        Ok(n)
    }
}

impl Seek for Endless {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::End(_) => self.len,
            SeekFrom::Current(n) => self.at.saturating_add_signed(n),
        };
        Ok(self.at)
    }
}

/// However large the file and whatever it asks for, no more than the limit is read of it.
#[test]
fn a_huge_file_costs_no_more_than_the_limit() {
    // An icon file that says it has 65,535 pictures of 4 MB each, all of them empty.
    let mut start = vec![0, 0, 1, 0, 0xff, 0xff];
    for _ in 0..200 {
        start.extend([0, 0, 0, 0, 1, 0, 32, 0]);
        start.extend(((4u32) << 20).to_le_bytes());
        start.extend(0x1000u32.to_le_bytes());
    }
    // Each looks like a good picture by its header.
    start.resize(0x1000, 0);
    start.extend(&png(256, &plain([1, 2, 3, 255]))[..40]);
    let mut file = Endless {
        start,
        len: 1 << 40,
        at: 0,
        read: 0,
    };
    assert_eq!(icon(&mut file, 0, 16), Err(NoIcon::Broken));
    assert!(file.read <= MOST_READ, "{}", file.read);
    assert!(
        file.read > 1 << 20,
        "the pictures were tried: {}",
        file.read
    );
}

/// Folders that lead back to themselves end the search.
#[test]
fn resources_that_lead_in_a_circle_end() {
    let good = program(&[(1, vec![bitmap(16, 32, &plain([1, 2, 3, 255]))])], true);
    let top = 0x400;
    for entry in [16, 24] {
        let mut file = good.clone();
        file[top + entry + 4..top + entry + 8].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        assert!(read(&file, 0, 16).is_err(), "{entry}");
    }
}

/// Small, repeatable numbers that look random (xorshift).
fn next(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Files damaged in every way a few thousand times: an answer each time, never a panic, and
/// never a picture larger than the limit.
#[test]
fn a_damaged_file_never_panics() {
    let paint = quarters(32);
    let stored = vec![
        bitmap(16, 8, &paint),
        bitmap(32, 32, &paint),
        png(32, &paint),
    ];
    let icons = [(1, stored.clone()), (2, stored.clone())];
    let addon = zip(&[
        ("manifest.json", br#"{"icons":{"32":"a.png"}}"#, true),
        ("a.png", &png(32, &paint), true),
    ]);
    let files = [
        ico(&stored),
        program(&icons, false),
        program(&icons, true),
        addon,
    ];
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    let mut read_well = 0;
    for file in &files {
        for _ in 0..3000 {
            let mut bad = file.clone();
            for _ in 0..1 + next(&mut seed) % 4 {
                // Headers and lists more often than pixels: the first KB and a half.
                let reach = if next(&mut seed).is_multiple_of(4) {
                    bad.len()
                } else {
                    bad.len().min(1536)
                };
                let i = (next(&mut seed) % reach as u64) as usize;
                bad[i] = match next(&mut seed) % 4 {
                    0 => 0xff,
                    1 => 0,
                    2 => bad[i] ^ 0x80,
                    _ => next(&mut seed) as u8,
                };
            }
            if next(&mut seed).is_multiple_of(8) {
                bad.truncate((next(&mut seed) % bad.len() as u64) as usize);
            }
            let index = (next(&mut seed) % 5) as i32 - 2;
            let got = [
                read(&bad, index, 32),
                addon::icon(&mut Cursor::new(&bad), 32),
            ];
            for p in got.into_iter().flatten() {
                assert!(p.w <= MOST_SIDE && p.h <= MOST_SIDE);
                assert_eq!(p.rgba.len(), (p.w * p.h * 4) as usize);
                read_well += 1;
            }
        }
    }
    assert!(read_well > 0, "some of them still give their icon");
}

// ---- Add-ons. ----

fn addon_icon(files: &[(&str, &[u8], bool)], px: u32) -> Res<Pixels> {
    addon::icon(&mut Cursor::new(zip(files)), px)
}

#[test]
fn a_manifest_names_the_picture_nearest_the_size() {
    let text = r#"{"icons":{"16":"a.png","48":"b.png","96":"c.svg","128":"d.png"}}"#;
    let all = |px| addon::named(text, px).join(" ");
    assert_eq!(all(16), "a.png b.png d.png");
    assert_eq!(all(20), "b.png d.png a.png");
    assert_eq!(all(64), "d.png b.png a.png");
    assert_eq!(all(256), "d.png b.png a.png");
    let button = "\u{feff}{\"browser_action\":{\"default_icon\":\"/x.png\"}}";
    assert_eq!(addon::named(button, 16), ["/x.png"]);
    for none in [
        "",
        "[]",
        "{}",
        r#"{"icons":{"16":5}}"#,
        r#"{"icons":{"9":"a.svg"}}"#,
    ] {
        assert!(addon::named(none, 16).is_empty(), "{none}");
    }
}

#[test]
fn an_addons_icon_comes_out_of_its_package() {
    let (small, large) = (
        png(16, &plain([1, 1, 1, 255])),
        png(64, &plain([2, 2, 2, 255])),
    );
    let manifest = br#"{"icons":{"16":"i/s.png","64":"/i/l.png"}}"#;
    for pack in [false, true] {
        let files: [(&str, &[u8], bool); 3] = [
            ("i/s.png", &small, pack),
            ("manifest.json", manifest, pack),
            ("i/l.png", &large, pack),
        ];
        assert_eq!(addon_icon(&files, 16).unwrap().w, 16);
        assert_eq!(addon_icon(&files, 20).unwrap().w, 64);
        // The one that fits isn't there: the other one.
        assert_eq!(addon_icon(&files[..2], 20).unwrap().w, 16);
        assert_eq!(addon_icon(&files[1..2], 20), Err(NoIcon::NotThere));
        assert_eq!(addon_icon(&files[..1], 20), Err(NoIcon::NotThere));
    }
    assert_eq!(
        addon::icon(&mut Cursor::new(b"no package"), 16),
        Err(NoIcon::OtherKind)
    );
}

/// A few packed bytes that unpack to hundreds of megabytes stop at the limit.
#[test]
fn a_package_that_unpacks_without_end_is_refused() {
    let bomb = vec![b' '; addon::MOST_MANIFEST as usize + 1];
    assert_eq!(
        addon_icon(&[("manifest.json", &bomb, true)], 16),
        Err(NoIcon::Broken)
    );
}

// ---- The size asked. ----

#[test]
fn a_picture_is_brought_to_the_size_asked() {
    for px in [16, 20, 24, 32, 40] {
        let p = fit(made_up_pixels(256), px);
        assert_eq!((p.w, p.h), (px, px));
        shows_quarters(&p, &format!("256 to {px} px"));
    }
}

fn made_up_pixels(side: u32) -> Pixels {
    let paint = made_up::png(side, &quarters(side));
    pixels::png(&paint).unwrap()
}
