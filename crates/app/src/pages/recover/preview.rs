//! What is left of the chosen file, to look at before anything is copied: a picture, the first lines
//! of a text, or its first bytes. Read on a thread of its own. What a drive holds is trusted in
//! nothing: a picture is only unpacked up to a size, and text is drawn as plain letters.

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use egui::ColorImage;
use mcl_recover::{Found, Place, State, Why};

use super::search::{Got, lock};

/// The largest picture file read, and the most memory unpacking one may take.
const MOST_FILE: u64 = 32 << 20;
const MOST_MEMORY: u64 = 128 << 20;
/// A picture is kept no larger than this, each way.
const SIDE: u32 = 480;
/// How much of any other file is read.
const HEAD: usize = 2048;
pub const LINES: usize = 7;

pub enum Shown {
    Picture {
        image: ColorImage,
        /// Its own width and height.
        size: (u32, u32),
    },
    Text(Vec<String>),
    /// The first bytes: their numbers, and the letters they stand for.
    Bytes(Vec<(String, String)>),
    /// Why there is nothing to see.
    Nothing(&'static str),
}

/// The preview of one file.
pub struct Preview {
    of: (Arc<Got>, usize),
    now: Arc<Mutex<Option<Arc<Shown>>>>,
    pub texture: Option<egui::TextureHandle>,
}

impl Preview {
    /// Starts to read file `i` of `got`.
    pub fn start(ctx: &egui::Context, got: &Arc<Got>, i: usize) -> Preview {
        let now = Arc::new(Mutex::new(None));
        let preview = Preview {
            of: (got.clone(), i),
            now: now.clone(),
            texture: None,
        };
        let (ctx, got, set) = (ctx.clone(), got.clone(), now.clone());
        let spawned = std::thread::Builder::new()
            .name("recover-preview".into())
            .spawn(move || {
                let shown = crate::caught::catch(|| look(&got, i))
                    .unwrap_or(Shown::Nothing("It can't be shown."));
                *lock(&set) = Some(Arc::new(shown));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("Recover couldn't start a preview: {e}");
            *lock(&now) = Some(Arc::new(Shown::Nothing("It can't be shown.")));
        }
        preview
    }

    pub fn is_of(&self, got: &Arc<Got>, i: usize) -> bool {
        Arc::ptr_eq(&self.of.0, got) && self.of.1 == i
    }

    pub fn now(&self) -> Option<Arc<Shown>> {
        lock(&self.now).clone()
    }
}

fn look(got: &Got, i: usize) -> Shown {
    let Some(f) = got.scan.files.get(i) else {
        return Shown::Nothing("");
    };
    if let Some(why) = hidden(f) {
        return Shown::Nothing(why);
    }
    let mut disk = lock(&got.disk);
    let mut head = vec![0; HEAD];
    let Ok(n) = f.read(&mut disk, 0, &mut head) else {
        return Shown::Nothing("Its place on the drive can't be read.");
    };
    head.truncate(n);
    if head.starts_with(b"\x89PNG") && f.size <= MOST_FILE {
        let mut whole = vec![0; f.size as usize];
        if f.read(&mut disk, 0, &mut whole).is_ok()
            && let Some(picture) = picture(&whole)
        {
            return picture;
        }
    }
    drop(disk);
    text(&head).map_or_else(|| bytes(&head), Shown::Text)
}

/// Why a file isn't looked at, if so.
fn hidden(f: &Found) -> Option<&'static str> {
    if f.size == 0 {
        Some("The file was empty.")
    } else if f.state == State::Lost || f.place == Place::Unknown {
        // What is there now belongs to other files.
        Some("Nothing of it is left to show.")
    } else if f.why == Why::Guess {
        // Another file's content may be there, one still in use too.
        Some("Where it was is only a guess, so nothing is shown.")
    } else if f.packed.is_some() {
        Some("Windows had packed it: it can't be shown.")
    } else {
        None
    }
}

/// The PNG in `b`, made small enough to keep.
fn picture(b: &[u8]) -> Option<Shown> {
    let mut reader = image::ImageReader::with_format(Cursor::new(b), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let im = reader.decode().ok()?;
    let size = (im.width(), im.height());
    let small = if size.0.max(size.1) > SIDE {
        im.thumbnail(SIDE, SIDE)
    } else {
        im
    }
    .to_rgba8();
    let shape = [small.width() as usize, small.height() as usize];
    Some(Shown::Picture {
        image: ColorImage::from_rgba_unmultiplied(shape, &small),
        size,
    })
}

/// The first lines, when `head` is text and nothing else.
pub fn text(head: &[u8]) -> Option<Vec<String>> {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let s = match std::str::from_utf8(head) {
        Ok(s) => s,
        // A letter cut in two at the end.
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&head[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    let plain = |c: char| !c.is_control() || matches!(c, '\r' | '\n' | '\t');
    if s.trim().is_empty() || !s.chars().all(plain) {
        return None;
    }
    let lines = s.lines().filter(|l| !l.trim().is_empty()).take(LINES);
    let lines = lines.map(|l| l.replace('\t', "    ").chars().take(200).collect());
    Some(lines.collect())
}

pub fn bytes(head: &[u8]) -> Shown {
    let row = |b: &[u8]| {
        let numbers: Vec<String> = b.iter().map(|b| format!("{b:02X}")).collect();
        let letter = |b: &u8| match b {
            0x20..=0x7E => char::from(*b),
            _ => '.',
        };
        (numbers.join(" "), b.iter().map(letter).collect())
    };
    Shown::Bytes(head.chunks(8).take(LINES).map(row).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_recover::made_up::files;

    #[test]
    fn text_is_text_only() {
        let lines = |b: &[u8]| text(b).map(|l| l.join("|"));
        assert_eq!(lines(b"one\r\n\r\ntwo\tx").as_deref(), Some("one|two    x"));
        assert_eq!(lines(b"\xEF\xBB\xBFhi").as_deref(), Some("hi"));
        // "ü" cut in two at the end of what was read; the same bytes in the middle are no text.
        assert_eq!(lines(b"gr\xC3").as_deref(), Some("gr"));
        assert_eq!(lines(b"gr\xC3 n"), None);
        for no in [&b"a\0b"[..], b"\x1b[31m", b" \n ", b""] {
            assert_eq!(lines(no), None, "{no:?}");
        }
        let long = "x".repeat(HEAD);
        assert_eq!(text(long.as_bytes()).unwrap()[0].len(), 200);
        assert_eq!(text(&b"a\n".repeat(100)).unwrap().len(), LINES);
    }

    #[test]
    fn bytes_are_shown_as_numbers_and_letters() {
        let Shown::Bytes(rows) = bytes(b"PK\x03\x04 abcdefghijklmnop") else {
            panic!();
        };
        assert_eq!(rows[0].0, "50 4B 03 04 20 61 62 63");
        assert_eq!(rows[0].1, "PK.. abc");
        assert_eq!(rows[1].1, "defghijk");
    }

    #[test]
    fn a_picture_is_made_small_and_a_broken_one_is_none() {
        let png = files::png(600, 300);
        let Some(Shown::Picture { image, size }) = picture(&png) else {
            panic!("no picture");
        };
        assert_eq!((image.size, size), ([480, 240], (600, 300)));
        assert!(picture(&png[..png.len() / 2]).is_none());
        // One that says it is 20,000 pixels each way would take 1.6 GB.
        let mut huge = png;
        for at in [16, 20] {
            huge[at..at + 4].copy_from_slice(&20_000u32.to_be_bytes());
        }
        let crc = mcl_recover::kinds::crc32(&huge[12..29]);
        huge[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(picture(&huge).is_none());
    }
}
