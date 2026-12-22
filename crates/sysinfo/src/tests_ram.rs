//! The RAM category: memory arrays, modules, channels and the page.

use crate::copy;
use crate::fmt;
use crate::jedec;
use crate::live::{Live, Memory, Perf};
use crate::model::icon;
use crate::ram::{self, RamSystem};
use crate::smbios;
use crate::summary;
use crate::summary::Got;
use crate::testdata::{St, rsmb};
use crate::*;

const GB: u64 = 1 << 30;

fn array() -> St {
    St::new(16, 0x17)
        .handle(0x10)
        .byte(0x04, 0x03)
        .byte(0x05, 0x03)
        .byte(0x06, 0x03)
        .dword(0x07, 0x8000_0000)
        .word(0x0D, 4)
        .qword(0x0F, 128 * GB)
}

/// A DDR4 module: 16 GB, 3200 MT/s rated 3600, a JEDEC code as maker.
fn module(slot: &str, bank: &str, serial: &str) -> St {
    St::new(17, 0x5C)
        .handle(0x20)
        .word(0x04, 0x10)
        .word(0x08, 64)
        .word(0x0A, 64)
        .word(0x0C, 0x7FFF)
        .dword(0x1C, 16 * 1024)
        .byte(0x0E, 0x09)
        .string(0x10, slot)
        .string(0x11, bank)
        .byte(0x12, 0x1A)
        .word(0x13, (1 << 7) | (1 << 14))
        .word(0x15, 3600)
        .string(0x17, "0198")
        .string(0x18, serial)
        .string(0x1A, "KF3600C18D4/16GX   ")
        .byte(0x1B, 0x02)
        .word(0x20, 3200)
        .word(0x22, 1200)
        .word(0x24, 1350)
        .word(0x26, 1350)
}

fn empty(slot: &str, bank: &str) -> St {
    St::new(17, 0x28)
        .word(0x04, 0x10)
        .word(0x0C, 0)
        .string(0x10, slot)
        .string(0x11, bank)
        .byte(0x12, 0x02)
}

fn table() -> Vec<u8> {
    rsmb(
        3,
        3,
        &[
            array(),
            module("DIMM_A2", "BANK 0", "SERIAL-A2"),
            empty("DIMM_A1", "BANK 0"),
            module("DIMM_B2", "BANK 1", "SERIAL-B2"),
            empty("DIMM_B1", "BANK 1"),
            // A graphics card's memory: not the PC's.
            St::new(16, 0x17)
                .handle(0x30)
                .byte(0x05, 0x04)
                .word(0x0D, 1),
            St::new(19, 0x1F)
                .dword(0x04, 0)
                .dword(0x08, 32 * 1024 * 1024 - 1)
                .word(0x0C, 0x10)
                .byte(0x0E, 2),
        ],
    )
}

#[test]
fn a_modules_record_reads_every_field() {
    let t = smbios::parse(&table()).unwrap();
    let m = &smbios::modules(&t)[0];
    assert_eq!(m.size, Some(16 * GB));
    assert_eq!(m.kind, Some("DDR4"));
    assert_eq!(m.detail, vec!["Synchronous", "Unbuffered"]);
    assert_eq!(m.form, Some("DIMM"));
    assert_eq!((m.speed, m.configured_speed), (Some(3600), Some(3200)));
    assert_eq!(m.rank, Some(2));
    assert_eq!(
        (m.voltage_min, m.voltage_max, m.voltage),
        (Some(1200), Some(1350), Some(1350))
    );
    assert_eq!(
        m.part_number.as_deref(),
        Some("KF3600C18D4/16GX"),
        "padding trimmed"
    );
    assert_eq!(m.array, Some(0x10));
    let a = &smbios::arrays(&t)[0];
    assert_eq!(a.max_capacity, Some(128 * GB), "the 2.7 extended field");
    assert_eq!(a.correction, Some("None"));
    assert!(a.system_memory);
    assert!(!smbios::arrays(&t)[1].system_memory);
    let r = &smbios::mapped(&t)[0];
    assert_eq!((r.start, r.end), (0, 32 * GB - 1));
    assert_eq!(r.width, Some(2));
}

#[test]
fn speeds_past_65534_mts_come_from_the_extended_fields() {
    let t = smbios::parse(&rsmb(
        3,
        3,
        &[St::new(17, 0x5C)
            .word(0x0C, 16 * 1024)
            .word(0x15, 0xFFFF)
            .dword(0x54, 70_000)
            .word(0x20, 0xFFFF)
            .dword(0x58, 68_000)],
    ))
    .unwrap();
    let m = &smbios::modules(&t)[0];
    assert_eq!((m.speed, m.configured_speed), (Some(70_000), Some(68_000)));
}

#[test]
fn jedec_codes_name_the_maker() {
    assert_eq!(jedec::parse("0198"), Some((1, 0x98)));
    assert_eq!(jedec::parse("0x80CE"), Some((0, 0xCE)));
    assert_eq!(jedec::parse("859B0000"), Some((5, 0x9B)));
    assert_eq!(jedec::parse("Kingston"), None);
    // A maker string with a wide character where a cut would fall: no code, no panic.
    assert_eq!(jedec::parse("80Cé0000"), None);
    assert_eq!(jedec::code(0, 0xCE), "80CE");
    assert_eq!(jedec::code(1, 0x98), "0198");
    assert_eq!(jedec::code(5, 0x9B), "859B");
    assert_eq!(
        jedec::name(Some("0198"), None).as_deref(),
        Some("Kingston (JEDEC 0198)")
    );
    assert_eq!(
        jedec::name(Some("Samsung"), Some((0, 0xCE))).as_deref(),
        Some("Samsung"),
        "the firmware's own name wins"
    );
    assert_eq!(
        jedec::name(None, Some((0, 0x2C))).as_deref(),
        Some("Micron (JEDEC 802C)")
    );
    assert_eq!(
        jedec::name(None, Some((9, 0x01))).as_deref(),
        Some("JEDEC 8901")
    );
    assert_eq!(jedec::name(None, None), None);
}

#[test]
fn channels_are_inferred_from_the_slot_names() {
    let m = |slot: &str, bank: &str| smbios::Module {
        slot: Some(slot.into()),
        bank: Some(bank.into()),
        size: Some(GB),
        ..Default::default()
    };
    assert_eq!(ram::channel(&m("DIMM_A1", "BANK 0")).as_deref(), Some("A"));
    assert_eq!(ram::channel(&m("DIMMB2", "BANK 1")).as_deref(), Some("B"));
    assert_eq!(
        ram::channel(&m("DIMM 0", "P0 CHANNEL A")).as_deref(),
        Some("A")
    );
    assert_eq!(
        ram::channel(&m("Controller1-ChannelB-DIMM0", "BANK 0")).as_deref(),
        Some("1-B")
    );
    assert_eq!(ram::channel(&m("DIMM 0", "BANK 0")), None);
    let a = m("ChannelA-DIMM0", "BANK 0");
    let b = m("ChannelB-DIMM0", "BANK 2");
    let c = m("ChannelA-DIMM1", "BANK 1");
    assert_eq!(ram::channels(&[&a, &b, &c]), Some(2));
    assert_eq!(
        ram::channels(&[&a, &m("DIMM 0", "BANK 0")]),
        None,
        "every slot must say"
    );
    assert_eq!(ram::channel_mode(2), "Dual channel");
}

#[test]
fn formats_read_as_people_write_them() {
    assert_eq!(
        ram::speed_text(3200, Some("DDR4")),
        "3200 MT/s (DDR4-3200, 1600 MHz)"
    );
    assert_eq!(ram::speed_text(1333, Some("SDRAM")), "1333 MT/s");
    assert_eq!(ram::volts(1200), "1.2 V");
    assert_eq!(ram::volts(1350), "1.35 V");
    assert_eq!(ram::volts(1100), "1.1 V");
    assert_eq!(ram::rank_text(2), "2 (dual rank)");
}

struct Fake(Option<Vec<u8>>);

impl RamSystem for Fake {
    fn smbios(&self) -> Option<Vec<u8>> {
        self.0.clone()
    }
    fn installed(&self) -> Option<u64> {
        Some(32 * GB)
    }
}

fn live() -> Live {
    Live {
        memory: Some(Memory {
            total: 31 * GB + GB / 2,
            available: 20 * GB,
            committed: 16 * GB,
            commit_limit: 40 * GB,
        }),
        perf: Some(Perf {
            commit_peak: 25 * GB,
            cache: 9 * GB,
            kernel: GB,
            paged: GB / 2,
            nonpaged: GB / 4,
            handles: 100_000,
            processes: 300,
            threads: 4000,
        }),
        ..Live::default()
    }
}

fn value(p: &Page, section: &str, label: &str) -> String {
    let s = p
        .sections
        .iter()
        .find(|s| s.title == section)
        .unwrap_or_else(|| panic!("no section {section:?}"));
    s.items
        .iter()
        .find_map(|i| match i {
            Item::Row(r) if r.label == label => Some(r.value.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no row {label:?} in {section:?}"))
}

fn bar(p: &Page, section: &str, label: &str) -> Option<f32> {
    p.sections
        .iter()
        .find(|s| s.title == section)?
        .items
        .iter()
        .find_map(|i| match i {
            Item::Row(r) if r.label == label => r.bar,
            _ => None,
        })
}

#[test]
fn the_ram_page_shows_usage_slots_channels_and_modules() {
    let f = ram::read(&Fake(Some(table())));
    let now = live();
    let p = ram::page(Got::Read(&f), Some(&now));
    assert_eq!(p.id, "ram");
    assert_eq!(value(&p, "Usage", "Installed"), "32 GB");
    assert_eq!(value(&p, "Usage", "Usable by Windows"), "31.5 GB");
    assert_eq!(value(&p, "Usage", "Reserved for hardware"), "512 MB");
    assert_eq!(value(&p, "Usage", "In use"), "11.5 GB of 31.5 GB (37 %)");
    assert!(bar(&p, "Usage", "In use").is_some_and(|b| (b - 0.365).abs() < 0.01));
    assert_eq!(value(&p, "Usage", "Committed"), "16 GB of 40 GB (40 %)");
    assert_eq!(value(&p, "Usage", "Cached"), "9 GB");
    assert_eq!(value(&p, "Usage", "Non-paged pool"), "256 MB");
    assert_eq!(value(&p, "Slots and channels", "Slots"), "2 of 4 used");
    assert_eq!(bar(&p, "Slots and channels", "Slots"), Some(0.5));
    assert_eq!(
        value(&p, "Slots and channels", "Channels"),
        "Dual channel (inferred from the slot names)"
    );
    assert_eq!(
        value(&p, "Slots and channels", "Modules and speed"),
        "2 x 16 GB DDR4, 3200 MT/s (rated 3600 MT/s)"
    );
    assert_eq!(
        value(&p, "Slots and channels", "Most it takes"),
        "128 GB (as the firmware declares it)"
    );
    assert_eq!(
        value(&p, "Module in DIMM_A2", "Speed now"),
        "3200 MT/s (DDR4-3200, 1600 MHz)"
    );
    assert_eq!(
        value(&p, "Module in DIMM_A2", "Maker"),
        "Kingston (JEDEC 0198)"
    );
    assert_eq!(value(&p, "Module in DIMM_A2", "Width"), "64 bits");
    assert_eq!(
        value(&p, "Module in DIMM_A2", "Voltage range"),
        "1.2 V to 1.35 V"
    );
    assert_eq!(value(&p, "Timings", "Timings"), NEEDS_DRIVER);
    let text = copy::page_text(&p, false);
    assert!(text.contains("DIMM_A1"), "{text}");
    assert!(text.contains("empty"), "{text}");
    assert!(text.contains("0x7FFFFFFF"), "the address map's end: {text}");
}

#[test]
fn module_serials_are_hidden_cell_by_cell_and_row_by_row() {
    let f = ram::read(&Fake(Some(table())));
    let p = ram::page(Got::Read(&f), Some(&live()));
    let shown = copy::page_text(&p, false);
    let hidden = copy::page_text(&p, true);
    for s in ["SERIAL-A2", "SERIAL-B2"] {
        assert!(shown.contains(s), "{shown}");
        assert!(!hidden.contains(s), "{s} in:\n{hidden}");
    }
    // Only the cells with a serial are identifying: an empty slot's cell isn't.
    let t = p
        .sections
        .iter()
        .find(|s| s.title == "Speed and maker")
        .and_then(|s| match &s.items[0] {
            Item::Table(t) => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    let serial_col = t
        .columns
        .iter()
        .position(|c| c.title == "Serial number")
        .unwrap();
    assert!(
        !t.columns[serial_col].private,
        "masked cell by cell, not the column"
    );
    for (r, row) in t.rows.iter().enumerate() {
        assert_eq!(
            t.is_private(r, serial_col),
            row[serial_col].starts_with("SERIAL"),
            "{row:?}"
        );
    }
}

#[test]
fn filled_modules_show_the_memory_class_icon() {
    let f = ram::read(&Fake(Some(table())));
    let p = ram::page(Got::Read(&f), None);
    let t = p
        .sections
        .iter()
        .find(|s| s.title == "Modules")
        .and_then(|s| match &s.items[0] {
            Item::Table(t) => Some(t.clone()),
            _ => None,
        })
        .unwrap();
    for (r, row) in t.rows.iter().enumerate() {
        let filled = row[2] != "empty";
        assert_eq!(t.icon(r), filled.then_some(icon::MEMORY), "{row:?}");
    }
}

#[test]
fn module_sizes_ranks_and_voltages_sort_by_their_numbers() {
    let f = ram::read(&Fake(Some(table())));
    let p = ram::page(Got::Read(&f), None);
    let tables: Vec<Table> = p
        .sections
        .iter()
        .filter(|s| s.title == "Modules" || s.title == "Speed and maker")
        .filter_map(|s| match &s.items[0] {
            Item::Table(t) => Some(t.clone()),
            _ => None,
        })
        .collect();
    crate::tests_sort::number_columns_have_their_numbers(&p);
    let (what, speed) = (&tables[0], &tables[1]);
    for (r, row) in what.rows.iter().enumerate() {
        if row[2] == "empty" {
            // An empty slot has nothing to sort by.
            assert_eq!(what.sort_key(r, 2), None);
            assert_eq!(speed.sort_key(r, 1), None);
        } else {
            let bytes = what.sort_key(r, 2).expect("a size");
            assert_eq!(fmt::bytes(bytes as u64), row[2], "{row:?}");
            let mts = speed.sort_key(r, 1).expect("a speed");
            assert_eq!(format!("{mts} MT/s"), speed.rows[r][1]);
        }
    }
}

#[test]
fn before_its_readers_answer_the_ram_page_says_why() {
    let p = ram::page(Got::Reading, None);
    assert_eq!(value(&p, "Usage", "In use"), summary::READING);
    assert_eq!(value(&p, "Slots and channels", "Modules"), summary::READING);
    let failed = Live {
        failed: true,
        ..Live::default()
    };
    let p = ram::page(Got::Failed, Some(&failed));
    assert_eq!(value(&p, "Usage", "In use"), summary::NOT_READ);
    assert_eq!(
        value(&p, "Slots and channels", "Modules"),
        summary::NOT_READ
    );
    // No table at all: every module field says so.
    let f = ram::read(&Fake(None));
    let p = ram::page(Got::Read(&f), Some(&live()));
    assert_eq!(
        value(&p, "Slots and channels", "Slots"),
        "the firmware's table (SMBIOS) couldn't be read"
    );
}

/// A size of exactly a whole unit reads in that unit: 1 GB, not "1024 MB".
#[test]
fn whole_units_round_to_themselves() {
    use crate::live::round_tenth;
    for n in [1u64 << 10, 1 << 20, 1 << 30, 1 << 40, 3 << 30, 16 << 30] {
        assert_eq!(round_tenth(n), n, "{n}");
    }
    assert_eq!(fmt::bytes(round_tenth(1 << 30)), "1 GB");
    assert_eq!(fmt::bytes(round_tenth((1 << 30) + (1 << 28))), "1.3 GB");
    assert_eq!(round_tenth(u64::MAX), u64::MAX);
}
