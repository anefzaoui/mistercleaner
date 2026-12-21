//! The storage decoders on made-up answers: whole, cut short anywhere, and hostile (offsets,
//! counts and lengths that point outside, random bytes).

use crate::storage_decode::*;
use crate::testdata::Rng;
use crate::testdata_storage::*;

#[test]
fn a_descriptor_gives_the_drives_names() {
    let d = descriptor(&descriptor_bytes(
        17,
        false,
        ["", "ACME NV1 1TB", "2B2QEXM7", "S4EWNX0R1"],
    ))
    .unwrap();
    assert_eq!((d.bus, d.removable), (17, false));
    assert_eq!(d.vendor, None);
    assert_eq!(d.model.as_deref(), Some("ACME NV1 1TB"));
    assert_eq!(d.firmware.as_deref(), Some("2B2QEXM7"));
    assert_eq!(d.serial.as_deref(), Some("S4EWNX0R1"));
}

/// Windows 7 gives an ATA drive's serial number as hexadecimal of its byte-swapped text.
#[test]
fn a_serial_in_hexadecimal_reads_as_text() {
    let text = format!("{:>20}", "W3XM2P4");
    let whole: String = text
        .as_bytes()
        .chunks(2)
        .map(|p| format!("{:02x}{:02x}", p[1], p[0]))
        .collect();
    let d = descriptor(&descriptor_bytes(11, false, ["", "DISK", "1", &whole])).unwrap();
    assert_eq!(d.serial.as_deref(), Some("W3XM2P4"));
    // A serial that only looks like it stays.
    let d = descriptor(&descriptor_bytes(11, false, ["", "DISK", "1", "20202020"])).unwrap();
    assert_eq!(d.serial.as_deref(), Some("20202020"));
}

#[test]
fn a_descriptors_offsets_never_leave_the_buffer() {
    let mut b = descriptor_bytes(7, true, ["V", "M", "F", "S"]);
    for at in [12, 16, 20, 24] {
        b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    let d = descriptor(&b).unwrap();
    assert!(d.removable);
    assert_eq!(
        (d.vendor, d.model, d.firmware, d.serial),
        (None, None, None, None)
    );
    // An offset into the header isn't text either.
    let mut b = descriptor_bytes(7, true, ["V", "M", "F", "S"]);
    b[16..20].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(descriptor(&b).unwrap().model, None);
    // A name that never ends stops at the buffer's end; control characters are dropped.
    let mut b = descriptor_bytes(7, true, ["", "AB\u{1b}[2JCD", "", ""]);
    while b.last() == Some(&0) {
        b.pop();
    }
    assert_eq!(descriptor(&b).unwrap().model.as_deref(), Some("AB[2JCD"));
}

#[test]
fn small_answers_read() {
    let mut f = vec![0u8; 12];
    assert_eq!(flag(&f), Some(false));
    f[8] = 1;
    assert_eq!(flag(&f), Some(true));
    assert_eq!(flag(&f[..8]), None);

    let mut a = vec![0u8; 28];
    a[16..20].copy_from_slice(&512u32.to_le_bytes());
    a[20..24].copy_from_slice(&4096u32.to_le_bytes());
    assert_eq!(
        sectors(&a),
        Some(Sectors {
            logical: 512,
            physical: 4096
        })
    );
    assert_eq!(sectors(&[0; 28]), None, "no sector is 0 bytes");

    let g = geometry_bytes(1_000_204_886_016);
    assert_eq!(size(&g), Some(1_000_204_886_016));
    assert_eq!(size(&g[..31]), None);
    assert_eq!(size(&geometry_bytes(-1)), None, "a negative size");

    assert_eq!(number(&number_bytes(3)), Some(3));
    assert_eq!(number(&number_bytes(u32::MAX)), None, "no number");
}

#[test]
fn extents_read_and_a_count_past_the_buffer_is_refused() {
    let two = [(0, 1 << 20, 500), (2, 0, 700)];
    let b = extents_bytes(&two);
    let e = extents(&b).unwrap();
    assert_eq!(e.len(), 2);
    assert_eq!(
        e[1],
        Extent {
            disk: 2,
            offset: 0,
            length: 700
        }
    );
    let mut b = b;
    b[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(extents(&b), None);
}

#[test]
fn a_gpt_layout_reads() {
    let b = gpt_bytes(&[
        (1, 1 << 20, 100 << 20, EFI),
        (2, 101 << 20, 900 << 30, BASIC),
        (0, 0, 0, 0),
    ]);
    let l = layout(&b).unwrap();
    assert_eq!(
        l.style,
        Style::Gpt("{00112233-4455-6677-8899-AABBCCDDEEFF}".into())
    );
    assert_eq!(l.partitions.len(), 2, "an unused entry is no partition");
    assert_eq!(l.partitions[0].kind, PartitionKind::Gpt(EFI));
    assert_eq!(l.partitions[1].offset, 101 << 20);
    assert!(!l.cut);
}

#[test]
fn an_mbr_layout_reads() {
    let b = mbr_bytes(&[
        (1, 1 << 20, 500 << 20, 0x07, true),
        (0, 600 << 20, 1 << 30, 0x0F, false),
        (0, 0, 0, 0, false),
    ]);
    let l = layout(&b).unwrap();
    assert_eq!(l.style, Style::Mbr(0xDEAD_BEEF));
    assert_eq!(l.partitions.len(), 2);
    assert!(l.partitions[0].active && !l.partitions[1].active);
    assert_eq!(l.partitions[1].kind, PartitionKind::Mbr(0x0F));
}

#[test]
fn a_layout_cut_short_keeps_what_came_and_says_so() {
    let b = gpt_bytes(&[
        (1, 1 << 20, 100 << 20, EFI),
        (2, 101 << 20, 900 << 30, BASIC),
    ]);
    let l = layout(&b[..b.len() - 1]).unwrap();
    assert_eq!((l.partitions.len(), l.cut), (1, true));
    // A count no disk has: what is there, and no more.
    let mut b = b;
    b[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    let l = layout(&b).unwrap();
    assert_eq!((l.partitions.len(), l.cut), (2, true));
    // Negative places and lengths are no partition.
    let mut b = gpt_bytes(&[(1, 1 << 20, 100 << 20, EFI)]);
    b[48 + 8..48 + 16].copy_from_slice(&(-5i64).to_le_bytes());
    assert_eq!(layout(&b).unwrap().partitions.len(), 0);
    // An unknown style.
    let mut b = gpt_bytes(&[]);
    b[0] = 9;
    assert_eq!(layout(&b), None);
}

#[test]
fn a_temperature_reads_with_its_limits() {
    let b = temperature_bytes(70, 85, &[(0, 41), (1, 55)]);
    let t = temperature(&b).unwrap();
    assert_eq!((t.now, t.warning, t.critical), (41, Some(85), Some(70)));
    assert_eq!(t.others, [55]);
    // Limits and sensors "not reported" (0x8000), and values no drive has.
    let none = i16::MIN;
    let t = temperature(&temperature_bytes(none, none, &[(0, 38), (1, none)])).unwrap();
    assert_eq!((t.warning, t.critical), (None, None));
    assert!(t.others.is_empty());
    assert_eq!(temperature(&temperature_bytes(0, 0, &[(0, none)])), None);
    assert_eq!(temperature(&temperature_bytes(0, 0, &[(0, 3000)])), None);
    assert_eq!(temperature(&temperature_bytes(0, 0, &[])), None);
    // More sensors promised than came.
    let mut b = temperature_bytes(70, 85, &[(0, 41)]);
    b[12..14].copy_from_slice(&u16::MAX.to_le_bytes());
    assert_eq!(temperature(&b).unwrap().now, 41);
}

#[test]
fn a_protocol_answers_record_is_found_only_inside_it() {
    let data: Vec<u8> = (0..512).map(|n| n as u8).collect();
    let b = protocol_bytes(&data);
    assert_eq!(protocol(&b, 512), Some(&data[..]));
    assert_eq!(protocol(&b, 513), None, "less than asked for");
    assert_eq!(protocol(&b[..b.len() - 1], 512), None);
    for offset in [0u32, 8, u32::MAX, 0x7FFF_FFFF, 41] {
        let mut b = b.clone();
        b[8 + 16..8 + 20].copy_from_slice(&offset.to_le_bytes());
        assert_eq!(protocol(&b, 512), None, "offset {offset}");
    }
    let mut b = b;
    b[8 + 20..8 + 24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(protocol(&b, 512), Some(&data[..]), "a length past the end");
}

#[test]
fn an_ata_identity_reads() {
    let i = ata_identity(&ata_bytes(7200, 0b1110, 0b0110)).unwrap();
    assert_eq!(i.model.as_deref(), Some("ACME SPINNER 4TB"));
    assert_eq!(i.serial.as_deref(), Some("WX12SECRET"));
    assert_eq!(i.firmware.as_deref(), Some("82.00A82"));
    assert_eq!((i.speed, i.speed_max), (Some(3), Some(3)));
    assert_eq!(i.rotation, Some(Rotation::Rpm(7200)));
    assert_eq!(i.form, Some("3.5 inch"));
    let i = ata_identity(&ata_bytes(1, 0b0110, 0)).unwrap();
    assert_eq!(i.rotation, Some(Rotation::None));
    assert_eq!((i.speed, i.speed_max), (None, Some(2)));
    // Values the standard keeps for later say nothing; nor does an empty or full record.
    assert_eq!(ata_identity(&ata_bytes(3, 0, 0)).unwrap().rotation, None);
    assert_eq!(ata_identity(&[0; 512]), None);
    assert_eq!(ata_identity(&[0xFF; 512]), None);
}

#[test]
fn an_nvme_identity_reads() {
    let i = nvme_identity(&nvme_identity_bytes()).unwrap();
    assert_eq!(i.model.as_deref(), Some("ACME NV1 1TB"));
    assert_eq!(i.serial.as_deref(), Some("NV1SECRET"));
    assert_eq!(i.firmware.as_deref(), Some("2B2QEXM7"));
    assert_eq!(i.version.as_deref(), Some("1.4"));
    assert_eq!((i.warning, i.critical), (Some(82), Some(85)));
    assert_eq!(nvme_identity(&[0; 4096]), None);
}

#[test]
fn an_nvme_health_log_reads() {
    let h = nvme_health(&nvme_health_bytes(0, 3)).unwrap();
    assert_eq!(
        (h.warnings, h.used, h.spare, h.spare_threshold),
        (0, 3, 100, 10)
    );
    assert_eq!(h.temperature, Some(41));
    assert_eq!(h.read, 2_000 * 512_000);
    assert_eq!(h.written, 4_000 * 512_000);
    assert_eq!((h.power_cycles, h.power_on_hours), (321, 6543));
    assert_eq!((h.unsafe_shutdowns, h.media_errors), (12, 0));
    // Counters are 128 bits wide: the largest saturate.
    let mut b = nvme_health_bytes(0, 255);
    b[32..48].fill(0xFF);
    b[128..144].fill(0xFF);
    let h = nvme_health(&b).unwrap();
    assert_eq!(
        (h.read, h.power_on_hours, h.used),
        (u64::MAX, u64::MAX, 255)
    );
    assert_eq!(nvme_health(&[0; 512]), None, "an empty log says nothing");
}

#[test]
fn smart_data_reads_and_a_wrong_checksum_gives_no_attributes() {
    let b = smart_bytes(
        0,
        &[(5, 100, 100, 0), (9, 97, 97, 12_345), (194, 64, 50, 36)],
    );
    let s = smart(&b).unwrap();
    assert!(!s.fails);
    assert_eq!(s.attributes.len(), 3);
    assert_eq!(
        s.attributes[1],
        Attribute {
            id: 9,
            value: 97,
            worst: 97,
            raw: 12_345
        }
    );
    let mut bad = b.clone();
    bad[40] ^= 1;
    assert_eq!(smart(&bad).unwrap().attributes, []);
    // The forecast alone: no attributes, or no data after it at all.
    assert!(smart(&smart_bytes(1, &[])).unwrap().fails);
    assert!(smart(&1u32.to_le_bytes()).unwrap().fails);
    assert_eq!(smart(&[1, 0]), None);
}

/// Every whole answer, by the decoder that reads it.
fn whole() -> Vec<Vec<u8>> {
    vec![
        descriptor_bytes(11, true, ["ACME", "DISK", "1.0", "S3CRET"]),
        geometry_bytes(1 << 40),
        number_bytes(1),
        extents_bytes(&[(0, 0, 5), (1, 0, 6)]),
        gpt_bytes(&[(1, 5, 5, EFI), (2, 10, 5, BASIC)]),
        mbr_bytes(&[(1, 5, 5, 7, true)]),
        temperature_bytes(70, 80, &[(0, 40), (1, 45)]),
        protocol_bytes(&nvme_health_bytes(1, 2)),
        ata_bytes(5400, 6, 4),
        nvme_identity_bytes(),
        nvme_health_bytes(0, 1),
        smart_bytes(0, &[(5, 100, 100, 1)]),
    ]
}

fn decode_all(b: &[u8]) {
    let _ = (descriptor(b), flag(b), sectors(b), size(b), number(b));
    let _ = (extents(b), layout(b), temperature(b), smart(b));
    let _ = (ata_identity(b), nvme_identity(b), nvme_health(b));
    for want in [0, 1, 512, 4096] {
        let _ = protocol(b, want).map(<[u8]>::len);
    }
}

#[test]
fn answers_cut_anywhere_never_panic() {
    for b in whole() {
        for n in 0..=b.len() {
            decode_all(&b[..n]);
        }
    }
}

#[test]
fn hostile_and_random_answers_never_panic() {
    let mut rng = Rng(0x5EED_D15C);
    let whole = whole();
    for n in 0..6000 {
        let b = if n % 2 == 0 {
            let len = rng.below(700);
            rng.bytes(len)
        } else {
            // A real-looking one with a few 32-bit fields made extreme.
            let mut b = whole[rng.below(whole.len())].clone();
            for _ in 0..4 {
                let at = rng.below(b.len().saturating_sub(3).min(64));
                let v = [0, 1, 0x7FFF_FFFF, 0x8000_0000, u32::MAX][rng.below(5)];
                b[at..at + 4].copy_from_slice(&u32::to_le_bytes(v));
            }
            b
        };
        decode_all(&b);
    }
}
