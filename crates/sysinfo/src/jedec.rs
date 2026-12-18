//! Memory makers by their JEDEC code (JEP106): the continuation codes before it (the "bank",
//! less one) and the maker's id byte, as SMBIOS 3.2's module and controller maker fields and
//! many firmwares' maker strings ("80CE", "859B") give them. Only makers of memory modules and
//! chips people meet in PCs are listed; any other code is shown as it is.

/// A maker's name by (continuation codes, id byte with its parity bit).
pub fn maker(bank: u8, id: u8) -> Option<&'static str> {
    Some(match (bank & 0x7F, id) {
        (0, 0x01) => "AMD",
        (0, 0x2C) => "Micron",
        (0, 0x89) => "Intel",
        (0, 0xAD) => "SK hynix",
        (0, 0xCE) => "Samsung",
        (1, 0x4F) => "Transcend",
        (1, 0x7A) => "Apacer",
        (1, 0x98) => "Kingston",
        (2, 0x9E) => "Corsair",
        (2, 0xFE) => "Elpida",
        (3, 0x0B) => "Nanya",
        (4, 0x43) => "Ramaxel",
        (4, 0xCB) => "ADATA",
        (4, 0xCD) => "G.Skill",
        (4, 0xEF) => "Team Group",
        (5, 0x9B) => "Crucial",
        _ => return None,
    })
}

/// The code as people write it: "80CE" (continuation codes with parity, then the id).
pub fn code(bank: u8, id: u8) -> String {
    // The continuation count's byte carries odd parity in its top bit, as the firmware stores it.
    let b = bank & 0x7F;
    let with_parity = if b.count_ones().is_multiple_of(2) {
        b | 0x80
    } else {
        b
    };
    format!("{with_parity:02X}{id:02X}")
}

/// A maker string that is a JEDEC code ("80CE", "0x80CE", "80CE0000"): its bank and id.
pub fn parse(s: &str) -> Option<(u8, u8)> {
    let t = s.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    // Only hex digits make a code; checked first, so the cuts below fall on character bounds.
    if !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    // Some firmwares pad it with zeros to 8 or 16 digits.
    let t = if t.len() > 4 && t[4..].bytes().all(|b| b == b'0') {
        &t[..4]
    } else {
        t
    };
    if t.len() != 4 {
        return None;
    }
    let bank = u8::from_str_radix(&t[..2], 16).ok()?;
    let id = u8::from_str_radix(&t[2..], 16).ok()?;
    Some((bank & 0x7F, id))
}

/// A module's maker as the page shows it: its name, from the string or the code, with the
/// code when that is all the firmware gave ("Samsung (JEDEC 80CE)").
pub fn name(text: Option<&str>, id: Option<(u8, u8)>) -> Option<String> {
    let from_text = text.and_then(parse);
    match (text, from_text.or(id)) {
        (Some(t), None) => Some(t.to_string()),
        (Some(t), Some(_)) if from_text.is_none() => Some(t.to_string()),
        (_, Some((b, i))) => Some(match maker(b, i) {
            Some(n) => format!("{n} (JEDEC {})", code(b, i)),
            None => format!("JEDEC {}", code(b, i)),
        }),
        (None, None) => None,
    }
}
