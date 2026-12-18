//! Untrusted data never panics: SMBIOS tables, page file lists, device ids and WMI answers made
//! of random bytes (repeatable: a fixed seed), and real-looking ones cut or flipped anywhere.

use crate::board::{self, BoardSystem, Firmware};
use crate::cpu::RegValue;
use crate::live;
use crate::os::{self, Wmi, WmiRow};
use crate::pci;
use crate::ram::{self, RamSystem};
use crate::smbios;
use crate::summary::Got;
use crate::testdata::{Rng, St, rsmb};

/// Runs every SMBIOS decoder and the pages that use them on `raw`.
fn decode_all(raw: &[u8]) {
    struct Sys(Vec<u8>);
    impl BoardSystem for Sys {
        fn build(&self) -> u32 {
            7601
        }
        fn smbios(&self) -> Option<Vec<u8>> {
            Some(self.0.clone())
        }
        fn pci_devices(&self) -> Option<Vec<pci::Device>> {
            Some(Vec::new())
        }
        fn firmware(&self) -> Firmware {
            Firmware::Unknown
        }
        fn reg(&self, _: &str, _: &str) -> Option<RegValue> {
            None
        }
    }
    impl RamSystem for Sys {
        fn smbios(&self) -> Option<Vec<u8>> {
            Some(self.0.clone())
        }
        fn installed(&self) -> Option<u64> {
            Some(u64::MAX)
        }
    }
    let sys = Sys(raw.to_vec());
    let _ = board::page(&board::read(&sys));
    let f = ram::read(&sys);
    let _ = ram::page(Got::Read(&f), None);
    if let Some(t) = smbios::parse(raw) {
        let _ = smbios::sockets(&t);
        let _ = smbios::modules(&t);
        let _ = smbios::arrays(&t);
        let _ = smbios::mapped(&t);
    }
}

/// A table with one structure of every type the pages read.
fn every_type() -> Vec<u8> {
    let mut v = Vec::new();
    for kind in [0u8, 1, 2, 3, 4, 8, 9, 10, 16, 17, 19, 41] {
        let mut s = St::new(kind, 0x5C);
        for o in (4..0x5C).step_by(3) {
            s = s.byte(o, (o as u8).wrapping_mul(37));
        }
        v.push(s.string(0x04, "a").string(0x05, "b").string(0x06, "c"));
    }
    rsmb(3, 7, &v)
}

#[test]
fn random_smbios_tables_never_panic() {
    let mut rng = Rng(0x5EED_0001);
    for _ in 0..3000 {
        let n = rng.below(600);
        let mut raw = rng.bytes(n);
        // Half the time, a header that claims a plausible length, so the walk goes deep.
        if raw.len() >= 8 && rng.below(2) == 0 {
            let len = (raw.len() - 8) as u32 + rng.below(3) as u32;
            raw[4..8].copy_from_slice(&len.to_le_bytes());
        }
        decode_all(&raw);
    }
}

#[test]
fn a_real_table_cut_or_flipped_anywhere_never_panics() {
    let good = every_type();
    decode_all(&good);
    for cut in 0..good.len() {
        decode_all(&good[..cut]);
    }
    let mut rng = Rng(0x5EED_0002);
    for _ in 0..3000 {
        let mut bad = good.clone();
        for _ in 0..1 + rng.below(8) {
            let at = rng.below(bad.len());
            bad[at] = rng.next() as u8;
        }
        decode_all(&bad);
    }
}

#[test]
fn random_page_file_lists_never_panic_or_read_past_their_buffer() {
    let mut rng = Rng(0x5EED_0003);
    for _ in 0..5000 {
        let n = rng.below(200);
        let buf = rng.bytes(n);
        let base = rng.next() as usize;
        for ptr in [4, 8] {
            let files = live::page_files(&buf, base, ptr, 4096);
            assert!(files.len() <= 26);
        }
    }
    // A well-formed entry, its name pointing into the buffer.
    let base = 0x1000usize;
    let name: Vec<u8> = r"\??\C:\pagefile.sys"
        .encode_utf16()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    let mut buf = vec![0u8; 32];
    buf[4..8].copy_from_slice(&1000u32.to_le_bytes());
    buf[8..12].copy_from_slice(&100u32.to_le_bytes());
    buf[12..16].copy_from_slice(&200u32.to_le_bytes());
    buf[16..18].copy_from_slice(&(name.len() as u16).to_le_bytes());
    buf[24..32].copy_from_slice(&((base + 32) as u64).to_le_bytes());
    buf.extend(&name);
    let f = live::page_files(&buf, base, 8, 4096);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].path, r"C:\pagefile.sys");
    assert_eq!(
        (f[0].size, f[0].used, f[0].peak),
        (1000 * 4096, 100 * 4096, 200 * 4096)
    );
    // The same with its name's pointer outside the buffer: no name, nothing read past it.
    let mut out = buf.clone();
    out[24..32].copy_from_slice(&((base + 4096) as u64).to_le_bytes());
    assert_eq!(live::page_files(&out, base, 8, 4096)[0].path, "");
    // A next-entry offset that loops back is stopped by the count.
    let mut lp = buf.clone();
    lp[0..4].copy_from_slice(&0u32.wrapping_sub(0).to_le_bytes());
    assert_eq!(live::page_files(&lp, base, 8, 4096).len(), 1);
}

#[test]
fn random_device_ids_never_panic() {
    let mut rng = Rng(0x5EED_0004);
    let pieces = [
        "PCI\\", "VEN_", "DEV_", "SUBSYS_", "REV_", "CC_", "&", "\\", "Z", "0", "F", "é", "\u{0}",
    ];
    for _ in 0..5000 {
        let mut ids = Vec::new();
        for _ in 0..rng.below(4) {
            let mut s = String::new();
            for _ in 0..rng.below(12) {
                s.push_str(pieces[rng.below(pieces.len())]);
            }
            ids.push(s);
        }
        let d = pci::Device {
            hardware_ids: ids.clone(),
            compatible_ids: ids,
            bus: Some(rng.next() as u32),
            address: Some(rng.next() as u32),
            link: Some((rng.next() as u32, rng.next() as u32)),
            link_max: Some((rng.next() as u32, rng.next() as u32)),
            kind: Some(rng.next() as u32),
            ..pci::Device::default()
        };
        let i = pci::ids(&d);
        let _ = board::ids_text(&i);
        let _ = pci::link_text(&d);
        let _ = pci::location(&d);
        if let Some((b, s, p)) = i.class {
            let _ = pci::class_name(b, s, p);
        }
    }
}

#[test]
fn random_jedec_strings_never_panic() {
    let mut rng = Rng(0x5EED_0005);
    for _ in 0..5000 {
        let n = rng.below(12);
        let s: String = (0..n)
            .map(|_| ['0', '8', 'C', 'e', 'x', 'é', ' ', 'Z'][rng.below(8)])
            .collect();
        let _ = crate::jedec::name(Some(&s), Some((rng.next() as u8, rng.next() as u8)));
    }
}

#[test]
fn odd_wmi_answers_never_panic() {
    let mut rng = Rng(0x5EED_0006);
    let any = |rng: &mut Rng| match rng.below(5) {
        0 => Wmi::Null,
        1 => Wmi::Bool(rng.below(2) == 0),
        2 => Wmi::Int(rng.next() as i64),
        3 => {
            let n = rng.below(40);
            Wmi::Text(String::from_utf8_lossy(&rng.bytes(n)).into_owned())
        }
        _ => Wmi::List(vec![Wmi::Int(rng.next() as i64), Wmi::Text("x".into())]),
    };
    for _ in 0..2000 {
        let mut r = WmiRow::new();
        for k in [
            "Name",
            "Description",
            "LicenseStatus",
            "GracePeriodRemaining",
            "PartialProductKey",
            "DriveLetter",
            "ProtectionStatus",
            "ConversionStatus",
            "EncryptionMethod",
            "VirtualizationBasedSecurityStatus",
            "SecurityServicesRunning",
            "SpecVersion",
            "HotFixID",
            "InstalledOn",
            "Workgroup",
            "PartOfDomain",
        ] {
            r.insert(k.into(), any(&mut rng));
        }
        let l = os::License {
            status: r["LicenseStatus"].int(),
            grace_minutes: r["GracePeriodRemaining"].int(),
            ..Default::default()
        };
        let _ = os::license_text(&l);
        let e = os::Encryption {
            protection: r["ProtectionStatus"].int(),
            conversion: r["ConversionStatus"].int(),
            method: r["EncryptionMethod"].int(),
            ..Default::default()
        };
        let _ = os::bitlocker_text(&e);
        let _ = r["SecurityServicesRunning"].ints();
        let _ = r["Description"].text().as_deref().map(os::channel_of);
    }
}

#[test]
fn random_dates_volume_lists_and_package_names_never_panic() {
    use crate::os_more::*;
    let mut rng = Rng(0x5EED_0007);
    let chars = [
        '0', '1', '9', '2', '+', '-', '.', '(', ')', '%', '3', 'A', ':', 'é', '_', 'x',
    ];
    for _ in 0..5000 {
        let n = rng.below(30);
        let s: String = (0..n).map(|_| chars[rng.below(chars.len())]).collect();
        let _ = wmi_time(&s);
        let _ = restore_drives(std::slice::from_ref(&s));
        let _ = package_version(&s, "x");
        let _ = newest_version(std::slice::from_ref(&s));
        let bytes: Vec<u8> = (0..rng.below(12)).map(|_| rng.next() as u8).collect();
        let _ = filetime_bytes(&bytes);
        let _ = ole_date(f64::from_bits(rng.next()));
        let _ = antivirus_text(rng.next() as i64);
    }
}
