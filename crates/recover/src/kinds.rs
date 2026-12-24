//! Kinds of files: what each starts with, and where its own structure says it ends.

use crate::bytes;

/// What people look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Pictures,
    Documents,
    Videos,
    Music,
    Archives,
    Other,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Pictures,
        Group::Documents,
        Group::Videos,
        Group::Music,
        Group::Archives,
        Group::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Pictures => "Pictures",
            Group::Documents => "Documents",
            Group::Videos => "Videos",
            Group::Music => "Music",
            Group::Archives => "Archives",
            Group::Other => "Other files",
        }
    }

    /// The group of a file by its name.
    pub fn of(name: &str) -> Group {
        match extension(name).as_str() {
            "jpg" | "jpeg" | "jpe" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic"
            | "heif" | "avif" | "svg" | "ico" | "psd" | "cr2" | "cr3" | "nef" | "arw" | "dng"
            | "orf" | "rw2" | "raf" => Group::Pictures,
            "pdf" | "doc" | "docx" | "docm" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx"
            | "xlsm" | "ods" | "csv" | "ppt" | "pptx" | "odp" | "epub" | "one" | "tex" => {
                Group::Documents
            }
            "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "mpg" | "mpeg" | "mts"
            | "m2ts" | "3gp" | "flv" => Group::Videos,
            "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "mid" | "aif"
            | "aiff" => Group::Music,
            "zip" | "7z" | "rar" | "gz" | "tar" | "bz2" | "xz" | "cab" | "iso" => Group::Archives,
            _ => Group::Other,
        }
    }
}

/// A name's ending in lower case, without its dot; empty when it has none.
pub fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e)) if e.len() <= 16 => e.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// A kind whose end its own structure gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    Bmp,
    Webp,
    Pdf,
    Zip,
    SevenZip,
    Mp4,
    Wav,
    Avi,
}

/// How many bytes [`Kind::at_start`] and [`fits`] look at.
pub const START: usize = 64;

impl Kind {
    /// The kind a file starts as.
    pub fn at_start(b: &[u8]) -> Option<Kind> {
        let riff = |what: &[u8]| b.starts_with(b"RIFF") && b.get(8..12) == Some(what);
        Some(if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Kind::Jpeg
        } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
            Kind::Png
        } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
            Kind::Gif
        } else if b.starts_with(b"BM") && bitmap(b).is_some() {
            Kind::Bmp
        } else if riff(b"WEBP") {
            Kind::Webp
        } else if riff(b"WAVE") {
            Kind::Wav
        } else if riff(b"AVI ") {
            Kind::Avi
        } else if b.starts_with(b"%PDF-") {
            Kind::Pdf
        } else if b.starts_with(b"PK\x03\x04") {
            Kind::Zip
        } else if b.starts_with(b"7z\xBC\xAF\x27\x1C") {
            Kind::SevenZip
        } else if b.get(4..8) == Some(b"ftyp") {
            Kind::Mp4
        } else {
            return None;
        })
    }

    /// The most a file of this kind may have, for the deep scan.
    pub fn largest(self) -> u64 {
        match self {
            Kind::Jpeg | Kind::Png | Kind::Gif | Kind::Webp => 256 << 20,
            Kind::Bmp | Kind::Pdf => 1 << 30,
            Kind::Zip | Kind::SevenZip | Kind::Wav | Kind::Avi => 4 << 30,
            Kind::Mp4 => 64 << 30,
        }
    }
}

/// A file size a BMP's own header gives, when the header is one.
fn bitmap(b: &[u8]) -> Option<u64> {
    let (size, data, header) = (bytes::u32(b, 2)?, bytes::u32(b, 10)?, bytes::u32(b, 14)?);
    let known = [12, 40, 52, 56, 64, 108, 124].contains(&header);
    // The two words between the size and the data are 0 in every program's files.
    let sane = data >= 14 + header && size > data && bytes::u32(b, 6)? == 0;
    (known && sane).then_some(u64::from(size))
}

/// What a file called `.ext` has to start with: whether `start` does; none when that kind has no
/// known start.
pub fn fits(ext: &str, start: &[u8]) -> Option<bool> {
    let kind = |k: Kind| Kind::at_start(start) == Some(k);
    let is = |m: &[u8]| start.starts_with(m);
    Some(match ext {
        "jpg" | "jpeg" | "jpe" => kind(Kind::Jpeg),
        "png" => kind(Kind::Png),
        "gif" => kind(Kind::Gif),
        "bmp" => is(b"BM"),
        "webp" => kind(Kind::Webp),
        "pdf" => kind(Kind::Pdf),
        "zip" => is(b"PK\x03\x04") || is(b"PK\x05\x06"),
        "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "odt" | "ods" | "odp" | "epub" | "jar"
        | "apk" => kind(Kind::Zip),
        "7z" => kind(Kind::SevenZip),
        "mp4" | "m4v" | "m4a" | "heic" | "heif" | "avif" | "3gp" | "cr3" => kind(Kind::Mp4),
        // Older ones have no `ftyp`.
        "mov" => {
            let first = start.get(4..8);
            let known: [&[u8]; 6] = [b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip"];
            known.iter().any(|k| first == Some(*k))
        }
        "wav" => kind(Kind::Wav) || is(b"RF64"),
        "avi" => kind(Kind::Avi),
        "tif" | "tiff" | "nef" | "arw" | "dng" | "cr2" => is(b"II*\0") || is(b"MM\0*"),
        "psd" => is(b"8BPS"),
        "ico" => is(&[0, 0, 1, 0]),
        "doc" | "xls" | "ppt" | "msi" => is(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
        "rtf" => is(b"{\\rtf"),
        "mkv" | "webm" => is(&[0x1A, 0x45, 0xDF, 0xA3]),
        "wmv" | "wma" => is(&[0x30, 0x26, 0xB2, 0x75]),
        "flac" => is(b"fLaC") || is(b"ID3"),
        "ogg" | "opus" => is(b"OggS"),
        "mp3" => is(b"ID3") || (is(&[0xFF]) && start.get(1).is_some_and(|b| b & 0xE0 == 0xE0)),
        "rar" => is(b"Rar!\x1A\x07"),
        "gz" => is(&[0x1F, 0x8B]),
        "xz" => is(&[0xFD, b'7', b'z', b'X', b'Z', 0]),
        "cab" => is(b"MSCF"),
        "exe" | "dll" | "sys" => is(b"MZ"),
        "sqlite" => is(b"SQLite format 3\0"),
        _ => return None,
    })
}

/// A file's bytes for a look at its structure. It gives no more than its budget.
#[expect(clippy::len_without_is_empty, reason = "an empty one is of no kind")]
pub trait Bytes {
    /// Fills `buf` from `at`; false past the end, where it can't be read, or once the budget is
    /// used up.
    fn read(&mut self, at: u64, buf: &mut [u8]) -> bool;
    /// No byte of the file is at or after this.
    fn len(&self) -> u64;
}

fn get<const N: usize>(b: &mut dyn Bytes, at: u64) -> Option<[u8; N]> {
    let mut buf = [0; N];
    b.read(at, &mut buf).then_some(buf)
}

/// Bytes one after another, read a window at a time.
struct Scanner<'a> {
    from: &'a mut dyn Bytes,
    /// Where the next byte is.
    at: u64,
    window: Vec<u8>,
    /// Where the window starts.
    start: u64,
}

const WINDOW: u64 = 16 << 10;

impl<'a> Scanner<'a> {
    fn new(from: &'a mut dyn Bytes, at: u64) -> Scanner<'a> {
        Scanner {
            from,
            at,
            window: Vec::new(),
            start: 0,
        }
    }

    /// What is left of the window, a new one when nothing is.
    fn rest(&mut self) -> Option<&[u8]> {
        let end = self.start + self.window.len() as u64;
        if !(self.start..end).contains(&self.at) {
            let n = self.from.len().checked_sub(self.at)?.min(WINDOW);
            self.window.resize(n as usize, 0);
            self.start = self.at;
            if n == 0 || !self.from.read(self.at, &mut self.window) {
                self.window.clear();
                return None;
            }
        }
        self.window.get((self.at - self.start) as usize..)
    }

    fn next(&mut self) -> Option<u8> {
        let b = *self.rest()?.first()?;
        self.at += 1;
        Some(b)
    }

    fn skip(&mut self, n: u64) -> Option<()> {
        self.at = self.at.checked_add(n)?;
        (self.at <= self.from.len()).then_some(())
    }

    /// Goes to just after the next `wanted`.
    fn past(&mut self, wanted: &[u8]) -> Option<()> {
        let mut last = Vec::with_capacity(wanted.len());
        loop {
            // Far faster than byte by byte: to where its first byte is.
            if last.is_empty() {
                let rest = self.rest()?;
                let n = rest.iter().position(|b| *b == wanted[0]);
                let n = n.unwrap_or(rest.len()) as u64;
                self.at += n;
                if self.at == self.start + self.window.len() as u64 {
                    continue;
                }
            }
            last.push(self.next()?);
            if last == wanted {
                return Some(());
            }
            while !last.is_empty() && !wanted.starts_with(&last) {
                last.remove(0);
            }
        }
    }
}

/// Where a file of kind `kind` that starts at byte 0 ends, when its structure is sound all the way
/// there.
pub fn end(kind: Kind, b: &mut dyn Bytes) -> Option<u64> {
    let end = match kind {
        Kind::Jpeg => jpeg(b)?,
        Kind::Png => png(b)?,
        Kind::Gif => gif(b)?,
        Kind::Bmp => bitmap(&get::<18>(b, 0)?)?,
        Kind::Webp | Kind::Wav | Kind::Avi => {
            let n = bytes::u32(&get::<8>(b, 0)?, 4)?;
            // Zero and the largest: a recording that was never finished.
            if n < 4 || n == u32::MAX {
                return None;
            }
            8 + u64::from(n) + u64::from(n % 2)
        }
        Kind::Pdf => pdf(b)?,
        Kind::Zip => zip(b)?.0,
        Kind::SevenZip => seven_zip(b)?,
        Kind::Mp4 => mp4(b)?,
    };
    (end > 0 && end <= b.len()).then_some(end)
}

/// What a look at a file's content shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// Its own checksums hold for every part of it, and it ends where its record says.
    Checksums,
    /// Its start and its end fit together: something between them can be another file's.
    Fits,
    /// Its start alone: a size in it is only what the start says, whatever lies further on.
    Start,
    /// Its structure breaks off.
    Broken,
}

/// What it shows that a file of `kind` was followed to its own end ([`end`]).
pub fn followed(kind: Kind) -> Proof {
    match kind {
        Kind::Png => Proof::Checksums,
        Kind::Jpeg | Kind::Gif | Kind::Pdf | Kind::Zip => Proof::Fits,
        Kind::Bmp | Kind::Webp | Kind::Wav | Kind::Avi | Kind::SevenZip | Kind::Mp4 => Proof::Start,
    }
}

/// What the content of a file of `kind` shows, whose record gives it the length `b` has.
pub fn proof(kind: Kind, b: &mut dyn Bytes) -> Proof {
    match (kind, followed(kind)) {
        (_, Proof::Start) => Proof::Start,
        (Kind::Png | Kind::Jpeg | Kind::Gif, best) => match end(kind, b) {
            Some(n) if n == b.len() => best,
            // Some programs write more after the picture.
            Some(_) => Proof::Start,
            None => Proof::Broken,
        },
        (_, best) if whole(kind, b) => best,
        _ => Proof::Start,
    }
}

/// Whether the file ends where its record says, by its own account ([`proof`] says what that is
/// worth).
pub fn whole(kind: Kind, b: &mut dyn Bytes) -> bool {
    match kind {
        // Its list is at its end: found from there, without reading all of a large archive.
        Kind::Zip => {
            let len = b.len();
            // A comment may follow, 65,535 bytes at most.
            let tail = len.min(22 + 65_535);
            let mut last = vec![0; tail as usize];
            if !b.read(len - tail, &mut last) {
                return false;
            }
            let found = last.windows(4).rposition(|w| w == b"PK\x05\x06");
            found.is_some_and(|i| zip_list(b, len - tail + i as u64) == Some(len))
        }
        _ => end(kind, b) == Some(b.len()),
    }
}

/// Segments up to the picture's data, the data with its stuffed zeros and restarts, and the end mark.
fn jpeg(b: &mut dyn Bytes) -> Option<u64> {
    let mut s = Scanner::new(b, 2);
    let mut picture = false;
    let mut marker = None;
    loop {
        let m = match marker.take() {
            Some(m) => m,
            None => {
                if s.next()? != 0xFF {
                    return None;
                }
                let mut m = s.next()?;
                while m == 0xFF {
                    m = s.next()?;
                }
                m
            }
        };
        match m {
            0xD9 => return picture.then_some(s.at),
            // A start inside, a restart outside the data, or no marker at all.
            0x00 | 0x01 | 0xD0..=0xD8 => return None,
            _ => {
                let n = u16::from_be_bytes([s.next()?, s.next()?]);
                s.skip(u64::from(n.checked_sub(2)?))?;
            }
        }
        if m == 0xDA {
            picture = true;
            loop {
                s.past(&[0xFF])?;
                let mut m = s.next()?;
                while m == 0xFF {
                    m = s.next()?;
                }
                if m != 0 && !(0xD0..=0xD7).contains(&m) {
                    marker = Some(m);
                    break;
                }
            }
        }
    }
}

/// CRC-32 as PNG and 7z have it.
struct Crc(u32);

impl Crc {
    fn add(&mut self, bytes: &[u8]) {
        static TABLE: [u32; 256] = {
            let mut t = [0u32; 256];
            let mut i = 0;
            while i < 256 {
                let (mut c, mut k) = (i as u32, 0);
                while k < 8 {
                    c = if c & 1 == 1 {
                        0xEDB8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                    k += 1;
                }
                t[i] = c;
                i += 1;
            }
            t
        };
        for b in bytes {
            self.0 = TABLE[((self.0 ^ u32::from(*b)) & 0xFF) as usize] ^ (self.0 >> 8);
        }
    }
}

/// The CRC-32 of `b`.
pub fn crc32(b: &[u8]) -> u32 {
    let mut c = Crc(u32::MAX);
    c.add(b);
    !c.0
}

/// Chunks, each with its checksum, up to `IEND`.
fn png(b: &mut dyn Bytes) -> Option<u64> {
    let mut at = 8;
    loop {
        let head: [u8; 8] = get(b, at)?;
        let n = u64::from(bytes::u32_be(&head, 0)?);
        let name = &head[4..];
        if n > i32::MAX as u64 || !name.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        if (at == 8) != (name == b"IHDR") {
            return None;
        }
        let end = at + 8 + n;
        let mut crc = Crc(u32::MAX);
        crc.add(name);
        let mut s = Scanner::new(b, at + 8);
        while s.at < end {
            let left = (end - s.at) as usize;
            let rest = s.rest()?;
            let part = &rest[..rest.len().min(left)];
            crc.add(part);
            let n = part.len() as u64;
            s.at += n;
        }
        if u32::from_be_bytes(get(b, end)?) != !crc.0 {
            return None;
        }
        if name == b"IEND" {
            return Some(end + 4);
        }
        at = end + 4;
    }
}

/// The screen, then pictures and extensions in blocks, up to the end mark.
fn gif(b: &mut dyn Bytes) -> Option<u64> {
    let head: [u8; 13] = get(b, 0)?;
    let table = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    };
    let mut s = Scanner::new(b, 13 + table(head[10]));
    let mut picture = false;
    loop {
        match s.next()? {
            0x3B => return picture.then_some(s.at),
            0x21 => {
                s.next()?;
            }
            0x2C => {
                s.skip(8)?;
                let flags = s.next()?;
                // The colours, then the size of the codes.
                s.skip(table(flags) + 1)?;
                picture = true;
            }
            _ => return None,
        }
        loop {
            match s.next()? {
                0 => break,
                n => s.skip(u64::from(n))?,
            }
        }
    }
}

/// The last `%%EOF`: after one, more of the file may follow (a change saved after it, or a file laid
/// out for the web), told by what comes next.
fn pdf(b: &mut dyn Bytes) -> Option<u64> {
    let len = b.len();
    let mut s = Scanner::new(b, 5);
    loop {
        s.past(b"%%EOF")?;
        let mut end = s.at;
        // One line end belongs to it.
        if s.next() == Some(b'\r') {
            end += 1;
            s.at = end;
            if s.next() == Some(b'\n') {
                end += 1;
            }
        } else if s.at > end {
            s.at = end;
            if s.next() == Some(b'\n') {
                end += 1;
            }
        }
        // `12 0 obj` or `xref` goes on.
        s.at = end;
        let mut next = [0u8; 24];
        let n = (len - end).min(24) as usize;
        for b in &mut next[..n] {
            *b = s.next()?;
        }
        let next = next.trim_ascii_start();
        let digits = next.iter().take_while(|b| b.is_ascii_digit()).count();
        let object = digits > 0 && next[digits..].starts_with(b" ");
        if !object && !next.starts_with(b"xref") {
            return Some(end);
        }
        s.at = end;
    }
}

/// The end of the archive whose list's end record is at `at`: only when the list is where the record
/// says.
fn zip_list(b: &mut dyn Bytes, at: u64) -> Option<u64> {
    let r: [u8; 22] = get(b, at)?;
    let (size, from) = (bytes::u32(&r, 12)?, bytes::u32(&r, 16)?);
    let count = bytes::u16(&r, 10)?;
    if count == 0 || u64::from(from) + u64::from(size) != at {
        return None;
    }
    let first: [u8; 4] = get(b, u64::from(from))?;
    (&first == b"PK\x01\x02").then_some(at + 22 + u64::from(bytes::u16(&r, 20)?))
}

/// The end of a ZIP archive, and the ending a name should have by what is in it.
fn zip(b: &mut dyn Bytes) -> Option<(u64, &'static str)> {
    let mut at = 0;
    loop {
        let mut s = Scanner::new(b, at);
        s.past(b"PK\x05\x06")?;
        at = s.at;
        if let Some(end) = zip_list(b, at - 4) {
            return Some((end, zip_ending(b, at - 4)));
        }
    }
}

/// Office files, OpenDocument and books are ZIP archives: told by the names in the list.
fn zip_ending(b: &mut dyn Bytes, record: u64) -> &'static str {
    let look = |b: &mut dyn Bytes| -> Option<&'static str> {
        let first: [u8; 128] = get(b, 0)?;
        // OpenDocument and EPUB put their kind first, unpacked.
        if first.get(30..38) == Some(b"mimetype") {
            let kind = first.get(38..)?;
            for (mark, ending) in [
                (&b"application/epub+zip"[..], "epub"),
                (&b"application/vnd.oasis.opendocument.text"[..], "odt"),
                (
                    &b"application/vnd.oasis.opendocument.spreadsheet"[..],
                    "ods",
                ),
                (
                    &b"application/vnd.oasis.opendocument.presentation"[..],
                    "odp",
                ),
            ] {
                if kind.starts_with(mark) {
                    return Some(ending);
                }
            }
        }
        let mut at = u64::from(bytes::u32(&get::<22>(b, record)?, 16)?);
        for _ in 0..64 {
            let r: [u8; 46] = get(b, at)?;
            if at >= record || !r.starts_with(b"PK\x01\x02") {
                return None;
            }
            let lens = [28, 30, 32].map(|i| u64::from(bytes::u16(&r, i).unwrap_or(0)));
            let mut name = vec![0; lens[0].min(8) as usize];
            if !b.read(at + 46, &mut name) {
                return None;
            }
            for (start, ending) in [
                (&b"word/"[..], "docx"),
                (&b"xl/"[..], "xlsx"),
                (&b"ppt/"[..], "pptx"),
            ] {
                if name.starts_with(start) {
                    return Some(ending);
                }
            }
            at += 46 + lens.iter().sum::<u64>();
        }
        None
    };
    look(b).unwrap_or("zip")
}

/// Its first 32 bytes say where its list ends, with a checksum over that.
fn seven_zip(b: &mut dyn Bytes) -> Option<u64> {
    let h: [u8; 32] = get(b, 0)?;
    if crc32(&h[12..]) != bytes::u32(&h, 8)? {
        return None;
    }
    let (offset, size) = (bytes::u64(&h, 12)?, bytes::u64(&h, 20)?);
    32u64.checked_add(offset)?.checked_add(size)
}

/// Boxes one after another; a film has its description and its data.
fn mp4(b: &mut dyn Bytes) -> Option<u64> {
    let len = b.len();
    let (mut at, mut film, mut data) = (0, false, false);
    // Far more than a film has at its top level; a box may be 8 bytes.
    for _ in 0..100_000 {
        let Some(h) = get::<8>(b, at) else { break };
        let name = &h[4..];
        let known: [&[u8]; 14] = [
            b"ftyp", b"moov", b"mdat", b"free", b"skip", b"wide", b"meta", b"moof", b"mfra",
            b"sidx", b"styp", b"uuid", b"udta", b"pnot",
        ];
        if !known.contains(&name) {
            break;
        }
        let n = match bytes::u32_be(&h, 0)? {
            // "To the end of the file": where that is, nothing says.
            0 => return None,
            1 => bytes::u64_be(&get::<16>(b, at)?, 8)?,
            n => u64::from(n),
        };
        let end = at.checked_add(n)?;
        if n < 8 || end > len {
            return None;
        }
        film |= name == b"moov" || name == b"meta";
        data |= name == b"mdat";
        at = end;
    }
    (film && data).then_some(at)
}

/// The ending a file found by its content gets.
pub fn ending(kind: Kind, b: &mut dyn Bytes) -> &'static str {
    match kind {
        Kind::Jpeg => "jpg",
        Kind::Png => "png",
        Kind::Gif => "gif",
        Kind::Bmp => "bmp",
        Kind::Webp => "webp",
        Kind::Pdf => "pdf",
        Kind::Zip => {
            let at = b.len().saturating_sub(22);
            zip_ending(b, at)
        }
        Kind::SevenZip => "7z",
        Kind::Wav => "wav",
        Kind::Avi => "avi",
        Kind::Mp4 => match get::<12>(b, 0).as_ref().map(|h| &h[8..]) {
            Some(b"qt  ") => "mov",
            Some(b"M4A ") => "m4a",
            Some(b"heic" | b"heix" | b"mif1") => "heic",
            Some(b"avif") => "avif",
            _ => "mp4",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::files;

    pub struct Flat<'a>(pub &'a [u8]);

    impl Bytes for Flat<'_> {
        fn read(&mut self, at: u64, buf: &mut [u8]) -> bool {
            let from = usize::try_from(at).unwrap_or(usize::MAX);
            let part = from
                .checked_add(buf.len())
                .and_then(|e| self.0.get(from..e));
            part.map(|p| buf.copy_from_slice(p)).is_some()
        }
        fn len(&self) -> u64 {
            self.0.len() as u64
        }
    }

    #[test]
    fn each_kinds_end_is_found_with_anything_after_it() {
        for (name, file) in files::all() {
            let ext = extension(name);
            let kind = Kind::at_start(&file).unwrap_or_else(|| panic!("{name}: no kind"));
            assert_eq!(
                fits(&ext, &file[..file.len().min(START)]),
                Some(true),
                "{name}"
            );
            let n = file.len() as u64;
            assert_eq!(end(kind, &mut Flat(&file)), Some(n), "{name}");
            assert!(whole(kind, &mut Flat(&file)), "{name}");
            assert_eq!(ending(kind, &mut Flat(&file)), ext, "{name}");
            let mut more = file.clone();
            more.extend([0x55; 5000]);
            assert_eq!(end(kind, &mut Flat(&more)), Some(n), "{name} and more");
            assert!(!whole(kind, &mut Flat(&more)), "{name} and more");
        }
    }

    #[test]
    fn a_file_cut_short_has_no_end() {
        for (name, file) in files::all() {
            let kind = Kind::at_start(&file).unwrap();
            for cut in [1, 2, 9, file.len() / 2] {
                let part = &file[..file.len() - cut];
                assert_eq!(end(kind, &mut Flat(part)), None, "{name} without {cut}");
                assert!(!whole(kind, &mut Flat(part)), "{name} without {cut}");
            }
        }
    }

    #[test]
    fn a_png_with_a_changed_byte_isnt_whole() {
        let mut png = files::png(20, 10);
        let middle = png.len() / 2;
        png[middle] ^= 1;
        assert!(!whole(Kind::Png, &mut Flat(&png)));
    }

    /// Only checksums prove a content: another file's bytes in the middle go unseen by the others,
    /// and none of them claims more than it knows.
    #[test]
    fn what_is_in_the_middle_is_proven_by_checksums_only() {
        for (name, mut file) in files::all() {
            let kind = Kind::at_start(&file).unwrap();
            assert_eq!(proof(kind, &mut Flat(&file)), followed(kind), "{name}");
            assert_eq!(
                followed(kind) == Proof::Checksums,
                name == "a.png",
                "{name}"
            );
            let n = file.len();
            file[n / 3..n / 2].fill(b'x');
            assert_ne!(proof(kind, &mut Flat(&file)), Proof::Checksums, "{name}");
        }
        for name in ["a.bmp", "a.webp", "a.7z", "a.mp4", "a.wav", "a.avi"] {
            let all = files::all();
            let (_, file) = all.iter().find(|f| f.0 == name).unwrap();
            let kind = Kind::at_start(file).unwrap();
            assert_eq!(proof(kind, &mut Flat(file)), Proof::Start, "{name}");
        }
    }

    /// `past` finds what a plain search does, also across the edge of a window.
    #[test]
    fn a_mark_is_found_wherever_it_lies() {
        for at in [5, 100, WINDOW as usize - 3, WINDOW as usize, 40_000] {
            let mut b = vec![b'%'; 50_000];
            b[at..at + 5].copy_from_slice(b"%%EOF");
            let mut flat = Flat(&b);
            let mut s = Scanner::new(&mut flat, 0);
            assert_eq!(s.past(b"%%EOF"), Some(()), "{at}");
            assert_eq!(s.at, at as u64 + 5);
            assert_eq!(s.past(b"%%EOF"), None);
        }
    }

    #[test]
    fn groups_go_by_the_ending() {
        assert_eq!(Group::of("Boat.JPG"), Group::Pictures);
        assert_eq!(Group::of("a.tar.gz"), Group::Archives);
        assert_eq!(Group::of("README"), Group::Other);
        assert_eq!(extension("no.dots here at all in this one"), "");
        assert_eq!(fits("txt", b"anything"), None);
        assert_eq!(fits("jpg", b"anything"), Some(false));
    }
}
