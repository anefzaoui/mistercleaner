//! Makes three made-up programs, and a sheet that shows their icons as Mister Cleaner reads them:
//! at 16 and 32 points on displays of 100 and 125 % (and 150 to 250 % below them), on a light and a
//! dark background, each pixel shown as a square of four.
//!
//! `cargo run -p mcl-iconfile --features made-up --example sheet -- <folder>` writes `<name>.exe`
//! for each program (headers and icons, nothing to run) and `ours-<name>-<px>.png` for each size.

use std::io::Cursor;
use std::path::Path;

use mcl_iconfile::made_up::{bitmap, png, program};
use mcl_iconfile::{fit, icon};

type Shape = fn(f32, f32) -> [u8; 4];

/// A white kite with a thin cross and tail on a blue tile.
fn kite(x: f32, y: f32) -> [u8; 4] {
    let (dx, dy) = ((x - 0.5).abs(), y - 0.42);
    let in_kite = dx / 0.26 + dy.abs() / 0.32 < 1.0;
    let line = in_kite && (dx < 0.02 || dy.abs() < 0.02);
    let tail = y > 0.72 && y < 0.92 && (x - 0.5 - ((y - 0.72) * 30.0).sin() * 0.06).abs() < 0.025;
    match (tile(x, y), line, in_kite || tail) {
        (false, ..) => [0; 4],
        (_, true, _) => [20, 70, 160, 255],
        (_, _, true) => [255, 255, 255, 255],
        _ => [40, 120, 220, 255],
    }
}

/// Dark lines of text on a yellow note.
fn note(x: f32, y: f32) -> [u8; 4] {
    if !(0.14..0.86).contains(&x) || !(0.06..0.94).contains(&y) {
        return [0; 4];
    }
    let row = (y - 0.2) / 0.13;
    let written = (0.0..5.0).contains(&row) && row.fract() < 0.35 && (0.24..0.76).contains(&x);
    if written {
        [90, 70, 20, 255]
    } else {
        [250, 210, 80, 255]
    }
}

/// Rings around a point: thin lines everywhere.
fn target(x: f32, y: f32) -> [u8; 4] {
    let r = (x - 0.5).hypot(y - 0.5);
    match r {
        r if r > 0.48 => [0; 4],
        r if (r * 9.0).fract() < 0.4 => [200, 40, 60, 255],
        _ => [255, 245, 240, 255],
    }
}

fn tile(x: f32, y: f32) -> bool {
    let over = |v: f32| (0.12 - v.min(1.0 - v)).max(0.0);
    over(x).hypot(over(y)) < 0.12
}

/// The shape at `side` pixels, its edges smoothed.
fn drawn(shape: Shape, side: u32) -> Vec<[u8; 4]> {
    const FINE: u32 = 8;
    let mut out = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0f32; 4];
            for i in 0..FINE * FINE {
                let part =
                    |v: u32, i: u32| (v as f32 + (i as f32 + 0.5) / FINE as f32) / side as f32;
                let c = shape(part(x, i % FINE), part(y, i / FINE)).map(f32::from);
                for (s, v) in sum.iter_mut().zip([c[0], c[1], c[2], 255.0]) {
                    *s += v * c[3] / 255.0;
                }
            }
            let a = sum[3] / (FINE * FINE) as f32;
            let c = |i: usize| {
                if sum[3] > 0.0 {
                    sum[i] / sum[3] * 255.0
                } else {
                    0.0
                }
            };
            out.push([c(0), c(1), c(2), a].map(|v| v.round() as u8));
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args().nth(1).ok_or("which folder?")?;
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    // As programs come: all the usual sizes; the old ones only; one large picture.
    let programs: [(&str, Shape, &[u32]); 3] = [
        ("Paper Kite", kite, &[16, 32, 48, 256]),
        ("Quick Note", note, &[16, 32, 48]),
        ("Ring Target", target, &[256]),
    ];
    for (name, shape, sides) in programs {
        let stored = sides.iter().map(|&side| {
            let pixels = drawn(shape, side);
            let paint = |x: u32, y: u32| pixels[(y * side + x) as usize];
            if side == 256 {
                png(side, &paint)
            } else {
                bitmap(side, 32, &paint)
            }
        });
        let file = program(&[(1, stored.collect())], true);
        std::fs::write(folder.join(format!("{name}.exe")), &file)?;
        for px in [16, 20, 24, 32, 40, 48, 64, 80] {
            let p = icon(&mut Cursor::new(&file), 0, px).map_err(|e| format!("{name}: {e:?}"))?;
            let p = fit(p, px);
            image::RgbaImage::from_raw(p.w, p.h, p.rgba)
                .ok_or("pixels of the wrong length")?
                .save(folder.join(format!("ours-{name}-{px}.png")))?;
        }
    }
    Ok(())
}
