//! Every System Info category as a made-up PC has it, for the screen-reader tests: no reader runs
//! and no drive is asked. Each detail that identifies a PC or its owner starts with `ID-`, or is
//! an address kept for documentation.

use std::sync::Arc;

use mcl_sysinfo::board::{self, Bios, Board, BoardFacts, Chassis, System};
use mcl_sysinfo::cpu::{self, CpuFacts};
use mcl_sysinfo::live::{Live, Memory};
use mcl_sysinfo::network::{Adapter, Neighbour, NetDevice, Proxy, Rates, Slow, Snapshot};
use mcl_sysinfo::os::{self, OsFacts};
use mcl_sysinfo::ram::{self, RamFacts};
use mcl_sysinfo::smbios::{Module, Socket};
use mcl_sysinfo::summary::{self, Basics, Cpu, Got};
use mcl_sysinfo::{Page, devices_page, network_page, storage_page};

fn id(what: &str) -> Option<String> {
    Some(format!("ID-{what}"))
}

fn text(s: &str) -> Option<String> {
    Some(s.to_string())
}

fn live() -> Live {
    Live {
        uptime_s: Some(3 * 3600),
        memory: Some(Memory {
            total: 32 << 30,
            available: 20 << 30,
            ..Memory::default()
        }),
        load: Some(37.0),
        ..Live::default()
    }
}

fn module(slot: &str, serial: &str) -> Module {
    Module {
        slot: text(slot),
        size: Some(16 << 30),
        kind: Some("DDR5"),
        speed: Some(5600),
        serial: id(serial),
        asset_tag: id("module-tag"),
        ..Module::default()
    }
}

fn network() -> Snapshot {
    let ip = |s: &str| s.parse().expect("an address");
    let wired = Adapter {
        guid: "{00000000-0000-0000-0000-00000000000A}".into(),
        luid: 1,
        name: "Ethernet".into(),
        description: "Example Ethernet Adapter".into(),
        mac: vec![0, 0, 0x5E, 0, 0x53, 1],
        if_type: 6,
        oper: 1,
        mtu: 1500,
        index4: 5,
        gateways: vec![ip("192.0.2.1")],
        dns: vec![ip("192.0.2.53"), ip("192.0.2.54")],
        suffix: "id-suffix.example".into(),
        dhcp4: Some(ip("192.0.2.2")),
        ..Adapter::default()
    };
    Snapshot {
        build: 26100,
        at: 1_790_000_000,
        rates: [(
            wired.luid,
            Rates {
                receive: 4_000_000.0,
                send: 1_000_000.0,
                received: vec![1_000_000.0, 8_000_000.0, 4_000_000.0],
                sent: vec![1_000_000.0],
            },
        )]
        .into(),
        slow: Arc::new(Slow {
            host_name: id("host"),
            user_proxy: Some(Proxy {
                server: text("id-proxy.example:8080"),
                ..Proxy::default()
            }),
            devices: Some(vec![NetDevice {
                guid: wired.guid.clone(),
                instance: r"PCI\MADE_UP\1".into(),
                name: wired.description.clone(),
                connection: text("Ethernet"),
                ..NetDevice::default()
            }]),
            ..Slow::default()
        }),
        neighbours: Some(vec![Neighbour {
            index: 5,
            ip: ip("192.0.2.77"),
            mac: vec![0, 0, 0x5E, 0, 0x53, 0x77],
            state: 6,
            router: false,
        }]),
        adapters: Some(vec![wired]),
        interfaces: None,
        routes: None,
        wifi: Ok(Vec::new()),
    }
}

/// All of them.
pub fn all() -> Vec<Page> {
    let live = live();
    let cpu = CpuFacts {
        build: 26100,
        sockets: vec![Socket {
            designation: text("CPU 1"),
            populated: true,
            serial: id("cpu-serial"),
            asset_tag: id("cpu-tag"),
            ..Socket::default()
        }],
        load: Some(37.0),
        arch: "x64",
        ..CpuFacts::default()
    };
    let os = OsFacts {
        version: (10, 0, 26100),
        product_name: text("Windows 11 Pro"),
        registered_owner: id("owner"),
        registered_org: id("organisation"),
        product_id: id("product"),
        computer: id("computer"),
        user: id("user"),
        zone_display: text("(UTC+01:00) ID-zone"),
        ..OsFacts::default()
    };
    let ram = RamFacts {
        has_table: true,
        modules: vec![
            module("DIMM_A1", "module-1"),
            Module {
                slot: text("DIMM_A2"),
                ..Module::default()
            },
            module("DIMM_B1", "module-2"),
        ],
        installed: Some(32 << 30),
        ..RamFacts::default()
    };
    let board = BoardFacts {
        build: 26100,
        has_table: true,
        bios: Some(Bios::default()),
        system: Some(System {
            maker: text("Example"),
            serial: id("system-serial"),
            uuid: id("uuid"),
            ..System::default()
        }),
        boards: vec![Board {
            maker: text("Example"),
            serial: id("board-serial"),
            asset_tag: id("board-tag"),
            ..Board::default()
        }],
        chassis: Some(Chassis::default()),
        ..BoardFacts::default()
    };
    let devices = crate::pages::devices_demo::shown();
    let live_devices = Live {
        gpus: crate::pages::devices_demo::gpus(),
        ..Live::default()
    };
    let of_devices = ["graphics", "optical", "audio", "peripherals"].map(|id| {
        devices_page::page(id, Got::Read(&devices), Some(&live_devices)).expect("one of its pages")
    });
    let mut all = vec![
        summary::page(&Basics::default(), Cpu::Read(&cpu), Some(&live)),
        cpu::page(&cpu),
        os::page(Got::Read(&os), Got::Reading, Got::TimedOut, Some(&live)),
        ram::page(Got::Read(&ram), Some(&live)),
        board::page(&board),
        storage_page::page(Got::Read(&crate::pages::storage_demo::snapshot())),
        network_page::page(Got::Read(&network()), None),
    ];
    all.extend(of_devices);
    all
}
