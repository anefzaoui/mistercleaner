//! CPUID decoding, Windows' processor records, SMBIOS and the CPU page, on fixtures.

use crate::copy;
use crate::cpu::{self, ClockSample, CpuSystem, RegValue};
use crate::cpuid::{CoreType, Cpuid, Ident, Leaves, Thread};
use crate::fmt;
use crate::model::*;
use crate::smbios;
use crate::topology::{self, CacheKind, Lp};

fn words(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.resize(48, 0);
    b.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn bits(list: &[u8]) -> u32 {
    list.iter().fold(0, |a, b| a | (1 << b))
}

/// A hybrid Intel desktop processor (family 6, model 0xB7, stepping 1), as recorded leaves.
fn intel() -> Leaves {
    let w = words("13th Gen Intel(R) Core(TM) i9-13900K    ");
    let mut v = vec![
        ((0, 0), [0x20, 0x756E_6547, 0x6C65_746E, 0x4965_6E69]),
        (
            (1, 0),
            [
                0x000B_0671,
                0x0010_0800,
                bits(&[
                    0, 1, 5, 9, 12, 13, 19, 20, 21, 22, 23, 25, 26, 27, 28, 29, 30,
                ]),
                bits(&[0, 4, 6, 8, 9, 11, 12, 14, 15, 16, 19, 23, 24, 25, 26, 28]),
            ],
        ),
        ((6, 0), [0b10, 0, 0, 0]),
        (
            (7, 0),
            [
                2,
                bits(&[3, 5, 7, 8, 9, 18, 19, 20, 23, 24, 29]),
                bits(&[2, 8, 9, 10, 22]),
                bits(&[14, 15, 26, 27, 31]),
            ],
        ),
        ((7, 1), [bits(&[4]), 0, 0, 0]),
        ((0xB, 0), [1, 2, 1 << 8, 16]),
        ((0x16, 0), [3000, 5800, 100, 0]),
        ((0x1A, 0), [0x40 << 24, 0, 0, 0]),
        ((0x8000_0000, 0), [0x8000_0008, 0, 0, 0]),
        (
            (0x8000_0001, 0),
            [0, 0, bits(&[0, 5, 8]), bits(&[11, 20, 26, 27, 29])],
        ),
        ((0x8000_0007, 0), [0, 0, 0, 1 << 8]),
        ((0x8000_0008, 0), [0x3027, 0, 0, 0]),
    ];
    for (k, leaf) in (0x8000_0002..=0x8000_0004).enumerate() {
        let c = &w[k * 4..k * 4 + 4];
        v.push(((leaf, 0), [c[0], c[1], c[2], c[3]]));
    }
    Leaves(v)
}

/// An AMD processor (family 0x19, model 0x21), without leaf 0x16.
fn amd() -> Leaves {
    let w = words("AMD Ryzen 7 5800X 8-Core Processor             ");
    let mut v = vec![
        ((0, 0), [0x10, 0x6874_7541, 0x444D_4163, 0x6974_6E65]),
        (
            (1, 0),
            [0x00A2_0F10, 0, bits(&[0, 23, 28]), bits(&[0, 25, 26])],
        ),
        ((0x8000_0000, 0), [0x8000_0020, 0, 0, 0]),
        ((0x8000_0001, 0), [0, 0, bits(&[2, 6, 22]), bits(&[20, 29])]),
        ((0x8000_001E, 0), [0, 1 << 8, 0, 0]),
    ];
    for (k, leaf) in (0x8000_0002..=0x8000_0004).enumerate() {
        let c = &w[k * 4..k * 4 + 4];
        v.push(((leaf, 0), [c[0], c[1], c[2], c[3]]));
    }
    Leaves(v)
}

/// `base` with Windows running on Hyper-V (its root partition): the hypervisor bit, the vendor
/// leaf, the root's privileges, and VMX hidden.
fn hyperv(base: Leaves) -> Leaves {
    let mut v = base.0;
    for e in &mut v {
        if e.0 == (1, 0) {
            e.1[2] = (e.1[2] | 1 << 31) & !(1 << 5);
        }
    }
    v.push((
        (0x4000_0000, 0),
        [0x4000_000B, 0x7263_694D, 0x666F_736F, 0x7648_2074],
    ));
    v.push(((0x4000_0003, 0), [0, 1, 0, 0]));
    Leaves(v)
}

#[test]
fn cpuid_decodes_the_name_family_model_stepping_and_clocks() {
    let id = Ident::read(&intel());
    assert_eq!(id.vendor, "GenuineIntel");
    assert_eq!(id.maker(), "Intel");
    assert_eq!(id.brand, "13th Gen Intel(R) Core(TM) i9-13900K");
    assert_eq!(
        (
            id.base_family,
            id.ext_family,
            id.base_model,
            id.ext_model,
            id.stepping
        ),
        (6, 0, 7, 0xB, 1)
    );
    assert_eq!((id.family, id.model), (6, 0xB7));
    assert_eq!(
        (id.base_mhz, id.max_mhz, id.bus_mhz),
        (Some(3000), Some(5800), Some(100))
    );
    assert_eq!((id.phys_bits, id.virt_bits), (Some(39), Some(48)));
    assert_eq!(id.threads_per_core, Some(2));
    assert_eq!(id.clflush_line, Some(64));
    assert_eq!(id.hypervisor, None);
}

#[test]
fn cpuid_names_each_feature_bit() {
    let id = Ident::read(&intel());
    for has in [
        "SSE4.2",
        "AVX",
        "AVX2",
        "AES",
        "SHA",
        "FMA3",
        "VT-x",
        "x86-64",
        "NX",
        "POPCNT",
        "AVX-VNNI",
        "Hybrid",
        "Turbo Boost",
        "Invariant TSC",
        "SMEP",
        "SMAP",
        "LZCNT",
    ] {
        assert!(id.has(has), "{has}");
    }
    for hasnt in ["AVX-512F", "AMD-V", "SSE4a", "SGX", "3DNow!", "FMA4"] {
        assert!(!id.has(hasnt), "{hasnt}");
    }
    let (yes, no) = id.split(crate::cpuid::Group::Instructions);
    assert!(yes.iter().any(|f| f.name == "AVX2"));
    assert!(no.iter().any(|f| f.name == "AVX-512F"));
    // Every flag's name is unique, so a copy names each once.
    let mut names: Vec<&str> = crate::cpuid::FLAGS.iter().map(|f| f.name).collect();
    names.sort_unstable();
    let n = names.len();
    names.dedup();
    assert_eq!(names.len(), n);
}

#[test]
fn amd_family_and_model_add_their_extended_parts() {
    let id = Ident::read(&amd());
    assert_eq!(id.maker(), "AMD");
    assert_eq!((id.family, id.model, id.stepping), (0x19, 0x21, 0));
    assert_eq!((id.base_family, id.ext_family), (0xF, 0xA));
    assert!(id.has("AMD-V") && id.has("SSE4a") && !id.has("VT-x"));
    assert_eq!(id.base_mhz, None);
    // AMD's topology leaf: 2 threads per core.
    assert_eq!(id.threads_per_core, Some(2));
    assert_eq!(cpu::short_name(&id.brand), "AMD Ryzen 7 5800X");
}

#[test]
fn a_hyper_v_root_is_told_from_a_virtual_machine() {
    let id = Ident::read(&hyperv(intel()));
    let h = id.hypervisor.clone().unwrap();
    assert_eq!(h.vendor, "Microsoft Hv");
    assert!(h.root);
    // Under Hyper-V, Windows doesn't see VMX.
    assert!(!id.has("VT-x"));
    // Without the root's privilege: a virtual machine.
    let mut guest = hyperv(intel()).0;
    guest.retain(|e| e.0 != (0x4000_0003, 0));
    let id = Ident::read(&Leaves(guest));
    assert!(!id.hypervisor.unwrap().root);
}

#[test]
fn each_thread_reads_its_apic_id_and_core_type() {
    let t = Thread::read(&intel());
    assert_eq!(t.apic, 16);
    assert_eq!(t.core_type, Some(CoreType::Performance));
    // Without topology leaves, leaf 1's 8-bit id; not hybrid, no type.
    let mut v = amd().0;
    for e in &mut v {
        if e.0 == (1, 0) {
            e.1[1] = 6 << 24;
        }
    }
    let t = Thread::read(&Leaves(v));
    assert_eq!((t.apic, t.core_type), (6, None));
}

// ---- GetLogicalProcessorInformationEx's buffer, built as a 64-bit process gets it ----

fn record(rel: u32, body: &[u8]) -> Vec<u8> {
    let mut r = rel.to_le_bytes().to_vec();
    r.extend(((body.len() + 8) as u32).to_le_bytes());
    r.extend(body);
    r
}

fn affinity(mask: u64, group: u16) -> Vec<u8> {
    let mut a = mask.to_le_bytes().to_vec();
    a.extend(group.to_le_bytes());
    a.extend([0u8; 6]);
    a
}

fn processor(rel: u32, smt: bool, class: u8, mask: u64) -> Vec<u8> {
    let mut b = vec![smt as u8, class];
    b.extend([0u8; 20]);
    b.extend(1u16.to_le_bytes());
    b.extend(affinity(mask, 0));
    record(rel, &b)
}

fn cache(level: u8, kind: u32, size: u32, ways: u8, mask: u64) -> Vec<u8> {
    let mut b = vec![level, ways];
    b.extend(64u16.to_le_bytes());
    b.extend(size.to_le_bytes());
    b.extend(kind.to_le_bytes());
    b.extend([0u8; 18]);
    b.extend(1u16.to_le_bytes());
    b.extend(affinity(mask, 0));
    record(2, &b)
}

/// A small hybrid: core 0 a performance core with two threads (0, 1), cores 1 and 2 efficient
/// (2, 3); per-core L1 data and L2, one L3; one NUMA node, one group of 4.
fn glpi() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(processor(0, true, 1, 0b0011));
    b.extend(processor(0, false, 0, 0b0100));
    b.extend(processor(0, false, 0, 0b1000));
    b.extend(processor(3, false, 0, 0b1111));
    b.extend(cache(1, 2, 48 << 10, 12, 0b0011));
    b.extend(cache(1, 2, 32 << 10, 8, 0b0100));
    b.extend(cache(1, 2, 32 << 10, 8, 0b1000));
    b.extend(cache(2, 0, 2 << 20, 16, 0b0011));
    b.extend(cache(2, 0, 4 << 20, 16, 0b1100));
    b.extend(cache(3, 0, 36 << 20, 12, 0b1111));
    let mut numa = 0u32.to_le_bytes().to_vec();
    numa.extend([0u8; 18]);
    numa.extend(1u16.to_le_bytes());
    numa.extend(affinity(0b1111, 0));
    b.extend(record(1, &numa));
    let mut group = 1u16.to_le_bytes().to_vec();
    group.extend(1u16.to_le_bytes());
    group.extend([0u8; 20]);
    group.extend([4u8, 4]);
    group.extend([0u8; 38]);
    group.extend(0b1111u64.to_le_bytes());
    b.extend(record(4, &group));
    b
}

#[test]
fn windows_processor_records_give_cores_threads_caches_and_groups() {
    let t = topology::parse(&glpi(), 8).unwrap();
    assert_eq!(t.cores.len(), 3);
    assert_eq!(t.threads(), 4);
    assert!(t.cores[0].smt && !t.cores[1].smt);
    assert_eq!(
        t.cores[0].threads,
        vec![
            Lp {
                group: 0,
                number: 0
            },
            Lp {
                group: 0,
                number: 1
            }
        ]
    );
    assert_eq!(t.classes(), vec![1, 0]);
    assert!(t.hybrid());
    assert_eq!(t.packages.len(), 1);
    assert_eq!(t.caches.len(), 6);
    assert_eq!(t.caches[0].kind, CacheKind::Data);
    assert_eq!(
        (t.caches[5].level, t.caches[5].size, t.caches[5].ways),
        (3, 36 << 20, 12)
    );
    assert_eq!(t.numa.len(), 1);
    assert_eq!(t.numa[0].lps.len(), 4);
    assert_eq!(t.groups, vec![topology::Group { max: 4, active: 4 }]);
    assert_eq!(t.max_groups, 1);
    assert_eq!((t.dies, t.modules), (None, None));
    // A record cut short is refused, not read past its end.
    let b = glpi();
    assert_eq!(topology::parse(&b[..b.len() - 3], 8), None);
}

// ---- SMBIOS ----

/// RSMB with one processor record (type 4, SMBIOS 3.0 length) and the end record.
fn rsmb() -> Vec<u8> {
    let mut t = vec![0u8; 0x32];
    t[0] = 4;
    t[1] = 0x32;
    t[0x04] = 1; // socket designation: string 1
    t[0x07] = 2; // maker
    t[0x10] = 3; // version
    t[0x11] = 0x80 | 12; // 1.2 V
    t[0x12..0x14].copy_from_slice(&100u16.to_le_bytes());
    t[0x14..0x16].copy_from_slice(&5800u16.to_le_bytes());
    t[0x16..0x18].copy_from_slice(&3000u16.to_le_bytes());
    t[0x18] = 0x41; // populated, enabled
    t[0x19] = 0x40; // LGA1700
    t[0x20] = 4; // serial: a placeholder
    t[0x21] = 5; // asset tag
    t[0x22] = 0; // no part number
    t[0x23] = 24;
    t[0x24] = 24;
    t[0x25] = 32;
    t[0x26..0x28].copy_from_slice(&0b1111100u16.to_le_bytes());
    let mut table = t;
    for s in [
        "LGA1700",
        "Intel(R) Corporation",
        "13th Gen Intel(R) Core(TM) i9-13900K",
        "To Be Filled By O.E.M.",
        "Asset-1234",
    ] {
        table.extend(s.as_bytes());
        table.push(0);
    }
    table.push(0);
    table.extend([127, 4, 0, 0, 0, 0]);
    let mut raw = vec![0, 3, 6, 0];
    raw.extend((table.len() as u32).to_le_bytes());
    raw.extend(table);
    raw
}

#[test]
fn smbios_gives_the_socket_and_the_firmwares_view() {
    let t = smbios::parse(&rsmb()).unwrap();
    assert_eq!(t.version(), "3.6");
    assert_eq!(t.structures.len(), 2);
    let s = &smbios::sockets(&t)[0];
    assert_eq!(s.designation.as_deref(), Some("LGA1700"));
    assert_eq!(s.upgrade, Some("Socket LGA1700"));
    assert_eq!(s.maker.as_deref(), Some("Intel(R) Corporation"));
    assert_eq!(s.voltage, Some(1.2));
    assert_eq!(
        (s.external_clock, s.max_speed, s.current_speed),
        (Some(100), Some(5800), Some(3000))
    );
    assert!(s.populated);
    assert_eq!(s.status, Some("enabled"));
    // A placeholder is no value.
    assert_eq!(s.serial, None);
    assert_eq!(s.asset_tag.as_deref(), Some("Asset-1234"));
    assert_eq!(s.part_number, None);
    assert_eq!(
        (s.cores, s.cores_enabled, s.threads),
        (Some(24), Some(24), Some(32))
    );
    assert_eq!(
        s.characteristics,
        vec![
            "64-bit",
            "multi-core",
            "hardware threads",
            "execute protection",
            "enhanced virtualization"
        ]
    );
    assert_eq!(smbios::upgrade_name(0x31), Some("Socket AM4"));
    assert_eq!(smbios::upgrade_name(0x49), Some("Socket AM5"));
    assert_eq!(smbios::upgrade_name(2), None);
}

#[test]
fn a_cut_off_last_string_set_drops_only_that_structure() {
    // The processor's structure whole, then a memory device whose strings the table's end cuts
    // off (no closing NULs).
    let raw = rsmb();
    let mut table = raw[8..raw.len() - 6].to_vec();
    table.extend([17, 4, 0x11, 0x00]);
    table.extend(b"SN-cut");
    let mut cut = raw[..4].to_vec();
    cut.extend((table.len() as u32).to_le_bytes());
    cut.extend(table);
    let t = smbios::parse(&cut).expect("the structures before the cut stand");
    assert_eq!(t.structures.len(), 1);
    assert_eq!(t.structures[0].kind, 4);
    assert_eq!(
        smbios::sockets(&t)[0].designation.as_deref(),
        Some("LGA1700")
    );
    assert!(smbios::modules(&t).is_empty());
    // Cut inside the first structure's strings: an empty table, not none.
    let first = smbios::parse(&raw[..8 + 0x32 + 3]).expect("a table, even an empty one");
    assert!(first.structures.is_empty());
}

#[test]
fn the_microcode_revision_reads_from_four_or_eight_bytes() {
    let b = |v: &[u8]| RegValue::Binary(v.to_vec());
    // Windows 10 and 11: the revision itself.
    assert_eq!(cpu::microcode(&b(&[0x2F, 0x01, 0, 0])), Some(0x12F));
    // Windows 7 and 8: in the upper four bytes.
    assert_eq!(
        cpu::microcode(&b(&[0, 0, 0, 0, 0x2F, 0x01, 0, 0])),
        Some(0x12F)
    );
    assert_eq!(cpu::microcode(&b(&[0; 8])), None);
    assert_eq!(cpu::microcode(&RegValue::Dword(5)), None);
}

#[test]
fn names_lose_their_marks_and_clock() {
    assert_eq!(
        cpu::short_name("Intel(R) Core(TM) i7-4790K CPU @ 4.00GHz"),
        "Intel Core i7-4790K"
    );
    assert_eq!(
        cpu::short_name("13th Gen Intel(R) Core(TM) i9-13900K"),
        "13th Gen Intel Core i9-13900K"
    );
    assert_eq!(
        cpu::short_name("AMD Ryzen 9 7950X 16-Core Processor"),
        "AMD Ryzen 9 7950X"
    );
}

#[test]
fn numbers_read_as_people_write_them() {
    assert_eq!(fmt::bytes(48 << 10), "48 KB");
    assert_eq!(fmt::bytes(1280 << 10), "1.25 MB");
    assert_eq!(fmt::bytes(36 << 20), "36 MB");
    assert_eq!(fmt::mhz(3600.0), "3.60 GHz");
    assert_eq!(fmt::mhz(800.0), "800 MHz");
    assert_eq!(fmt::ranges(vec![0, 1, 2, 3, 8, 10, 11]), "0-3, 8, 10, 11");
}

// ---- The whole reader, on a fake Windows ----

struct Fake {
    build: u32,
    leaves: Leaves,
    virt: bool,
    ci: u32,
    /// Windows' counters answer with clocks of 0, as some virtual machines do (#369).
    zero_clocks: bool,
}

impl CpuSystem for Fake {
    fn build(&self) -> u32 {
        self.build
    }
    fn processor_info(&self) -> Option<Vec<u8>> {
        Some(glpi())
    }
    fn reg(&self, key: &str, value: &str) -> Option<RegValue> {
        let cpu0 = key.ends_with(r"CentralProcessor\0");
        match value {
            "ProcessorNameString" if cpu0 => Some(RegValue::Str("Registry Name".into())),
            "Identifier" if cpu0 => Some(RegValue::Str(
                "Intel64 Family 6 Model 183 Stepping 1".into(),
            )),
            "~MHz" if cpu0 => Some(RegValue::Dword(2995)),
            "Update Revision" if cpu0 && self.build >= 9200 => {
                Some(RegValue::Binary(vec![0x2F, 0x01, 0, 0]))
            }
            "Update Signature" if cpu0 && self.build < 9200 => {
                Some(RegValue::Binary(vec![0, 0, 0, 0, 0x2F, 0x01, 0, 0]))
            }
            "Previous Update Revision" if cpu0 => Some(RegValue::Binary(vec![0x1D, 0x01, 0, 0])),
            _ => None,
        }
    }
    fn feature(&self, pf: u32) -> bool {
        match pf {
            12 => true,
            20 | 21 => self.virt && self.build >= 9200,
            _ => false,
        }
    }
    fn smbios(&self) -> Option<Vec<u8>> {
        Some(rsmb())
    }
    fn on_processor(&self, _lp: Lp, f: &mut (dyn FnMut() + Send)) -> bool {
        f();
        true
    }
    fn clocks(&self) -> Option<(Vec<ClockSample>, bool)> {
        if self.zero_clocks {
            // Either factor can be 0: the nominal clock, or the percentage.
            return Some((
                vec![
                    ClockSample {
                        instance: "0,0".into(),
                        percent: 150.0,
                        nominal_mhz: 0.0,
                    },
                    ClockSample {
                        instance: "0,1".into(),
                        percent: 0.0,
                        nominal_mhz: 3000.0,
                    },
                ],
                self.build >= 9200,
            ));
        }
        let s = |i: &str, p: f64| ClockSample {
            instance: i.into(),
            percent: p,
            nominal_mhz: 3000.0,
        };
        Some((
            vec![
                s("0,_Total", 120.0),
                s("_Total", 120.0),
                s("0,0", 180.0),
                s("0,1", 150.0),
                s("0,2", 110.0),
                s("0,3", 100.0),
            ],
            self.build >= 9200,
        ))
    }
    fn code_integrity(&self) -> Option<u32> {
        Some(self.ci)
    }
}

fn fake(build: u32) -> Fake {
    Fake {
        build,
        leaves: intel(),
        virt: true,
        ci: 0,
        zero_clocks: false,
    }
}

fn value(p: &Page, label: &str) -> String {
    for s in &p.sections {
        for it in &s.items {
            if let Item::Row(r) = it
                && r.label == label
            {
                return r.value.clone();
            }
        }
    }
    panic!("no row {label:?} in {}", copy::page_text(p, false));
}

#[test]
fn the_cpu_page_shows_every_part_of_the_processor() {
    let sys = fake(26100);
    let f = cpu::read(&sys, &sys.leaves);
    let p = cpu::page(&f);
    assert_eq!(value(&p, "Name"), "13th Gen Intel Core i9-13900K");
    assert_eq!(
        value(&p, "Specification"),
        "13th Gen Intel(R) Core(TM) i9-13900K"
    );
    assert_eq!(value(&p, "Cores"), "3");
    assert_eq!(value(&p, "Threads"), "4");
    assert_eq!(value(&p, "Core types"), "1 performance + 2 efficient");
    assert_eq!(
        value(&p, "Socket"),
        "Socket LGA1700 (labelled \"LGA1700\" on the board)"
    );
    assert_eq!(
        value(&p, "Microcode"),
        "0x12F (updated by Windows from 0x11D)"
    );
    assert_eq!(value(&p, "Family"), "6 (0x6)");
    assert_eq!(value(&p, "Extended model"), "11 (0xB)");
    assert_eq!(
        value(&p, "Family and model"),
        "family 6 (0x6), model 183 (0xB7)"
    );
    assert_eq!(value(&p, "Base clock"), "3.00 GHz");
    assert_eq!(value(&p, "Max boost clock"), "5.80 GHz");
    assert_eq!(value(&p, "Bus (reference) clock"), "100 MHz");
    // The fastest core: 180 % of 3000 MHz over a 100 MHz bus.
    assert_eq!(value(&p, "Current clock (fastest core)"), "5.40 GHz");
    assert_eq!(value(&p, "Multiplier (approx.)"), "x54.0");
    assert_eq!(value(&p, "Temperature"), NEEDS_DRIVER);
    assert_eq!(
        value(&p, "Hardware virtualization"),
        "VT-x (VMX): supported, on in the firmware"
    );
    assert_eq!(value(&p, "x86-64 level"), "v3");
    assert_eq!(
        value(&p, "L1 data"),
        "1 x 48 KB + 2 x 32 KB (112 KB in all)"
    );
    assert_eq!(value(&p, "L3"), "36 MB");
    // The per-core table: clock and multiplier per core, its threads' APIC ids.
    let cores = p.sections.iter().find(|s| s.title == "Cores").unwrap();
    let Item::Table(t) = &cores.items[0] else {
        panic!()
    };
    let titles: Vec<&str> = t.columns.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Core",
            "Type",
            "Clock",
            "Multiplier (approx.)",
            "Threads (APIC id)",
            "Windows' CPUs",
            "Efficiency class"
        ]
    );
    assert_eq!(
        t.rows[0],
        [
            "0",
            "Performance",
            "5.40 GHz",
            "x54.0",
            "16, 16",
            "0, 1",
            "1"
        ]
    );
    assert_eq!(
        t.rows[1],
        ["1", "Efficient", "3.30 GHz", "x33.0", "16", "2", "0"]
    );
    crate::tests_sort::number_columns_have_their_numbers(&p);
    // Numbers to sort by: the core, its clock in MHz and multiplier, its efficiency class;
    // none for text.
    assert_eq!(t.sort_key(0, 0), Some(0.0));
    assert_eq!(t.sort_key(0, 1), None);
    assert_eq!(t.sort_key(0, 2), Some(5400.0));
    assert!(t.sort_key(0, 3).is_some_and(|m| (m - 54.0).abs() < 1e-9));
    assert_eq!(t.sort_key(0, 4), None);
    assert_eq!(t.sort_key(1, 6), Some(0.0));
    // The firmware's asset tag is identifying.
    let text = copy::page_text(&p, true);
    assert!(
        text.contains("Asset tag: [hidden]") && !text.contains("Asset-1234"),
        "{text}"
    );
}

#[test]
fn under_hyper_v_virtualization_reads_enabled_and_in_use() {
    let mut sys = fake(26100);
    sys.leaves = hyperv(intel());
    sys.virt = false;
    sys.ci = 0x2400;
    let p = cpu::page(&cpu::read(&sys, &sys.leaves));
    assert_eq!(
        value(&p, "Hardware virtualization"),
        "VT-x (VMX): enabled, in use by Hyper-V"
    );
    assert_eq!(value(&p, "SLAT"), "not reported while Hyper-V runs");
    assert_eq!(value(&p, "Virtualization-based security"), "running");
    assert_eq!(value(&p, "Memory integrity"), "on");
    assert!(value(&p, "Hypervisor").starts_with("Microsoft Hyper-V (Windows runs on it"));
    // The VT-x chip is with what the processor has, not hidden among what it hasn't.
    let virt = p
        .sections
        .iter()
        .find(|s| s.title == "Virtualization features")
        .unwrap();
    let Item::Chips(yes) = &virt.items[0] else {
        panic!()
    };
    assert!(yes.chips.iter().any(|c| c.text == "VT-x"));
}

#[test]
fn windows_7_says_what_it_cannot_tell() {
    let sys = fake(7601);
    let p = cpu::page(&cpu::read(&sys, &sys.leaves));
    assert!(value(&p, "Hardware virtualization").ends_with("unknown on Windows 7"));
    assert_eq!(value(&p, "SLAT"), "unknown on Windows 7");
    assert_eq!(
        value(&p, "Virtualization-based security"),
        "not part of Windows before Windows 10"
    );
    // The microcode from Windows 7's value.
    assert!(value(&p, "Microcode").starts_with("0x12F"));
    assert!(value(&p, "Current clock (average)").contains("GHz"));
}

/// A clock Windows reports as 0 is no clock (#369): the CPU page says "Not reported", no page
/// shows "0 MHz", and the facts that are known (base clock, load) stay, at the start and while
/// the page is live.
#[test]
fn a_zero_clock_is_not_reported_at_the_start_and_while_live() {
    use crate::summary::{Basics, Cpu as GotCpu};
    // "100 MHz" holds "0 MHz" as letters: look for a clock of zero as a value of its own.
    fn zero_clock(p: &Page) -> Option<String> {
        copy::pieces(p).into_iter().find_map(|(_, t)| {
            let zero = t == "0 MHz"
                || t.starts_with("0 MHz ")
                || t.contains(", 0 MHz")
                || t.contains("0 MHz average")
                || t.contains("0 MHz fastest");
            zero.then_some(t)
        })
    }
    let mut sys = fake(26100);
    sys.zero_clocks = true;
    let mut f = cpu::read(&sys, &sys.leaves);
    let check = |f: &cpu::CpuFacts, live: Option<&crate::live::Live>, when: &str| {
        let p = cpu::page(f);
        let text = copy::page_text(&p, false);
        assert_eq!(zero_clock(&p), None, "{when}: {text}");
        assert!(
            text.contains("Current clock: Not reported"),
            "{when}: {text}"
        );
        assert_eq!(value(&p, "Base clock"), "3.00 GHz", "{when}");
        // The cores' clock column says it is missing, never "0 MHz".
        let cores = p.sections.iter().find(|s| s.title == "Cores").unwrap();
        let Item::Table(t) = &cores.items[0] else {
            panic!()
        };
        let c = t.columns.iter().position(|c| c.title == "Clock").unwrap();
        for row in &t.rows {
            assert_eq!(row[c], "not reported", "{when}: {row:?}");
        }
        // The Summary keeps the base and max clocks, and shows the load while live.
        let b = Basics::default();
        let sum = crate::summary::page(&b, GotCpu::Read(f), live);
        let stext = copy::page_text(&sum, false);
        assert_eq!(zero_clock(&sum), None, "{when}: {stext}");
        assert!(
            stext.contains("Clock: 3.00 GHz base, 5.80 GHz max"),
            "{when}: {stext}"
        );
    };
    check(&f, None, "at the start");
    let live = crate::live::Live {
        clocks: vec![
            ClockSample {
                instance: "0,0".into(),
                percent: 150.0,
                nominal_mhz: 0.0,
            },
            ClockSample {
                instance: "0,1".into(),
                percent: 0.0,
                nominal_mhz: 3000.0,
            },
        ],
        loads: vec![("0,0".into(), 50.0)],
        load: Some(50.0),
        ..Default::default()
    };
    f.apply_live(&live);
    check(&f, Some(&live), "while live");
    assert_eq!(value(&cpu::page(&f), "Load"), "50 %");
}

#[test]
fn the_summary_links_each_line_to_its_category() {
    let sys = fake(26100);
    let f = cpu::read(&sys, &sys.leaves);
    let b = crate::summary::Basics {
        os: "Windows 11 Pro 64-bit (24H2, build 26100)".into(),
        ram_total: Some((32u64 << 30) - (200 << 20)),
        ram_free: Some(16u64 << 30),
        board: "Maker Board X".into(),
        ..Default::default()
    };
    let p = crate::summary::page(&b, crate::summary::Cpu::Read(&f), None);
    assert_eq!(p.sections[0].title, "Operating System");
    for s in &p.sections {
        assert_eq!(
            s.icon.as_deref(),
            s.items.iter().find_map(|i| match i {
                Item::Row(r) => r.link.as_deref(),
                _ => None,
            })
        );
    }
    let text = copy::page_text(&p, false);
    assert!(
        text.contains("Processor: 13th Gen Intel Core i9-13900K"),
        "{text}"
    );
    assert!(
        text.contains("Cores: 3 cores (1P + 2E), 4 threads"),
        "{text}"
    );
    assert!(text.contains("Installed: 32 GB"), "{text}");
    // While the CPU is read, it says so.
    let p = crate::summary::page(&b, crate::summary::Cpu::Reading, None);
    assert!(copy::page_text(&p, false).contains("Processor: reading..."));
}

/// The fixture reader answers like one processor whatever thread runs it.
#[test]
fn leaves_not_recorded_read_as_zero() {
    assert_eq!(intel().cpuid(0x99, 0), [0; 4]);
}

/// A section copies as its heading, its rows and its table in aligned columns; alike caches
/// share a line.
#[test]
fn the_caches_section_copies_as_plain_text() {
    let sys = fake(26100);
    let f = cpu::read(&sys, &sys.leaves);
    let p = cpu::page(&f);
    let s = p.sections.iter().position(|s| s.title == "Caches").unwrap();
    let want = "\
Caches
------
L1 data: 1 x 48 KB + 2 x 32 KB (112 KB in all)
L2: 1 x 4 MB + 1 x 2 MB (6 MB in all)
L3: 36 MB
Cache    Count   Size  Associativity      Line  Shared by
L1 data      1  48 KB  12-way         64 bytes  1 core (0)
L1 data      2  32 KB  8-way          64 bytes  1 core each (1, 2)
L2           1   2 MB  16-way         64 bytes  1 core (0)
L2           1   4 MB  16-way         64 bytes  2 cores (1, 2)
L3           1  36 MB  12-way         64 bytes  all 4 threads";
    assert_eq!(copy::section_text(&p, s, false), want);
}

/// Each listed device carries its own icon's key (#87): the device's when Windows named it, else
/// its class's. Icons never reach a copy.
#[test]
fn listed_devices_carry_their_own_icons() {
    use crate::model::icon;
    use crate::summary::{Basics, Device};
    let sys = fake(26100);
    let f = cpu::read(&sys, &sys.leaves);
    let disk = icon::device(r"SCSI\Disk&Ven_A&Prod_B\1");
    let b = Basics {
        gpus: vec![Device::new("GPU X", None)],
        disks: vec![Device::new("B", Some(disk.clone()))],
        optical: vec![Device::new("DVD Z", None)],
        ..Default::default()
    };
    let p = crate::summary::page(&b, crate::summary::Cpu::Read(&f), None);
    let icon_of = |value: &str| {
        p.sections
            .iter()
            .flat_map(|s| &s.items)
            .find_map(|i| match i {
                Item::Row(r) if r.value == value => Some(r.icon.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no row {value:?}"))
    };
    assert_eq!(icon_of("GPU X").as_deref(), Some(icon::DISPLAY));
    assert_eq!(icon_of("B"), Some(disk));
    assert_eq!(icon_of("DVD Z").as_deref(), Some(icon::CDROM));
    assert_eq!(
        icon_of("13th Gen Intel Core i9-13900K").as_deref(),
        Some(icon::PROCESSOR)
    );
    assert!(!copy::page_text(&p, false).contains("class:"));
}

/// Live values (#77): each item shows its numbers, with a bar for a share, and a copy says what
/// each number is.
#[test]
fn the_summary_shows_each_items_live_values() {
    use crate::live::{Battery, Gpu, Live, Memory, Net, Volume};
    use crate::summary::{Basics, Device};
    let sys = fake(26100);
    let mut f = cpu::read(&sys, &sys.leaves);
    const GB: u64 = 1 << 30;
    let now = Live {
        uptime_s: Some(3 * 86_400 + 4 * 3600 + 12 * 60 + 5),
        now: None,
        memory: Some(Memory {
            total: 32 * GB,
            available: 20 * GB,
            committed: 16 * GB,
            commit_limit: 40 * GB,
        }),
        volumes: vec![Volume {
            letter: "C:".into(),
            kind: crate::live::DriveKind::Fixed,
            label: "Windows".into(),
            file_system: "NTFS".into(),
            total: 500 * GB,
            free: 200 * GB,
            missing: None,
        }],
        loads: vec![("0,0".into(), 50.0), ("0,1".into(), 30.0)],
        load: Some(25.0),
        clocks: Vec::new(),
        network: None,
        gpus: vec![Gpu {
            name: "GPU X".into(),
            load: Some(7.0),
            dedicated_used: Some(2 * GB),
            dedicated_total: Some(8 * GB),
            shared_used: Some(GB / 2),
            shared_total: Some(16 * GB),
            temperature: Some(41.0),
        }],
        nets: vec![Net {
            alias: "Ethernet".into(),
            description: "Card Y".into(),
            link_bps: 1_000_000_000,
            receive: 12.5 * 1024.0,
            send: 3.0 * 1024.0 * 1024.0,
            device: Some(r"PCI\VEN_10EC&DEV_8125\01".into()),
        }],
        battery: Some(Battery {
            percent: Some(85),
            charging: true,
            on_ac: true,
        }),
        perf: None,
        page_files: Vec::new(),
        storage: None,
        failed: false,
    };
    f.apply_live(&now);
    let b = Basics {
        ram_total: Some(32 * GB),
        gpus: vec![Device::new("GPU X", None)],
        ..Default::default()
    };
    let p = crate::summary::page(&b, crate::summary::Cpu::Read(&f), Some(&now));
    let text = copy::page_text(&p, false);
    for line in [
        "Running for: 3 days 4 h 12 min",
        "In use: 12 GB of 32 GB (38 %)",
        "Available: 20 GB",
        "Committed: 16 GB of 40 GB (40 %)",
        "Load: 25 %",
        "Load: 7 %",
        "Dedicated memory: 2 GB of 8 GB (25 %)",
        "Shared memory: 512 MB of 16 GB (3 %)",
        "Temperature: 41 °C",
        "C: Windows (NTFS): 500 GB, 300 GB used (60 %), 200 GB free",
        "Ethernet: Card Y: 1 Gbit/s link, receiving 12.5 KB/s, sending 3 MB/s",
        "Charge: 85 % (charging)",
    ] {
        assert!(text.contains(line), "{line:?} not in\n{text}");
    }
    // Shares come with their bar.
    let bar = |label: &str| {
        p.sections
            .iter()
            .flat_map(|s| &s.items)
            .find_map(|i| match i {
                Item::Row(r) if r.label == label => Some(r.bar),
                _ => None,
            })
            .flatten()
    };
    assert_eq!(bar("In use"), Some(0.375));
    assert_eq!(bar("C: Windows (NTFS)"), Some(0.6));
    // A connection shows its adapter's own icon, a drive letter its own key.
    let icon_of = |label: &str| {
        p.sections
            .iter()
            .flat_map(|s| &s.items)
            .find_map(|i| match i {
                Item::Row(r) if r.label == label => r.icon.clone(),
                _ => None,
            })
    };
    assert_eq!(
        icon_of("Ethernet").as_deref(),
        Some(r"device:PCI\VEN_10EC&DEV_8125\01")
    );
    assert_eq!(
        icon_of("C: Windows (NTFS)").as_deref(),
        Some(r"volume:fixed:C:\")
    );
    // The CPU page's cores table gets a load column.
    let cpu_page = cpu::page(&f);
    let cores = cpu_page
        .sections
        .iter()
        .find(|s| s.title == "Cores")
        .unwrap();
    let Item::Table(t) = &cores.items[0] else {
        panic!()
    };
    let load = t.columns.iter().position(|c| c.title == "Load").unwrap();
    assert_eq!(t.rows[0][load], "40 %");
}

/// The firmware's memory slots read as sizes, kinds and speeds.
#[test]
fn memory_modules_read_from_the_firmware() {
    use crate::smbios::Module;
    let m = |speed| Module {
        size: Some(32 << 30),
        kind: Some("DDR5"),
        speed: Some(5600),
        configured_speed: Some(speed),
        ..Default::default()
    };
    let empty = Module::default();
    let r = crate::summary::modules_row(&[m(4800), empty, m(4800)]);
    assert_eq!(r.value, "2 x 32 GB DDR5, 4800 MT/s (rated 5600 MT/s)");
    assert!(crate::summary::modules_row(&[]).missing);
    assert_eq!(crate::live::uptime(59), "0 min");
    assert_eq!(crate::live::link(2_500_000_000), "2.5 Gbit/s");
    assert_eq!(crate::live::rate(0.0), "0 KB/s");
}

/// Numbers a driver or the firmware gives can be anything: the largest ones neither overflow
/// nor panic.
#[test]
fn the_largest_numbers_never_overflow() {
    // Within a tenth of a terabyte (its unit) of the largest number.
    assert!(u64::MAX - crate::live::round_tenth(u64::MAX) < (1 << 40) / 10);
    assert_eq!(
        crate::live::round_tenth(u64::MAX - 1),
        crate::live::round_tenth(u64::MAX)
    );
    assert_eq!(crate::summary::round_gb(u64::MAX), u64::MAX);
    assert_eq!(crate::summary::round_gb(1), 1 << 30);
    assert_eq!(
        crate::fmt::ranges(vec![u32::MAX, u32::MAX - 1, 0]),
        format!("0, {}, {}", u32::MAX - 1, u32::MAX)
    );
    let (text, share) = crate::live::share(u64::MAX, u64::MAX);
    assert!(text.ends_with("(100 %)"), "{text}");
    assert_eq!(share, 1.0);
    let v = crate::live::Volume {
        letter: "C:".into(),
        total: u64::MAX,
        free: u64::MAX,
        ..Default::default()
    };
    assert!(crate::live::volume(&v).0.contains("(0 %)"));
}
