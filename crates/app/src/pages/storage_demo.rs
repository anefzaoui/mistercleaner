//! A made-up PC's drives for the Storage page's published screenshots
//! (`MCL_FACTS_DEMO=storage`, debug and `dev` builds): the drives of the PC a shot is taken on
//! are nobody else's business. With `bitlocker` as well (or alone), the made-up PC has a volume
//! for each thing its BitLocker row can say, more than one PC ever shows at once.

use std::sync::Arc;

use mcl_sysinfo::os::Encryption;
use mcl_sysinfo::storage::*;
use mcl_sysinfo::storage_decode::*;

const GB: u64 = 1_000_000_000;
const MIB: u64 = 1 << 20;

fn named(state: &str) -> bool {
    std::env::var("MCL_FACTS_DEMO").is_ok_and(|v| v.split(',').any(|p| p.trim() == state))
}

pub fn asked_for() -> bool {
    named("storage") || named("bitlocker")
}

/// What the page shows of the made-up PC.
pub fn shown() -> Snapshot {
    if named("bitlocker") {
        with_bitlocker()
    } else {
        snapshot()
    }
}

/// The made-up PC with a volume for each thing the BitLocker row can say.
pub fn with_bitlocker() -> Snapshot {
    Snapshot {
        volumes: Ok(bitlocker_states()),
        ..snapshot()
    }
}

/// A volume for each answer, and for each reason there is none.
fn bitlocker_states() -> Vec<Volume> {
    let state = |protection, conversion, method| {
        Ok(Encryption {
            protection: Some(protection),
            conversion,
            method,
            ..Encryption::default()
        })
    };
    let all = [
        state(1, Some(1), Some(6)),
        state(0, Some(0), None),
        state(0, Some(2), Some(6)),
        state(0, Some(1), Some(6)),
        state(2, None, None),
        Err(Why::Reading),
        Err(Why::AsAdmin),
        Err(Why::TimedOut),
        Err(Why::AllFailed),
        Err(Why::AllNotAsked),
        Err(Why::AllAsleep),
        Err(Why::AllNotOpen),
        Err(Why::SlowList),
        Err(Why::Missing),
        Err(Why::LeftOut),
        Err(Why::Refused),
    ];
    let one = |(n, bitlocker): (u8, Fact<Encryption>)| Volume {
        bitlocker,
        ..volume(
            n + 1,
            &[&format!(r"{}:\", char::from(b'C' + n))],
            "Sample",
            &[(1, MIB + u64::from(n) * 200 * GB, 200 * GB)],
            120 * GB,
        )
    };
    (0..).zip(all).map(one).collect()
}

fn text(s: &str) -> Option<String> {
    Some(s.to_string())
}

fn gpt(number: u32, offset: u64, length: u64, kind: u128) -> Partition {
    Partition {
        number,
        offset,
        length,
        kind: PartitionKind::Gpt(kind),
        active: false,
    }
}

fn device(n: u32, controller: &str) -> DiskDevice {
    DiskDevice {
        path: format!("made-up {n}"),
        controller: text(controller),
        ..DiskDevice::default()
    }
}

/// A drive that gives only its number and names, and for the rest says `why` it has none.
fn blank(number: u32, d: Descriptor, why: Why) -> DriveFacts {
    DriveFacts {
        number: Ok(number),
        descriptor: Ok(d),
        size: Err(why),
        sectors: Err(why),
        seek_penalty: Err(why),
        trim: Err(why),
        layout: Err(why),
        ata: Err(why),
        nvme: Err(why),
        health: Err(why),
        smart: Err(why),
        temperature: Err(why),
        quiet: None,
    }
}

fn descriptor(bus: u32, model: &str, removable: bool) -> Descriptor {
    Descriptor {
        bus,
        removable,
        model: text(model),
        firmware: text("1.00"),
        serial: text("SAMPLE-0001"),
        ..Descriptor::default()
    }
}

fn volume(id: u8, mounts: &[&str], label: &str, extents: &[(u32, u64, u64)], free: u64) -> Volume {
    Volume {
        id: format!(r"\\?\Volume{{00000000-0000-0000-0000-0000000000{id:02x}}}\"),
        mounts: mounts.iter().map(|m| m.to_string()).collect(),
        device: VolumeDevice {
            mounted: true,
            ..VolumeDevice::default()
        },
        extents: Ok(extents
            .iter()
            .map(|&(disk, offset, length)| Extent {
                disk,
                offset,
                length,
            })
            .collect()),
        info: Ok(VolumeInfo {
            label: label.into(),
            serial: 0x1234_5678,
            file_system: "NTFS".into(),
            flags: 0x2_00DA,
        }),
        space: Ok(Space {
            total: extents.iter().map(|e| e.2).sum(),
            free,
            cluster: Some(4096),
        }),
        dirty: Err(Why::NeedsAdmin),
        // The USB drives below keep it from being asked, administrator or not.
        bitlocker: Err(Why::AllNotAsked),
        asleep: false,
        windows: mounts.first() == Some(&r"C:\"),
    }
}

pub fn snapshot() -> Snapshot {
    const EFI: u128 = 0xC12A7328_F81F_11D2_BA4B_00A0C93EC93B;
    const RESERVED: u128 = 0xE3C9E316_0B5C_4DB8_817D_F92DF00215AE;
    const BASIC: u128 = 0xEBD0A0A2_B9E5_4433_87C0_68B6B72699C7;
    const RECOVERY: u128 = 0xDE94BBA4_06D1_4D40_A16A_BFD50179D6AC;
    let sectors = Ok(Sectors {
        logical: 512,
        physical: 4096,
    });
    let work = |disk, read, written, busy| {
        Ok(Activity {
            disk,
            read,
            written,
            busy: Some(busy),
            queue: Some(if busy > 0.0 { 1.0 } else { 0.0 }),
        })
    };

    let (ssd, start) = (1000 * GB, 117 * MIB);
    let recovery = 800 * MIB;
    let system = ssd - start - recovery - MIB;
    let fast = DriveFacts {
        size: Ok(ssd),
        sectors,
        seek_penalty: Ok(false),
        trim: Ok(true),
        layout: Ok(Layout {
            style: Style::Gpt("00000000-0000-0000-0000-000000000001".into()),
            partitions: vec![
                gpt(1, MIB, 100 * MIB, EFI),
                gpt(2, 101 * MIB, 16 * MIB, RESERVED),
                gpt(3, start, system, BASIC),
                gpt(4, start + system, recovery, RECOVERY),
            ],
            cut: false,
        }),
        nvme: Ok(NvmeIdentity {
            model: text("Sample NVMe SSD 1TB"),
            firmware: text("SMPL0100"),
            serial: text("SAMPLE-0001"),
            version: text("1.4"),
            warning: Some(82),
            critical: Some(85),
        }),
        health: Ok(NvmeHealth {
            warnings: 0,
            temperature: Some(41),
            spare: 100,
            spare_threshold: 10,
            used: 7,
            read: 48_300 * GB,
            written: 31_750 * GB,
            power_cycles: 812,
            power_on_hours: 6_540,
            unsafe_shutdowns: 21,
            media_errors: 0,
        }),
        ..blank(
            0,
            descriptor(bus::NVME, "Sample NVMe SSD 1TB", false),
            Why::NotGiven,
        )
    };

    let hdd = 4000 * GB;
    let smart = |id, value, worst, raw| Attribute {
        id,
        value,
        worst,
        raw,
    };
    let slow = DriveFacts {
        size: Ok(hdd),
        sectors,
        seek_penalty: Ok(true),
        trim: Ok(false),
        layout: Ok(Layout {
            style: Style::Gpt("00000000-0000-0000-0000-000000000002".into()),
            partitions: vec![gpt(1, MIB, 3500 * GB, BASIC)],
            cut: false,
        }),
        ata: Ok(AtaIdentity {
            model: text("Sample Hard Disk 4TB"),
            firmware: text("SM01"),
            serial: text("SAMPLE-0002"),
            speed: Some(3),
            speed_max: Some(3),
            rotation: Some(Rotation::Rpm(5400)),
            form: Some("3.5 inch"),
        }),
        smart: Ok(Smart {
            fails: false,
            attributes: vec![
                smart(1, 200, 200, 0),
                smart(3, 180, 176, 5966),
                smart(5, 199, 199, 8),
                smart(9, 71, 71, 21_480),
                smart(12, 99, 99, 1_204),
                smart(194, 116, 103, 34),
                smart(197, 200, 200, 0),
                smart(198, 200, 200, 0),
                smart(199, 200, 200, 0),
            ],
        }),
        ..blank(
            1,
            descriptor(bus::SATA, "Sample Hard Disk 4TB", false),
            Why::NotGiven,
        )
    };

    let reader = DriveFacts {
        quiet: Some(Why::NoMedia),
        ..blank(
            2,
            descriptor(bus::USB, "Sample Card Reader", true),
            Why::NoMedia,
        )
    };
    // Asleep since before it was first asked: its letter says why there is no value.
    let backup = DriveFacts {
        quiet: Some(Why::Asleep),
        ..blank(
            3,
            descriptor(bus::USB, "Sample Backup Disk", false),
            Why::Asleep,
        )
    };
    let mut asleep = volume(5, &[r"G:\"], "", &[(3, MIB, 2000 * GB)], 0);
    asleep.bitlocker = Err(Why::NotAsked);
    asleep.asleep = true;
    (asleep.info, asleep.space) = (Err(Why::Asleep), Err(Why::Asleep));
    let idle = |disk| work(disk, 0.0, 0.0, 0.0);
    let drive = |device, facts: DriveFacts, temperature, activity| Drive {
        device,
        facts: Arc::new(facts),
        temperature,
        activity,
    };
    let warm = |now, others| {
        Ok(Temperature {
            now,
            others,
            ..Temperature::default()
        })
    };
    let mut nvme = device(0, "Standard NVM Express Controller");
    (nvme.link, nvme.link_max) = (Some((4, 4)), Some((4, 4)));
    let mut card = volume(4, &[r"F:\"], "", &[(2, 0, 0)], 0);
    card.bitlocker = Err(Why::NotAsked);
    card.device = VolumeDevice {
        removable: true,
        ..VolumeDevice::default()
    };
    card.info = Err(Why::NoMedia);
    card.space = Err(Why::NoMedia);
    Snapshot {
        drives: Ok(vec![
            drive(
                nvme,
                fast,
                warm(41, vec![46]),
                work(0, 18_400_000.0, 2_300_000.0, 14.0),
            ),
            drive(
                device(1, "Standard SATA AHCI Controller"),
                slow,
                warm(34, Vec::new()),
                idle(1),
            ),
            drive(
                device(2, "USB Mass Storage Device"),
                reader,
                Err(Why::NoMedia),
                idle(2),
            ),
            drive(
                device(3, "USB Attached SCSI (UAS) Mass Storage Device"),
                backup,
                Err(Why::Asleep),
                idle(3),
            ),
        ]),
        volumes: Ok(vec![
            volume(1, &[r"C:\"], "Windows", &[(0, start, system)], 412 * GB),
            volume(
                2,
                &[r"D:\", r"C:\Media\"],
                "Files",
                &[(1, MIB, 3500 * GB)],
                640 * GB,
            ),
            card,
            asleep,
        ]),
    }
}
