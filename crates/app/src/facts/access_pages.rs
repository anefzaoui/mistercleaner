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
use mcl_sysinfo::{Page, network_page, storage_page};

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
