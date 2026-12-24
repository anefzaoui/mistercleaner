//! Numbers out of bytes, `None` past the end: what a disk says is never indexed directly.

fn take<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub fn u8(b: &[u8], at: usize) -> Option<u8> {
    b.get(at).copied()
}

pub fn u16(b: &[u8], at: usize) -> Option<u16> {
    take(b, at).map(u16::from_le_bytes)
}

pub fn u32(b: &[u8], at: usize) -> Option<u32> {
    take(b, at).map(u32::from_le_bytes)
}

pub fn u64(b: &[u8], at: usize) -> Option<u64> {
    take(b, at).map(u64::from_le_bytes)
}

pub fn u16_be(b: &[u8], at: usize) -> Option<u16> {
    take(b, at).map(u16::from_be_bytes)
}

pub fn u32_be(b: &[u8], at: usize) -> Option<u32> {
    take(b, at).map(u32::from_be_bytes)
}

pub fn u64_be(b: &[u8], at: usize) -> Option<u64> {
    take(b, at).map(u64::from_be_bytes)
}

/// UTF-16 text; a half of a pair on its own becomes U+FFFD.
pub fn text(b: &[u8]) -> String {
    let units = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c));
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}
