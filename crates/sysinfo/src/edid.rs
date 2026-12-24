//! A monitor's EDID, as Windows keeps it in the registry: who made it and when, its size, its
//! native resolution and its serial number. From VESA's public description of the first 128 bytes
//! (EDID 1.3 and 1.4); the extensions aren't read. Any bytes can be given: what doesn't fit is
//! left out.

/// What a monitor says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edid {
    /// The maker's three letters ("GSM").
    pub maker: Option<String>,
    /// The maker's number for the model.
    pub product: u16,
    /// The name it gives itself.
    pub name: Option<String>,
    /// Its serial number: the text, else the number.
    pub serial: Option<String>,
    /// When it was made: the week, if it says one, and the year; or its model year alone.
    pub week: Option<u8>,
    pub year: u16,
    pub model_year: bool,
    /// The picture's size in millimetres.
    pub size_mm: Option<(u32, u32)>,
    /// Its own resolution, and the refresh rate there in hundredths of a hertz.
    pub native: Option<(u32, u32, u32)>,
    /// None: an analog (VGA) input.
    pub digital: Option<Digital>,
}

/// A digital input, as EDID 1.4 says more of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Digital {
    /// Bits for each colour.
    pub bits: Option<u8>,
    /// "HDMI", "DisplayPort"...
    pub connection: Option<&'static str>,
}

const HEADER: [u8; 8] = [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0];

/// Reads an EDID's first block; none when it isn't one (its header or its checksum is wrong).
pub fn read(all: &[u8]) -> Option<Edid> {
    let b: &[u8; 128] = all.get(..128)?.try_into().ok()?;
    let sum = b.iter().fold(0u8, |sum, x| sum.wrapping_add(*x));
    if b[..8] != HEADER || sum != 0 {
        return None;
    }
    let mut out = Edid {
        maker: maker(u16::from_be_bytes([b[8], b[9]])),
        product: u16::from_le_bytes([b[10], b[11]]),
        week: (1..=54).contains(&b[16]).then_some(b[16]),
        year: 1990 + u16::from(b[17]),
        model_year: b[16] == 0xFF,
        digital: (b[20] & 0x80 != 0).then(|| digital(b[20], (b[18], b[19]))),
        ..Edid::default()
    };
    let number = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    // Four descriptors of 18 bytes: a timing, or a text.
    for d in b[54..126].as_chunks::<18>().0 {
        if (d[0], d[1]) != (0, 0) {
            // The first timing is the preferred one: the panel's own.
            if out.native.is_none() {
                (out.native, out.size_mm) = timing(d);
            }
            continue;
        }
        let said = words(&d[5..18]);
        match d[3] {
            0xFC => out.name = out.name.or(said),
            0xFF => out.serial = out.serial.or(said),
            _ => {}
        }
    }
    if out.serial.is_none() && !matches!(number, 0 | 0x0101_0101 | u32::MAX) {
        out.serial = Some(number.to_string());
    }
    // In whole centimetres, when the timing doesn't say.
    if out.size_mm.is_none() && b[21] != 0 && b[22] != 0 {
        out.size_mm = Some((u32::from(b[21]) * 10, u32::from(b[22]) * 10));
    }
    Some(out)
}

/// Three letters of five bits each, A as 1.
fn maker(id: u16) -> Option<String> {
    [id >> 10, id >> 5, id]
        .into_iter()
        .map(|five| match (five & 31) as u8 {
            n @ 1..=26 => Some(char::from(b'A' + n - 1)),
            _ => None,
        })
        .collect()
}

fn digital(input: u8, version: (u8, u8)) -> Digital {
    if version < (1, 4) {
        return Digital::default();
    }
    let bits = match input >> 4 & 7 {
        n @ 1..=6 => Some(4 + 2 * n),
        _ => None,
    };
    let connection = match input & 15 {
        1 => Some("DVI"),
        2 | 3 => Some("HDMI"),
        4 => Some("MDDI"),
        5 => Some("DisplayPort"),
        _ => None,
    };
    Digital { bits, connection }
}

type Timing = (Option<(u32, u32, u32)>, Option<(u32, u32)>);

/// A detailed timing: the resolution with its rate, and the picture's size.
fn timing(d: &[u8; 18]) -> Timing {
    let n = |low: usize, high: u8| u32::from(d[low]) | u32::from(high) << 8;
    let (wide, wide_gap) = (n(2, d[4] >> 4), n(3, d[4] & 15));
    let (high, high_gap) = (n(5, d[7] >> 4), n(6, d[7] & 15));
    let clock = u64::from(u16::from_le_bytes([d[0], d[1]])) * 10_000;
    let all = u64::from(wide + wide_gap) * u64::from(high + high_gap);
    // An interlaced timing has half the picture's lines.
    let lines = if d[17] & 0x80 != 0 { 2 } else { 1 };
    let native = (wide > 0 && high > 0 && all > 0).then(|| {
        let rate = (clock * 100 + all / 2) / all;
        (wide, high * lines, u32::try_from(rate).unwrap_or(0))
    });
    let size = (n(12, d[14] >> 4), n(13, d[14] & 15));
    // Some give the picture's shape (16 by 9) in place of its size.
    let size = (size.0 >= 50 && size.1 >= 30).then_some(size);
    (native, size)
}

/// A descriptor's text: it ends at a line end, and is filled up with spaces.
fn words(b: &[u8]) -> Option<String> {
    let end = b.iter().position(|c| *c == b'\n').unwrap_or(b.len());
    let text: String = b[..end]
        .iter()
        .filter(|c| (0x20..0x7F).contains(*c))
        .map(|c| char::from(*c))
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The name people know a maker by; the three letters for one that isn't here. The letters are
/// given out by the UEFI Forum, whose public list says whose they are.
pub fn maker_name(letters: &str) -> &str {
    match letters {
        "ACI" | "AUS" => "ASUS",
        "ACR" => "Acer",
        "AOC" => "AOC",
        "APP" => "Apple",
        "AUO" => "AU Optronics",
        "BNQ" => "BenQ",
        "BOE" => "BOE",
        "CMN" => "Innolux",
        "DEL" => "Dell",
        "ENC" => "EIZO",
        "GBT" => "Gigabyte",
        "GSM" => "LG",
        "HPN" | "HWP" => "HP",
        "IVM" => "iiyama",
        "LEN" => "Lenovo",
        "LGD" => "LG Display",
        "MSI" => "MSI",
        "NEC" => "NEC",
        "PHL" => "Philips",
        "SAM" => "Samsung",
        "SDC" => "Samsung Display",
        "SHP" => "Sharp",
        "SNY" => "Sony",
        "VSC" => "ViewSonic",
        other => other,
    }
}

/// The diagonal in inches, to a tenth.
pub fn inches((w, h): (u32, u32)) -> f64 {
    let mm = (f64::from(w).powi(2) + f64::from(h).powi(2)).sqrt();
    (mm / 25.4 * 10.0).round() / 10.0
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up monitor's block: 27 inches, 2560 x 1440 at 59.95 Hz, over DisplayPort.
    pub(crate) fn made_up() -> [u8; 128] {
        let mut b = [0u8; 128];
        b[..8].copy_from_slice(&HEADER);
        // "XMP", product 0x1234, serial 7, week 20 of 2024, EDID 1.4.
        let letters = [b'X', b'M', b'P'].map(|c| u16::from(c - b'A' + 1));
        let id = letters[0] << 10 | letters[1] << 5 | letters[2];
        b[8..10].copy_from_slice(&id.to_be_bytes());
        b[10..12].copy_from_slice(&0x1234u16.to_le_bytes());
        b[12] = 7;
        (b[16], b[17], b[18], b[19]) = (20, 34, 1, 4);
        // Digital, 10 bits, DisplayPort; 60 x 34 cm.
        (b[20], b[21], b[22]) = (0x80 | 3 << 4 | 5, 60, 34);
        // 241.5 MHz, 2560 + 160, 1440 + 41, 597 x 336 mm.
        b[54..72].copy_from_slice(&[
            0x56, 0x5E, 0x00, 0xA0, 0xA0, 0xA0, 0x29, 0x50, 48, 32, 53, 0, 0x55, 0x50, 0x21, 0, 0,
            0x1A,
        ]);
        text(&mut b, 72, 0xFC, "Paper 27");
        text(&mut b, 90, 0xFF, "MON-0042");
        seal(&mut b);
        b
    }

    fn text(b: &mut [u8; 128], at: usize, kind: u8, s: &str) {
        b[at..at + 5].copy_from_slice(&[0, 0, 0, kind, 0]);
        b[at + 5..at + 18].fill(b' ');
        b[at + 5..at + 5 + s.len()].copy_from_slice(s.as_bytes());
        b[at + 5 + s.len()] = b'\n';
    }

    /// Makes the checksum right.
    fn seal(b: &mut [u8; 128]) {
        b[127] = 0;
        let sum = b.iter().fold(0u8, |s, x| s.wrapping_add(*x));
        b[127] = sum.wrapping_neg();
    }

    #[test]
    fn a_monitor_says_what_it_is() {
        let e = read(&made_up()).expect("an EDID");
        assert_eq!(e.maker.as_deref(), Some("XMP"));
        assert_eq!(e.product, 0x1234);
        assert_eq!(e.name.as_deref(), Some("Paper 27"));
        assert_eq!(e.serial.as_deref(), Some("MON-0042"));
        assert_eq!((e.week, e.year, e.model_year), (Some(20), 2024, false));
        assert_eq!(e.native, Some((2560, 1440, 5995)));
        assert_eq!(e.size_mm, Some((597, 336)));
        assert_eq!(inches((597, 336)), 27.0);
        let input = Digital {
            bits: Some(10),
            connection: Some("DisplayPort"),
        };
        assert_eq!(e.digital, Some(input));
    }

    /// Without the texts and the timing: the number and the size in centimetres. An older EDID
    /// says nothing of its input but that it is digital.
    #[test]
    fn a_monitor_that_says_less() {
        let mut b = made_up();
        b[54..126].fill(0);
        b[19] = 3;
        b[16] = 0xFF;
        seal(&mut b);
        let e = read(&b).expect("an EDID");
        assert_eq!((e.name, e.native), (None, None));
        assert_eq!(e.serial.as_deref(), Some("7"));
        assert_eq!(e.size_mm, Some((600, 340)));
        assert_eq!((e.week, e.model_year), (None, true));
        assert_eq!(e.digital, Some(Digital::default()));
        b[12] = 0;
        b[20] = 0;
        seal(&mut b);
        let e = read(&b).expect("an EDID");
        assert_eq!((e.serial, e.digital), (None, None));
    }

    /// Any byte changed is noticed, a short one is none, and no content stops the reader.
    #[test]
    fn damaged_bytes_are_no_monitor() {
        let good = made_up();
        for n in 0..128 {
            let mut b = good;
            b[n] ^= 0x10;
            assert_eq!(read(&b), None, "byte {n}");
            assert_eq!(read(&good[..n]), None, "{n} bytes");
        }
        // With a right checksum, whatever is in it.
        let mut seed = 1u32;
        for _ in 0..2000 {
            let mut b = [0u8; 128];
            for x in &mut b {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *x = (seed >> 24) as u8;
            }
            b[..8].copy_from_slice(&HEADER);
            seal(&mut b);
            assert!(read(&b).is_some());
        }
    }
}
