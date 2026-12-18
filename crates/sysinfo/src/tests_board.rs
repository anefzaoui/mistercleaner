//! The Motherboard category: its SMBIOS records, the PCI devices and the page.

use crate::board::{self, BoardFacts, BoardSystem, Firmware};
use crate::copy;
use crate::cpu::RegValue;
use crate::pci;
use crate::smbios;
use crate::testdata::{St, rsmb};
use crate::*;

fn bios_record() -> St {
    St::new(0, 0x1A)
        .string(0x04, "American Megatrends International, LLC.")
        .string(0x05, "1.40")
        .word(0x06, 0xF000)
        .string(0x08, "05/17/2024")
        .byte(0x09, 0xFF)
        // 32 MB in the extended field.
        .word(0x18, 32)
        // PCI, upgradeable, boot from CD, selectable boot.
        .qword(0x0A, (1 << 7) | (1 << 11) | (1 << 15) | (1 << 16))
        .byte(0x12, 0b11) // ACPI, USB legacy
        .byte(0x13, 0b1000) // UEFI
        .byte(0x14, 5)
        .byte(0x15, 27)
        .byte(0x16, 0xFF)
        .byte(0x17, 0xFF)
}

fn system_record(uuid: [u8; 16]) -> St {
    St::new(1, 0x1B)
        .string(0x04, "Micro-Star International Co., Ltd.")
        .string(0x05, "MS-7D25")
        .string(0x06, "1.0")
        .string(0x07, "SYS-SERIAL-1")
        .bytes(0x08, &uuid)
        .byte(0x18, 0x06)
        .string(0x19, "To be filled by O.E.M.")
        .string(0x1A, "Desktop family")
}

fn board_record() -> St {
    St::new(2, 0x0F)
        .string(0x04, "Micro-Star International Co., Ltd.")
        .string(0x05, "PRO Z690-A DDR4(MS-7D25)")
        .string(0x06, "1.0")
        .string(0x07, "BOARD-SERIAL-1")
        .string(0x08, "Default string")
        .byte(0x09, 0b1001) // hosting board, replaceable
        .string(0x0A, "Default string")
        .byte(0x0D, 0x0A)
}

fn chassis_record() -> St {
    St::new(3, 0x16)
        .string(0x04, "Micro-Star International Co., Ltd.")
        .byte(0x05, 0x03)
        .string(0x06, "1.0")
        .string(0x07, "CASE-SERIAL-1")
        .byte(0x09, 3)
        .byte(0x0A, 3)
        .byte(0x0B, 3)
        .byte(0x0C, 3)
        .byte(0x13, 0)
        .byte(0x14, 0)
        .string(0x15, "CASE-SKU")
}

fn slot_record(name: &str, kind: u8, usage: u8, bus: u8, df: u8) -> St {
    St::new(9, 0x11)
        .string(0x04, name)
        .byte(0x05, kind)
        .byte(0x06, 0x0D)
        .byte(0x07, usage)
        .byte(0x08, 0x04)
        .word(0x0D, 0)
        .byte(0x0F, bus)
        .byte(0x10, df)
}

/// A desktop's table: firmware, PC, board, case, two slots, a port and built-in devices.
fn table() -> Vec<u8> {
    let uuid = [
        0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
        0xFF,
    ];
    rsmb(
        3,
        5,
        &[
            bios_record(),
            system_record(uuid),
            board_record(),
            chassis_record(),
            slot_record("PCI_E1", 0xBD, 0x04, 1, 0),
            slot_record("M2_1", 0x17, 0x03, 0xFF, 0xFF),
            St::new(8, 9)
                .string(0x04, "JUSB1")
                .byte(0x05, 0xFF)
                .string(0x06, "USB 3.2")
                .byte(0x07, 0x12)
                .byte(0x08, 0x10),
            St::new(41, 0x0B)
                .string(0x04, "Onboard LAN")
                .byte(0x05, 0x85)
                .byte(0x06, 1)
                .word(0x07, 0)
                .byte(0x09, 3)
                .byte(0x0A, 0),
        ],
    )
}

#[test]
fn the_firmwares_record_reads_every_field() {
    let t = smbios::parse(&table()).unwrap();
    let b = board::bios(&t).unwrap();
    assert_eq!(b.vendor.as_deref(), Some("American Megatrends International, LLC."));
    assert_eq!(b.version.as_deref(), Some("1.40"));
    assert_eq!(b.date.as_deref(), Some("05/17/2024"));
    assert_eq!(b.release, Some((5, 27)));
    assert_eq!(b.ec_release, None, "0xFF means no embedded controller");
    assert_eq!(b.rom_size, Some(32 << 20));
    assert_eq!(b.segment, Some(0xF000));
    assert!(b.uefi);
    assert!(!b.virtual_machine);
    for f in ["PCI", "Upgradeable (flash)", "Boot from CD", "ACPI", "USB legacy", "UEFI"] {
        assert!(b.features.contains(&f), "{f} not in {:?}", b.features);
    }
    // A small ROM: (n + 1) x 64 KB.
    let small = smbios::parse(&rsmb(2, 4, &[St::new(0, 0x18).byte(0x09, 0x3F)])).unwrap();
    assert_eq!(board::bios(&small).unwrap().rom_size, Some(4 << 20));
    // "Characteristics not supported": nothing else is believed.
    let none = smbios::parse(&rsmb(2, 4, &[St::new(0, 0x12).qword(0x0A, 0xFFFF_FFFF)])).unwrap();
    assert!(board::bios(&none).unwrap().features.is_empty());
}

#[test]
fn the_pcs_uuid_follows_its_smbios_versions_byte_order() {
    let b = [
        0x33, 0x22, 0x11, 0x00, 0x55, 0x44, 0x77, 0x66, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE,
        0xFF,
    ];
    assert_eq!(
        board::uuid(&b, (2, 6)).as_deref(),
        Some("00112233-4455-6677-8899-AABBCCDDEEFF")
    );
    assert_eq!(
        board::uuid(&b, (2, 5)).as_deref(),
        Some("33221100-5544-7766-8899-AABBCCDDEEFF")
    );
    assert_eq!(board::uuid(&[0; 16], (3, 0)), None, "not set");
    assert_eq!(board::uuid(&[0xFF; 16], (3, 0)), None, "not present");
    assert_eq!(board::uuid(&[1; 15], (3, 0)), None, "too short");
    let t = smbios::parse(&table()).unwrap();
    let s = board::system(&t).unwrap();
    assert_eq!(s.product.as_deref(), Some("MS-7D25"));
    assert_eq!(s.wake, Some("Power switch"));
    assert_eq!(s.sku, None, "a placeholder is no value");
    assert_eq!(s.family.as_deref(), Some("Desktop family"));
}

#[test]
fn the_board_and_the_case_read_their_kind_features_and_states() {
    let t = smbios::parse(&table()).unwrap();
    let b = &board::boards(&t)[0];
    assert_eq!(b.kind, Some("Motherboard"));
    assert_eq!(b.features, vec!["Hosting board", "Replaceable"]);
    assert_eq!(b.asset_tag, None);
    let c = board::chassis(&t).unwrap();
    assert_eq!(c.kind, Some("Desktop"));
    assert!(!c.lock);
    assert_eq!(c.boot_state, Some("Safe"));
    assert_eq!(c.security, Some("None"));
    assert_eq!(c.sku.as_deref(), Some("CASE-SKU"));
    assert_eq!(board::chassis_kind(0x80 | 0x09), Some("Laptop"));
    assert_eq!(board::chassis_kind(0x24), Some("Stick PC"));
    assert_eq!(board::chassis_kind(0x7F), None);
}

#[test]
fn slots_ports_and_built_in_devices_read_from_the_table() {
    let t = smbios::parse(&table()).unwrap();
    let s = board::slots(&t);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].kind, Some("PCI Express Gen 4 x16"));
    assert_eq!(s[0].width, Some("x16"));
    assert_eq!(s[0].in_use, Some(true));
    assert_eq!(s[0].address, Some((0, 1, 0, 0)));
    assert_eq!(s[1].kind, Some("M.2 Socket 3 (key M)"));
    assert_eq!(s[1].in_use, Some(false));
    assert_eq!(s[1].address, None, "all ones: no address");
    let p = &board::ports(&t)[0];
    assert_eq!(
        (p.kind, p.connector, p.outside.as_deref()),
        (Some("USB"), Some("USB"), Some("USB 3.2"))
    );
    let o = &board::onboard(&t)[0];
    assert_eq!(o.kind, Some("Ethernet"));
    assert!(o.enabled);
    assert_eq!(o.address, Some((0, 3, 0, 0)));
    // The old record (type 10): two bytes per device.
    let old = smbios::parse(&rsmb(
        2,
        4,
        &[St::new(10, 8)
            .byte(0x04, 0x83)
            .string(0x05, "Onboard video")
            .byte(0x06, 0x07)
            .string(0x07, "Onboard sound")],
    ))
    .unwrap();
    let o = board::onboard(&old);
    assert_eq!(o.len(), 2);
    assert_eq!((o[0].kind, o[0].enabled), (Some("Video"), true));
    assert_eq!((o[1].kind, o[1].enabled), (Some("Sound"), false));
}

fn dev(instance: &str, name: &str, hw: &str, cc: &str, bus: u32, dev: u32, func: u32) -> pci::Device {
    pci::Device {
        instance: instance.into(),
        name: name.into(),
        hardware_ids: vec![hw.into()],
        compatible_ids: vec![cc.into(), "PCI\\CC_06".into()],
        bus: Some(bus),
        address: Some((dev << 16) | func),
        service: Some("pci".into()),
        driver_version: Some("10.0.22621.1".into()),
        ..pci::Device::default()
    }
}

fn devices() -> Vec<pci::Device> {
    vec![
        pci::Device {
            link: Some((4, 8)),
            link_max: Some((4, 16)),
            kind: Some(2),
            service: Some("nvlddmkm".into()),
            driver_version: Some("32.0.15.6094".into()),
            ..dev(
                r"PCI\VEN_10DE&DEV_2882&SUBSYS_51601462&REV_A1\4&1",
                "NVIDIA GeForce RTX 4060",
                r"PCI\VEN_10DE&DEV_2882&SUBSYS_51601462&REV_A1",
                r"PCI\CC_030000",
                1,
                0,
                0,
            )
        },
        pci::Device {
            kind: Some(4),
            ..dev(
                r"PCI\VEN_8086&DEV_7A84&SUBSYS_7D251462&REV_11\3&2",
                "Intel(R) Z690 LPC/eSPI Controller - 7A84",
                r"PCI\VEN_8086&DEV_7A84&SUBSYS_7D251462&REV_11",
                r"PCI\CC_060100",
                0,
                31,
                0,
            )
        },
        dev(
            r"PCI\VEN_8086&DEV_4660&SUBSYS_7D251462&REV_02\3&3",
            "Intel(R) Host Bridge/DRAM Registers - 4660",
            r"PCI\VEN_8086&DEV_4660&SUBSYS_7D251462&REV_02",
            r"PCI\CC_060000",
            0,
            0,
            0,
        ),
    ]
}

#[test]
fn pci_ids_classes_and_links_read_from_what_windows_lists() {
    let d = &devices()[0];
    let ids = pci::ids(d);
    assert_eq!(ids.vendor, Some(0x10DE));
    assert_eq!(ids.device, Some(0x2882));
    assert_eq!(ids.subsystem, Some(0x5160_1462));
    assert_eq!(ids.revision, Some(0xA1));
    assert_eq!(ids.class, Some((3, 0, Some(0))));
    assert_eq!(board::ids_text(&ids).as_deref(), Some("10DE:2882 rev A1"));
    assert_eq!(pci::class_name(3, 0, Some(0)), "VGA-compatible controller");
    assert_eq!(pci::class_name(1, 8, Some(2)), "NVMe controller");
    assert_eq!(pci::class_name(0x0C, 3, Some(0x30)), "USB 3 controller (xHCI)");
    assert_eq!(pci::link_text(d).as_deref(), Some("4.0 x8 (max 4.0 x16)"));
    assert_eq!(pci::location(d), Some((1, 0, 0)));
    assert_eq!(pci::link_speed(5), Some("PCIe 5.0 (32 GT/s)"));
    // Built into the chipset: no link of its own.
    assert_eq!(pci::link_text(&devices()[1]), None);
    assert_eq!(pci::no_link(&devices()[1]), "built in");
    assert_eq!(pci::no_link(&devices()[2]), "not reported");
    // Ids that aren't PCI's, or aren't hex, are left alone.
    let odd = pci::Device {
        hardware_ids: vec!["USB\\VID_046D".into(), "PCI\\VEN_ZZZZ&DEV_12".into()],
        ..pci::Device::default()
    };
    assert_eq!(pci::ids(&odd), pci::Ids::default());
}

#[test]
fn the_chipset_is_the_isa_bridge_and_host_bridge_on_bus_0() {
    let list = devices();
    let (lpc, host) = board::chipset(&list);
    assert_eq!(lpc.unwrap().name, "Intel(R) Z690 LPC/eSPI Controller - 7A84");
    assert_eq!(host.unwrap().name, "Intel(R) Host Bridge/DRAM Registers - 4660");
    assert_eq!(board::chipset(&list[..1]), (None, None));
}
