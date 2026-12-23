//! Made-up storage answers for the tests, as Windows and the drives lay them out. No byte is
//! from a real drive.

pub const EFI: u128 = 0xC12A7328_F81F_11D2_BA4B_00A0C93EC93B;
pub const BASIC: u128 = 0xEBD0A0A2_B9E5_4433_87C0_68B6B72699C7;

fn put(b: &mut [u8], at: usize, v: &[u8]) {
    b[at..at + v.len()].copy_from_slice(v);
}

/// Vendor, model, firmware and serial (empty: not given).
pub fn descriptor_bytes(bus: u32, removable: bool, texts: [&str; 4]) -> Vec<u8> {
    let mut b = vec![0u8; 40];
    b[10] = removable as u8;
    put(&mut b, 28, &bus.to_le_bytes());
    for (n, t) in texts.iter().enumerate() {
        if !t.is_empty() {
            let at = b.len() as u32;
            put(&mut b, 12 + 4 * n, &at.to_le_bytes());
            b.extend(t.bytes());
            b.push(0);
        }
    }
    let len = b.len() as u32;
    put(&mut b, 0, &40u32.to_le_bytes());
    put(&mut b, 4, &len.to_le_bytes());
    b
}

pub fn flag_bytes(on: bool) -> Vec<u8> {
    let mut b = vec![0u8; 12];
    b[8] = on as u8;
    b
}

pub fn sectors_bytes(logical: u32, physical: u32) -> Vec<u8> {
    let mut b = vec![0u8; 28];
    put(&mut b, 16, &logical.to_le_bytes());
    put(&mut b, 20, &physical.to_le_bytes());
    b
}

pub fn geometry_bytes(size: i64) -> Vec<u8> {
    let mut b = vec![0u8; 112];
    put(&mut b, 20, &512u32.to_le_bytes());
    put(&mut b, 24, &size.to_le_bytes());
    b
}

pub fn number_bytes(n: u32) -> Vec<u8> {
    let mut b = vec![0u8; 12];
    put(&mut b, 0, &7u32.to_le_bytes());
    put(&mut b, 4, &n.to_le_bytes());
    b
}

/// Drive, offset, length.
pub fn extents_bytes(e: &[(u32, u64, u64)]) -> Vec<u8> {
    let mut b = vec![0u8; 8 + 24 * e.len()];
    put(&mut b, 0, &(e.len() as u32).to_le_bytes());
    for (n, (disk, offset, length)) in e.iter().enumerate() {
        let at = 8 + 24 * n;
        put(&mut b, at, &disk.to_le_bytes());
        put(&mut b, at + 8, &offset.to_le_bytes());
        put(&mut b, at + 16, &length.to_le_bytes());
    }
    b
}

/// A GUID as Windows keeps it: its first three parts little-endian.
fn guid(g: u128) -> [u8; 16] {
    let mut b = g.to_be_bytes();
    b[0..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    b
}

/// Number, offset, length, type.
pub fn gpt_bytes(parts: &[(u32, u64, u64, u128)]) -> Vec<u8> {
    let mut b = vec![0u8; 48 + 144 * parts.len()];
    put(&mut b, 0, &1u32.to_le_bytes());
    put(&mut b, 4, &(parts.len() as u32).to_le_bytes());
    put(&mut b, 8, &guid(0x00112233_4455_6677_8899_AABBCCDDEEFF));
    for (n, (number, offset, length, kind)) in parts.iter().enumerate() {
        let at = 48 + 144 * n;
        put(&mut b, at, &1u32.to_le_bytes());
        put(&mut b, at + 8, &offset.to_le_bytes());
        put(&mut b, at + 16, &length.to_le_bytes());
        put(&mut b, at + 24, &number.to_le_bytes());
        put(&mut b, at + 32, &guid(*kind));
    }
    b
}

/// Number, offset, length, type, active.
pub fn mbr_bytes(parts: &[(u32, u64, u64, u8, bool)]) -> Vec<u8> {
    let mut b = vec![0u8; 48 + 144 * parts.len()];
    put(&mut b, 4, &(parts.len() as u32).to_le_bytes());
    put(&mut b, 8, &0xDEAD_BEEFu32.to_le_bytes());
    for (n, (number, offset, length, kind, active)) in parts.iter().enumerate() {
        let at = 48 + 144 * n;
        put(&mut b, at + 8, &offset.to_le_bytes());
        put(&mut b, at + 16, &length.to_le_bytes());
        put(&mut b, at + 24, &number.to_le_bytes());
        b[at + 32] = *kind;
        b[at + 33] = *active as u8;
    }
    b
}

/// Critical, warning, then each sensor's index and value.
pub fn temperature_bytes(critical: i16, warning: i16, sensors: &[(u16, i16)]) -> Vec<u8> {
    let mut b = vec![0u8; 24 + 16 * sensors.len()];
    put(&mut b, 8, &critical.to_le_bytes());
    put(&mut b, 10, &warning.to_le_bytes());
    put(&mut b, 12, &(sensors.len() as u16).to_le_bytes());
    for (n, (index, v)) in sensors.iter().enumerate() {
        put(&mut b, 24 + 16 * n, &index.to_le_bytes());
        put(&mut b, 26 + 16 * n, &v.to_le_bytes());
    }
    b
}

/// A drive's record as `STORAGE_PROTOCOL_DATA_DESCRIPTOR` carries it.
pub fn protocol_bytes(data: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 48];
    put(&mut b, 0, &48u32.to_le_bytes());
    put(&mut b, 4, &48u32.to_le_bytes());
    put(&mut b, 8 + 16, &40u32.to_le_bytes());
    put(&mut b, 8 + 20, &(data.len() as u32).to_le_bytes());
    b.extend(data);
    b
}

/// Text in an ATA identity: each pair of characters swapped, padded with spaces.
fn swapped(b: &mut [u8], word: usize, words: usize, s: &str) {
    let mut t = format!("{s:<w$}", w = words * 2).into_bytes();
    for p in t.chunks_mut(2) {
        p.swap(0, 1);
    }
    put(b, word * 2, &t);
}

pub fn ata_bytes(rotation: u16, sata: u16, sata_now: u16) -> Vec<u8> {
    let mut b = vec![0u8; 512];
    swapped(&mut b, 10, 10, "WX12SECRET");
    swapped(&mut b, 23, 4, "82.00A82");
    swapped(&mut b, 27, 20, "ACME SPINNER 4TB");
    put(&mut b, 76 * 2, &sata.to_le_bytes());
    put(&mut b, 77 * 2, &sata_now.to_le_bytes());
    put(&mut b, 168 * 2, &2u16.to_le_bytes());
    put(&mut b, 217 * 2, &rotation.to_le_bytes());
    b
}

pub fn nvme_identity_bytes() -> Vec<u8> {
    let mut b = vec![0u8; 4096];
    put(&mut b, 4, format!("{:<20}", "NV1SECRET").as_bytes());
    put(&mut b, 24, format!("{:<40}", "ACME NV1 1TB").as_bytes());
    put(&mut b, 64, b"2B2QEXM7");
    put(&mut b, 80, &0x0001_0400u32.to_le_bytes());
    put(&mut b, 266, &355u16.to_le_bytes());
    put(&mut b, 268, &358u16.to_le_bytes());
    b
}

pub fn nvme_health_bytes(warnings: u8, used: u8) -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0] = warnings;
    put(&mut b, 1, &314u16.to_le_bytes());
    b[3] = 100;
    b[4] = 10;
    b[5] = used;
    for (at, v) in [
        (32, 2_000u128),
        (48, 4_000),
        (112, 321),
        (128, 6543),
        (144, 12),
    ] {
        put(&mut b, at, &v.to_le_bytes());
    }
    b
}

/// The forecast, then SMART data: each attribute's id, value, worst and raw.
pub fn smart_bytes(fails: u32, attributes: &[(u8, u8, u8, u64)]) -> Vec<u8> {
    let mut b = vec![0u8; 516];
    put(&mut b, 0, &fails.to_le_bytes());
    b[4] = 16;
    for (n, (id, value, worst, raw)) in attributes.iter().enumerate() {
        let at = 4 + 2 + 12 * n;
        b[at] = *id;
        b[at + 3] = *value;
        b[at + 4] = *worst;
        put(&mut b, at + 5, &raw.to_le_bytes()[..6]);
    }
    let sum = b[4..515].iter().fold(0u8, |a, &x| a.wrapping_add(x));
    b[515] = 0u8.wrapping_sub(sum);
    b
}
