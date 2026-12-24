//! An icon's pixels: unpacked from a PNG picture, and brought to the size asked.

use image::{ImageBuffer, Rgba, imageops};

use super::MOST_SIDE;

/// An icon's pixels: `w` x `h`, RGBA with straight (not premultiplied) alpha, rows top first.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

impl Pixels {
    /// Whether there is anything to see.
    pub fn shows(&self) -> bool {
        self.rgba.iter().skip(3).step_by(4).any(|&a| a > 0)
    }
}

fn reader(bytes: &[u8]) -> Option<image::ImageReader<std::io::Cursor<&[u8]>>> {
    let r = image::ImageReader::new(std::io::Cursor::new(bytes));
    r.with_guessed_format().ok()
}

/// A PNG picture's size, from its header alone; none for one larger than [`MOST_SIDE`] a side.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = reader(bytes)?.into_dimensions().ok()?;
    let fits = |side: u32| (1..=MOST_SIDE).contains(&side);
    (fits(w) && fits(h)).then_some((w, h))
}

/// A PNG picture's pixels: its size is read first, and nothing larger than [`MOST_SIDE`] a side
/// is unpacked.
pub fn png(bytes: &[u8]) -> Option<Pixels> {
    png_size(bytes)?;
    let mut r = reader(bytes)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    limits.max_alloc = Some(u64::from(MOST_SIDE) * u64::from(MOST_SIDE) * 16);
    r.limits(limits);
    let im = r.decode().ok()?.into_rgba8();
    Some(Pixels {
        w: im.width(),
        h: im.height(),
        rgba: im.into_raw(),
    })
}

/// `p` at exactly `px` x `px`: as it is when it already is, else scaled to fit (Lanczos on
/// premultiplied alpha, so edges don't darken), its shape kept, centred on transparency.
pub fn fit(p: Pixels, px: u32) -> Pixels {
    if p.w == px && p.h == px {
        return p;
    }
    let pre: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_fn(p.w, p.h, |x, y| {
        let i = ((y * p.w + x) * 4) as usize;
        let [r, g, b, a] = [0, 1, 2, 3].map(|c| p.rgba[i + c] as f32 / 255.0);
        Rgba([r * a, g * a, b * a, a])
    });
    let scale = px as f32 / p.w.max(p.h) as f32;
    let (w, h) = (
        ((p.w as f32 * scale).round() as u32).clamp(1, px),
        ((p.h as f32 * scale).round() as u32).clamp(1, px),
    );
    let small = imageops::resize(&pre, w, h, imageops::FilterType::Lanczos3);
    let (ox, oy) = ((px - w) / 2, (px - h) / 2);
    let mut rgba = vec![0u8; (px * px * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, a] = small.get_pixel(x, y).0;
            let a = a.clamp(0.0, 1.0);
            let i = (((y + oy) * px + x + ox) * 4) as usize;
            let c = |v: f32| {
                if a > 0.0 {
                    (v / a * 255.0).round().clamp(0.0, 255.0) as u8
                } else {
                    0
                }
            };
            rgba[i..i + 4].copy_from_slice(&[c(r), c(g), c(b), (a * 255.0).round() as u8]);
        }
    }
    Pixels { w: px, h: px, rgba }
}
