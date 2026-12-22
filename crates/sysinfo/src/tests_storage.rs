//! The Storage page against a made-up PC: what it asks, what it leaves alone, what it shows, and
//! what a copy hides.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::copy::{self, HIDDEN};
use crate::model::{Item, Page};
use crate::os::{Wmi, WmiError, WmiRow};
use crate::storage::*;
use crate::storage_page;
use crate::summary::Got;
use crate::testdata::Rng;
use crate::testdata_storage::*;

/// A volume of the made-up PC.
#[derive(Clone, Default)]
struct Vol {
    id: String,
    mounts: Vec<String>,
    device: VolumeDevice,
    info: Option<VolumeInfo>,
    info_error: u32,
    space: Option<Space>,
    dirty: bool,
}

struct World {
    build: u32,
    elevated: bool,
    disks: Option<Vec<DiskDevice>>,
    volumes: Vec<Vol>,
    answers: HashMap<(String, Ask), Result<Vec<u8>, u32>>,
    asleep: HashSet<String>,
    /// Path, and how many questions it still answers before it is gone.
    vanishes: Option<(String, usize)>,
    /// A question that never comes back while this holds.
    hangs: Option<(String, Ask)>,
    panics: Option<String>,
    wmi: HashMap<&'static str, Vec<WmiRow>>,
    /// Every question, as "what path".
    asked: Vec<String>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<World>>);

impl Fake {
    fn new() -> Fake {
        Fake(Arc::new(Mutex::new(World {
            build: 26100,
            elevated: false,
            disks: Some(Vec::new()),
            volumes: Vec::new(),
            answers: HashMap::new(),
            asleep: HashSet::new(),
            vanishes: None,
            hangs: None,
            panics: None,
            wmi: HashMap::new(),
            asked: Vec::new(),
        })))
    }

    fn with(&self, f: impl FnOnce(&mut World)) -> &Fake {
        f(&mut self.0.lock().unwrap());
        self
    }

    /// Adds drive `n`, whose answers are `a`; the rest it doesn't know.
    fn drive(&self, n: u32, a: Vec<(Ask, Vec<u8>)>) -> &Fake {
        self.with(|w| {
            let path = format!("disk{n}");
            w.disks.as_mut().unwrap().push(DiskDevice {
                path: path.clone(),
                instance: format!(r"SCSI\DISK&VEN_ACME\{n}"),
                name: Some(format!("Windows' name {n}")),
                internal: Some(true),
                controller: Some("Made-up controller".into()),
                controller_instance: Some(r"PCI\VEN_0000\1".into()),
                link: Some((3, 4)),
                link_max: Some((4, 4)),
            });
            w.answers
                .insert((path.clone(), Ask::Number), Ok(number_bytes(n)));
            for (ask, b) in a {
                w.answers.insert((path.clone(), ask), Ok(b));
            }
        })
    }

    /// A mounted volume on `extents`, half full.
    fn volume(&self, name: &str, mounts: &[&str], extents: &[(u32, u64, u64)]) -> &Fake {
        let id = format!(r"\\?\Volume{{{name}}}\");
        self.with(|w| {
            w.answers.insert(
                (id.trim_end_matches('\\').into(), Ask::Extents),
                Ok(extents_bytes(extents)),
            );
            let total: u64 = extents.iter().map(|e| e.2).sum();
            w.volumes.push(Vol {
                id,
                mounts: mounts.iter().map(|m| m.to_string()).collect(),
                device: VolumeDevice {
                    mounted: true,
                    ..VolumeDevice::default()
                },
                info: Some(VolumeInfo {
                    label: format!("LABEL-{name}"),
                    serial: 0x5EC2_E7ED,
                    file_system: "NTFS".into(),
                    flags: 0xFF,
                }),
                info_error: 5,
                space: Some(Space {
                    total,
                    free: total / 2,
                    cluster: Some(4096),
                }),
                dirty: false,
            });
        })
    }

    fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().asked.clone()
    }

    fn count(&self, what: &str) -> usize {
        self.asked().iter().filter(|a| a.starts_with(what)).count()
    }

    fn note(&self, what: String) {
        self.0.lock().unwrap().asked.push(what);
    }

    fn vol<T>(&self, id: &str, f: impl FnOnce(&Vol) -> T) -> T {
        let w = self.0.lock().unwrap();
        f(w.volumes.iter().find(|v| v.id == id).expect("a volume"))
    }
}

impl StorageProbe for Fake {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        });
    }
    fn build(&self) -> u32 {
        self.0.lock().unwrap().build
    }
    fn elevated(&self) -> bool {
        self.0.lock().unwrap().elevated
    }
    fn disks(&self) -> Option<Vec<DiskDevice>> {
        self.0.lock().unwrap().disks.clone()
    }
    fn ask(&self, path: &str, ask: Ask) -> Result<Vec<u8>, u32> {
        self.note(format!("{ask:?} {path}"));
        while self.0.lock().unwrap().hangs == Some((path.into(), ask)) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut w = self.0.lock().unwrap();
        if let Some((p, left)) = &mut w.vanishes
            && p == path
        {
            if *left == 0 {
                return Err(1167);
            }
            *left -= 1;
        }
        let panics = w.panics.as_deref() == Some(path);
        let answer = w.answers.get(&(path.into(), ask)).cloned();
        drop(w);
        assert!(
            !panics,
            "storage test: this drive's reader fails on purpose"
        );
        answer.unwrap_or(Err(1))
    }
    fn awake(&self, path: &str) -> Option<bool> {
        // A volume's drives are asked by their numbers.
        let path = path.replace(r"\\.\PhysicalDrive", "disk");
        Some(!self.0.lock().unwrap().asleep.contains(&path))
    }
    fn volumes(&self) -> Option<Vec<String>> {
        let w = self.0.lock().unwrap();
        Some(w.volumes.iter().map(|v| v.id.clone()).collect())
    }
    fn volume_device(&self, volume: &str) -> Result<VolumeDevice, u32> {
        Ok(self.vol(volume, |v| v.device))
    }
    fn mounts(&self, volume: &str) -> Vec<String> {
        self.vol(volume, |v| v.mounts.clone())
    }
    fn volume_info(&self, volume: &str) -> Result<VolumeInfo, u32> {
        self.note(format!("info {volume}"));
        self.vol(volume, |v| v.info.clone().ok_or(v.info_error))
    }
    fn space(&self, volume: &str) -> Result<Space, u32> {
        self.note(format!("space {volume}"));
        self.vol(volume, |v| v.space.ok_or(v.info_error))
    }
    fn dirty(&self, volume: &str) -> Result<bool, u32> {
        self.note(format!("dirty {volume}"));
        Ok(self.vol(volume, |v| v.dirty))
    }
    fn windows_root(&self) -> Option<String> {
        Some(r"C:\".into())
    }
    fn wmi(&self, _: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        self.note(format!("wmi {query}"));
        let w = self.0.lock().unwrap();
        let class = query.split("FROM ").nth(1).unwrap();
        let class = class.split(' ').next().unwrap();
        w.wmi.get(class).cloned().ok_or(WmiError::Missing)
    }
}

/// An NVMe drive with every answer Windows 10 and later give.
fn nvme(size: u64) -> Vec<(Ask, Vec<u8>)> {
    vec![
        (
            DEVICE,
            descriptor_bytes(17, false, ["", "ACME NV1", "OLD", "0000_SECRET_EUI."]),
        ),
        (ALIGNMENT, sectors_bytes(512, 4096)),
        (SEEK_PENALTY, flag_bytes(false)),
        (TRIM, flag_bytes(true)),
        (Ask::Geometry, geometry_bytes(size as i64)),
        (
            Ask::Layout,
            gpt_bytes(&[
                (1, 1 << 20, 100 << 20, EFI),
                (2, 101 << 20, size - (101 << 20), BASIC),
            ]),
        ),
        (NVME_IDENTITY, protocol_bytes(&nvme_identity_bytes())),
        (NVME_HEALTH, protocol_bytes(&nvme_health_bytes(0, 3))),
        (TEMPERATURE, temperature_bytes(85, 82, &[(0, 41)])),
    ]
}

/// A SATA hard disk.
fn spinner(size: u64) -> Vec<(Ask, Vec<u8>)> {
    vec![
        (
            DEVICE,
            descriptor_bytes(
                11,
                false,
                ["", "ACME SPINNER 4TB", "82.00A82", "WX12SECRET"],
            ),
        ),
        (ALIGNMENT, sectors_bytes(512, 512)),
        (SEEK_PENALTY, flag_bytes(true)),
        (TRIM, flag_bytes(false)),
        (Ask::Geometry, geometry_bytes(size as i64)),
        (
            Ask::Layout,
            mbr_bytes(&[(1, 1 << 20, size - (1 << 20), 7, true)]),
        ),
        (
            ATA_IDENTITY,
            protocol_bytes(&ata_bytes(7200, 0b1110, 0b0110)),
        ),
        (
            Ask::Forecast,
            smart_bytes(0, &[(5, 100, 100, 0), (9, 90, 90, 6543), (12, 99, 99, 321)]),
        ),
        (TEMPERATURE, temperature_bytes(60, 55, &[(0, 36)])),
    ]
}

const GB: u64 = 1 << 30;

/// Samples at `now` until every answer came.
fn settle(r: &mut Reader<Fake>, now: Duration, a: Option<&[Activity]>) -> Snapshot {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let s = r.sample(now, a);
        if !r.waiting() {
            return s;
        }
        assert!(Instant::now() < end, "answers never came");
    }
}

/// The page once everything was read.
fn page(f: &Fake) -> Page {
    let s = settle(
        &mut Reader::new(f.clone(), Distrust::default()),
        Duration::ZERO,
        None,
    );
    storage_page::page(Got::Read(&s))
}

fn text(p: &Page) -> String {
    copy::page_text(p, false)
}

#[track_caller]
fn has(text: &str, want: &str) {
    assert!(text.contains(want), "{want:?} not in:\n{text}");
}

/// One section's text.
fn section(p: &Page, title: &str) -> String {
    let s = p.sections.iter().position(|s| s.title.starts_with(title));
    let s = s.unwrap_or_else(|| panic!("no section {title:?} in {}", text(p)));
    copy::section_text(p, s, false)
}

/// Every question may be sent by a program with no rights to the drive: bits 14 and 15 of a
/// control code are the access it needs, and none asks for any (writing is one).
#[test]
fn no_question_needs_access_to_the_drive() {
    for a in Ask::ALL {
        assert_eq!(a.code() >> 14 & 3, 0, "{a:?}");
        assert!(a.input().len() <= a.room(), "{a:?}");
    }
}

#[test]
fn an_nvme_drive_and_its_volume_show_everything() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, 500 * GB - (101 << 20))]);
    let work = [Activity {
        disk: 0,
        read: 3.0 * 1024.0 * 1024.0,
        written: 0.0,
        busy: Some(12.4),
        queue: Some(1.0),
    }];
    let s = settle(
        &mut Reader::new(f, Distrust::default()),
        Duration::ZERO,
        Some(&work),
    );
    let p = storage_page::page(Got::Read(&s));
    let top = section(&p, "Overview");
    has(
        &top,
        "Drive 0: ACME NV1 1TB, NVMe solid-state drive, 500 GB, 41 °C, health: good",
    );
    has(&top, "C: (NTFS): 499.9 GB, 250 GB used (50 %), 250 GB free");
    let d = section(&p, "Drive 0: ACME NV1 1TB");
    for want in [
        "Capacity: 500 GB (536,870,912,000 bytes)",
        "Space used: 250 GB of 500 GB (50 %)",
        "Health: Good",
        "Temperature: 41 °C",
        "Temperature limits: warns at 82 °C, critical at 85 °C",
        "Reading: 3 MB/s",
        "Writing: 0 KB/s",
        "Busy: 12 %",
        "Queue: 1 request",
        "Rated life used: 3 %",
        "Spare blocks: 100 % left (warns below 10 %)",
        "Powered on for: 6,543 h (272 days)",
        "Power cycles: 321",
        "Unsafe shutdowns: 12",
        "Interface: NVMe 1.4",
        "Link speed: PCIe 3.0 (8 GT/s) x4, at most PCIe 4.0 (16 GT/s) x4",
        "Connected to: Made-up controller",
        "Rotation: none (no moving parts)",
        "TRIM: supported",
        "Sector size: 512 bytes (stored as 4 KB)",
        "Firmware: 2B2QEXM7",
        "Serial number: NV1SECRET",
        "Partition style: GPT",
        "Unallocated: none",
        "EFI system",
    ] {
        has(&d, want);
    }
    let v = section(&p, "Volume C: (Windows)");
    for want in [
        "Label: LABEL-c",
        "Cluster size: 4 KB",
        "Letters: C:",
        "Mount folders: none",
        "On: drive 0",
        "BitLocker: needs administrator rights",
        "Needs a check: needs administrator rights",
        "Volume serial number: 5EC2-E7ED",
    ] {
        has(&v, want);
    }
}

#[test]
fn a_hard_disk_shows_its_smart_attributes() {
    let f = Fake::new();
    f.drive(1, spinner(4000 * GB));
    let d = section(&page(&f), "Drive 1: ACME SPINNER 4TB");
    for want in [
        "Kind: Hard disk",
        "Rotation: 7,200 turns a minute",
        "Form factor: 3.5 inch",
        "Link speed: SATA 6 Gb/s",
        "Partition style: MBR",
        "Disk id: DEADBEEF",
        "Powered on for: 6,543 h (272 days)",
        "SMART attribute",
        "Sectors replaced",
        "NTFS or exFAT, active",
        "Space used: no volume on it that Windows has open",
    ] {
        has(&d, want);
    }
}

/// Every identifying value there is, each once in a made-up PC, is hidden in copies and in
/// published pictures alike.
#[test]
fn hide_identifying_details_covers_every_identifying_value() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(4000 * GB));
    f.drive(
        2,
        vec![
            (
                DEVICE,
                descriptor_bytes(7, false, ["ACME", "STICK", "1", "USBSECRET"]),
            ),
            (Ask::Geometry, geometry_bytes(1 << 30)),
        ],
    );
    f.drive(
        3,
        vec![(DEVICE, descriptor_bytes(16, false, ["", "Space", "", ""]))],
    );
    f.volume(
        "volume-id-1",
        &[r"C:\", r"D:\FOLDERSECRET\"],
        &[(0, 101 << 20, 9 * GB)],
    );
    f.volume("volume-id-2", &[], &[(1, 1 << 20, 9 * GB)]);
    let p = page(&f);
    let secrets = [
        "NV1SECRET",
        "WX12SECRET",
        "USBSECRET",
        "FOLDERSECRET",
        "LABEL-volume-id-1",
        "LABEL-volume-id-2",
        "5EC2-E7ED",
        r"\\?\Volume{volume-id-1}",
        r"\\?\Volume{volume-id-2}",
        "00112233-4455-6677-8899-AABBCCDDEEFF",
        "DEADBEEF",
    ];
    let open = text(&p);
    let hidden = copy::page_text(&p, true);
    let drawn = text(&copy::masked(&p));
    for s in secrets {
        has(&open, s);
        assert!(!hidden.contains(s), "{s} in a copy:\n{hidden}");
        assert!(!drawn.contains(s), "{s} in a picture:\n{drawn}");
    }
    for t in [&hidden, &drawn] {
        assert!(!t.contains("SECRET") && !t.contains("volume-id"), "{t}");
        has(t, &format!("Serial number: {HIDDEN}"));
        has(t, &format!("Mount folders: 1 {HIDDEN}"));
    }
    // What isn't identifying stays.
    has(&hidden, "ACME SPINNER 4TB");
    has(&hidden, "Letters: C:");
}

#[test]
fn a_pc_without_drives_says_so() {
    let p = page(&Fake::new());
    has(&text(&p), "Drives: none found");
    has(&text(&p), "Volumes: none found");
    assert_eq!(p.sections.len(), 1);
    // Nor a list at all.
    let f = Fake::new();
    f.with(|w| w.disks = None);
    has(&text(&page(&f)), "Drives: couldn't be read");
    // Before the first answers.
    has(
        &text(&storage_page::page(Got::Reading)),
        "Drives: reading...",
    );
}

/// An empty card reader: it says so, and its volume is never opened (which is what brings
/// Windows' "No Disk" box). A card put in is read.
#[test]
fn an_empty_reader_is_left_alone_until_a_card_comes() {
    let f = Fake::new();
    f.drive(
        4,
        vec![(
            DEVICE,
            descriptor_bytes(7, true, ["ACME", "READER", "1", ""]),
        )],
    );
    f.volume("reader", &[r"E:\"], &[(4, 0, GB)]);
    let volume = r"\\?\Volume{reader}";
    let media = |r: Result<Vec<u8>, u32>| {
        f.with(|w| {
            w.answers.insert(("disk4".into(), Ask::Media), r.clone());
            w.answers.insert((volume.into(), Ask::Media), r.clone());
            w.volumes[0].device = VolumeDevice {
                optical: false,
                removable: true,
                mounted: r.is_ok(),
            };
        });
    };
    media(Err(21));
    let mut r = Reader::new(f.clone(), Distrust::default());
    let s = settle(&mut r, Duration::ZERO, None);
    let p = storage_page::page(Got::Read(&s));
    let top = section(&p, "Overview");
    has(&top, "Drive 4: ACME READER: no card or disk in it");
    has(&top, "E:: no card or disk in it");
    has(&section(&p, "Drive 4"), "Partitions: no card or disk in it");
    for never in ["info", "space", "dirty", "Geometry", "Layout", "Forecast"] {
        assert_eq!(f.count(never), 0, "{never}: {:?}", f.asked());
    }
    // The other "nothing in it" error reads the same.
    let asked = f.count("Media disk4");
    media(Err(1112));
    has(&text(&page(&f)), "E:: no card or disk in it");

    f.with(|w| {
        w.answers
            .insert(("disk4".into(), Ask::Geometry), Ok(geometry_bytes(1 << 30)));
    });
    media(Ok(vec![]));
    settle(&mut r, Duration::from_secs(6), None);
    assert_eq!(f.count("Media disk4"), asked + 1, "asked too often");
    let s = settle(&mut r, Duration::from_secs(31), None);
    let t = text(&storage_page::page(Got::Read(&s)));
    has(&t, "Capacity: 1 GB");
    has(&t, "E: (NTFS): 1 GB");
}

/// Unplugged in the middle of its read: each fact it no longer gave says why, it isn't asked
/// again and again, and it leaves the page once Windows no longer lists it.
#[test]
fn a_drive_unplugged_while_read() {
    for answered in 0..12 {
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.volume("x", &[r"X:\"], &[(0, 101 << 20, GB)]);
        f.with(|w| {
            w.vanishes = Some(("disk0".into(), answered));
            w.volumes[0].info = None;
            w.volumes[0].space = None;
            w.volumes[0].info_error = 1167;
        });
        let mut r = Reader::new(f.clone(), Distrust::default());
        let s = settle(&mut r, Duration::ZERO, None);
        let p = storage_page::page(Got::Read(&s));
        if answered < 9 {
            has(&section(&p, "Drive"), "the drive was unplugged");
            let to_drive = f.asked().iter().filter(|a| a.ends_with(" disk0")).count();
            assert_eq!(to_drive, answered + 1, "asked on after it was gone");
        }
        has(&section(&p, "Volume X:"), "Size: the drive was unplugged");
        assert_eq!(f.count("space"), 0, "asked on after it was gone");
        f.with(|w| {
            w.disks = Some(Vec::new());
            w.volumes.clear();
        });
        // The volumes' own thread may be asking still: the world has none to answer for.
        let s = settle(&mut r, Duration::from_secs(5), None);
        assert_eq!(s.drives.unwrap(), []);
        assert_eq!(s.volumes.unwrap(), []);
    }
}

#[test]
fn access_denied_says_administrator_rights() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("d", &[r"D:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        for a in [NVME_HEALTH, TEMPERATURE, Ask::Layout] {
            w.answers.insert(("disk0".into(), a), Err(5));
        }
        w.volumes[0].info = None;
        w.volumes[0].space = None;
    });
    let p = page(&f);
    let d = section(&p, "Drive 0");
    for want in [
        "Health",
        "Temperature",
        "Powered on for",
        "Partitions",
        "Disk id",
    ] {
        has(&d, &format!("{want}: needs administrator rights"));
    }
    has(&d, "Firmware: 2B2QEXM7");
    let v = section(&p, "Volume D:");
    for want in [
        "Label",
        "File system",
        "Size",
        "Used",
        "Volume serial number",
    ] {
        has(&v, &format!("{want}: needs administrator rights"));
    }
    // An administrator who is refused isn't told to become one.
    f.with(|w| w.elevated = true);
    has(
        &section(&page(&f), "Drive 0"),
        "Health: Windows refused to tell (access denied)",
    );
}

/// A volume over two drives: named on each, its space counted on neither.
#[test]
fn a_volume_over_several_drives() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.drive(1, spinner(1000 * GB));
    let part = 1000 * GB - (1 << 20);
    f.volume("s", &[r"S:\"], &[(0, 1 << 20, part), (1, 1 << 20, part)]);
    let p = page(&f);
    has(
        &section(&p, "Volume S:"),
        "On: drives 0, 1 (one volume over several drives)",
    );
    for d in ["Drive 0", "Drive 1"] {
        let t = section(&p, d);
        has(
            &t,
            "Space used: its volume is on several drives: see the volume",
        );
        has(&t, "not shown: its volume has more than one part");
        has(&t, "S:");
    }
    // Beside a volume of its own.
    f.volume("t", &[r"T:\"], &[(0, 500 * GB, GB)]);
    has(
        &section(&page(&f), "Drive 0"),
        "Space used: 512 MB, and a part of a volume on several drives",
    );
}

/// A sleeping drive is asked only for its number and what its driver remembers, and its
/// volumes aren't touched; once awake it is read, and asleep again it keeps what was read.
#[test]
fn a_sleeping_drive_is_not_woken() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.volume("z", &[r"Z:\"], &[(0, 1 << 20, 1000 * GB - (1 << 20))]);
    f.with(|w| {
        w.asleep.insert("disk0".into());
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    let s = settle(&mut r, Duration::ZERO, None);
    let t = text(&storage_page::page(Got::Read(&s)));
    has(
        &t,
        "ACME SPINNER 4TB: the drive is asleep, and isn't woken to read this",
    );
    has(&t, "Z:: the drive is asleep, and isn't woken to read this");
    let quiet = [
        format!("{:?} disk0", Ask::Number),
        format!("{DEVICE:?} disk0"),
    ];
    for a in f.asked() {
        let known = quiet.contains(&a) || a.starts_with("Extents");
        assert!(known, "asked a sleeping drive: {a}");
    }

    f.with(|w| w.asleep.clear());
    settle(&mut r, Duration::from_secs(5), None);
    let s = settle(&mut r, Duration::from_secs(10), None);
    has(
        &text(&storage_page::page(Got::Read(&s))),
        "Capacity: 1000 GB",
    );

    f.with(|w| {
        w.asleep.insert("disk0".into());
        w.asked.clear();
    });
    let work = [Activity {
        read: 1.0,
        ..Activity::default()
    }];
    for t in [100, 200, 300] {
        let s = settle(&mut r, Duration::from_secs(t), Some(&work));
        let t = text(&storage_page::page(Got::Read(&s)));
        has(&t, "Capacity: 1000 GB");
        has(&t, "500 GB used (50 %), 500 GB free (asleep)");
    }
    for a in f.asked() {
        assert!(a.starts_with("Extents"), "asked a sleeping drive: {a}");
    }
}

/// A USB bridge may reset, and lose what is being written, when it is asked for the drive's own
/// records: a drive not positively known as an internal SATA or NVMe one is asked the basics
/// alone, however long the page is open and however much the drive works.
#[test]
fn only_internal_sata_and_nvme_drives_are_asked_more_than_the_basics() {
    let (sata, nvme) = (Some(11), Some(17));
    let mut cases = vec![(None, Some(true))];
    // Every bus there is, and some there aren't.
    cases.extend(
        (0..=30)
            .filter(|b| ![11, 17].contains(b))
            .map(|b| (Some(b), Some(true))),
    );
    // The right bus, but outside the PC, or Windows doesn't say.
    for bus in [sata, nvme] {
        cases.extend([(bus, Some(false)), (bus, None)]);
    }
    for (bus, internal) in cases {
        let f = Fake::new();
        // It would answer everything, were it asked.
        let mut a = nvme_and_spinner_answers();
        a.retain(|(ask, _)| *ask != DEVICE);
        if let Some(bus) = bus {
            let d = descriptor_bytes(bus, false, ["ACME", "BOX", "1", "S"]);
            a.push((DEVICE, d));
        }
        f.drive(0, a);
        f.with(|w| w.disks.as_mut().unwrap()[0].internal = internal);
        let work = [Activity {
            written: 4096.0,
            ..Activity::default()
        }];
        let mut r = Reader::new(f.clone(), Distrust::default());
        for t in [0, 5, 100, 200, 300] {
            settle(&mut r, Duration::from_secs(t), Some(&work));
        }
        let asked = f.asked();
        assert_eq!(asked[0], format!("{DEVICE:?} disk0"), "the first question");
        let basics =
            [Ask::Number, DEVICE, Ask::Geometry, Ask::Layout].map(|a| format!("{a:?} disk0"));
        for a in asked {
            assert!(basics.contains(&a), "{bus:?} {internal:?} was asked {a}");
        }
        let s = settle(&mut r, Duration::from_secs(301), Some(&work));
        let d = section(&storage_page::page(Got::Read(&s)), "Drive 0");
        for row in ["Health", "Temperature", "Powered on for", "TRIM"] {
            has(
                &d,
                &format!("{row}: not asked: only internal SATA and NVMe"),
            );
        }
        has(&d, "Capacity: 500 GB");
    }
    // The two that are: asked for all of it.
    for (bus, record) in [(sata, ATA_IDENTITY), (nvme, NVME_HEALTH)] {
        let f = Fake::new();
        let mut a = nvme_and_spinner_answers();
        a.retain(|(ask, _)| *ask != DEVICE);
        let d = descriptor_bytes(bus.unwrap(), false, ["ACME", "IN", "1", "S"]);
        a.push((DEVICE, d));
        f.drive(0, a);
        page(&f);
        for ask in [record, TEMPERATURE] {
            assert_eq!(f.count(&format!("{ask:?} disk0")), 1, "{ask:?}");
        }
    }
}

/// Every answer a drive could give.
fn nvme_and_spinner_answers() -> Vec<(Ask, Vec<u8>)> {
    let mut a = spinner(500 * GB);
    a.extend(nvme(500 * GB));
    a
}

/// One failure, and the drive is left alone: by the rest of that read, by every later sample, by
/// its volumes, and by a page opened anew.
#[test]
fn a_drive_that_failed_once_is_never_asked_again() {
    // Not working, I/O error, timeouts, gone, and an error nobody expected.
    for code in [31, 1117, 121, 1460, 1167, 433, 4242] {
        for at in [DEVICE, Ask::Layout, NVME_HEALTH, TEMPERATURE] {
            let f = Fake::new();
            f.drive(0, nvme(500 * GB));
            f.drive(1, spinner(1000 * GB));
            f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
            f.with(|w| {
                w.answers.insert(("disk0".into(), at), Err(code));
            });
            let to_drive = || {
                let all = f.asked();
                all.into_iter()
                    .filter(|a| a.ends_with(" disk0"))
                    .collect::<Vec<_>>()
            };
            let distrust = Distrust::default();
            let mut r = Reader::new(f.clone(), distrust.clone());
            settle(&mut r, Duration::ZERO, None);
            let asked = to_drive();
            assert_eq!(
                asked.last(),
                Some(&format!("{at:?} disk0")),
                "{code}: asked on"
            );
            settle(&mut r, Duration::from_secs(5), None);
            let volumes = f.count("space");
            for t in [10, 100, 200, 300] {
                settle(&mut r, Duration::from_secs(t), None);
            }
            // (Without its number nobody knows which volumes are on it.)
            if at != DEVICE {
                assert_eq!(f.count("space"), volumes, "{code}: its volume was asked");
            }
            let mut again = Reader::new(f.clone(), distrust);
            let s = settle(&mut again, Duration::ZERO, None);
            assert_eq!(to_drive(), asked, "{code} at {at:?}");
            let p = storage_page::page(Got::Read(&s));
            has(
                &text(&p),
                "not asked again: the drive failed to answer before",
            );
            // The other drive goes on.
            has(&section(&p, "Drive 1"), "Temperature: 36 °C");
        }
    }
}

/// A drive's own error on one of its volumes counts as well.
#[test]
fn a_volume_that_fails_silences_its_drive() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        w.volumes[0].info = None;
        w.volumes[0].info_error = 1117;
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    let asked = f.asked().len();
    for t in [10, 100, 200] {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(f.asked().len(), asked, "{:?}", f.asked());
}

/// A hard disk's temperature is read again only once it worked: asking an idle one would keep
/// it from going to sleep. A solid-state drive's is read every few seconds.
#[test]
fn an_idle_hard_disk_is_left_idle() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.drive(1, nvme(500 * GB));
    let count = |n: u32| f.count(&format!("{TEMPERATURE:?} disk{n}"));
    let still = [0, 1].map(|disk| Activity {
        disk,
        ..Activity::default()
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in 0..200 {
        settle(&mut r, Duration::from_secs(t), Some(&still));
    }
    assert_eq!(count(0), 1);
    assert_eq!(count(1), 40);
    let mut work = still;
    work[0].written = 4096.0;
    f.with(|w| {
        let hot = temperature_bytes(60, 55, &[(0, 44)]);
        w.answers.insert(("disk0".into(), TEMPERATURE), Ok(hot));
    });
    settle(&mut r, Duration::from_secs(200), Some(&work));
    let s = settle(&mut r, Duration::from_secs(201), Some(&still));
    assert_eq!(count(0), 2);
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Drive 0"), "Temperature: 44 °C");
}

/// Asking a volume Windows hasn't opened for its label would open it, which may write to it.
#[test]
fn a_volume_windows_has_not_opened_stays_that_way() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("efi", &[], &[(0, 1 << 20, 100 << 20)]);
    f.with(|w| {
        w.volumes[0].device.mounted = false;
        w.elevated = true;
    });
    let p = page(&f);
    has(
        &section(&p, "EFI system on drive 0"),
        "Size: not opened by Windows, so left alone",
    );
    for never in ["info", "space", "dirty"] {
        assert_eq!(f.count(never), 0, "{:?}", f.asked());
    }
}

/// A drive that never answers says so after a while, is asked once, and holds nothing back.
#[test]
fn a_drive_that_hangs_holds_nothing_back() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    let hung = ("disk1".to_string(), Ask::Geometry);
    f.with(|w| w.hangs = Some(hung.clone()));
    let mut r = Reader::new(f.clone(), Distrust::default());
    let mut last = r.sample(Duration::ZERO, None);
    for t in 1..=12 {
        last = r.sample(Duration::from_secs(t), None);
    }
    let t = text(&storage_page::page(Got::Read(&last)));
    has(&t, "Drive 0: ACME NV1 1TB");
    has(&t, "Windows' name 1: didn't answer in time");
    assert_eq!(f.count("Geometry disk1"), 1);
    // It answers after all: that answer counts, and nothing more is asked.
    let asked = f.count("");
    f.with(|w| w.hangs = None);
    let s = settle(&mut r, Duration::from_secs(13), None);
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Drive 1"), "Capacity: 1000 GB");
    has(
        &section(&p, "Drive 1"),
        "Health: not asked again: the drive failed to answer before",
    );
    let later = f.asked().split_off(asked);
    assert!(later.iter().all(|a| !a.ends_with("disk1")), "{later:?}");
}

#[test]
fn a_reader_that_fails_says_so() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.with(|w| w.panics = Some("disk0".into()));
    has(
        &section(&page(&f), "Drive"),
        "Capacity: couldn't be read (the log says why)",
    );
}

#[test]
fn an_older_windows_names_the_one_it_needs() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.drive(1, nvme(500 * GB));
    f.with(|w| w.build = 7601);
    let p = page(&f);
    let d = section(&p, "Drive 0");
    has(&d, "Rotation: needs Windows 10 or later");
    has(&d, "Temperature: needs Windows 10 or later");
    has(&d, "Health: Good");
    has(&section(&p, "Drive 1"), "Health: needs Windows 10 or later");
    for never in ["Protocol", &format!("{TEMPERATURE:?}")] {
        assert_eq!(f.count(never), 0, "{never}");
    }
    // SMART knows it even there, once.
    f.with(|w| {
        w.answers.insert(
            ("disk0".into(), Ask::Forecast),
            Ok(smart_bytes(0, &[(194, 64, 50, 0x0020_0010_0024)])),
        );
    });
    has(
        &section(&page(&f), "Drive 0"),
        "Temperature: 36 °C when this page opened",
    );
}

#[test]
fn health_names_what_is_wrong() {
    let health = |a: Ask, b: Vec<u8>, drive: Vec<(Ask, Vec<u8>)>| {
        let f = Fake::new();
        f.drive(0, drive);
        f.with(|w| {
            w.answers.insert(("disk0".into(), a), Ok(b));
        });
        section(&page(&f), "Drive 0")
    };
    let log = |w, used| protocol_bytes(&nvme_health_bytes(w, used));
    has(
        &health(NVME_HEALTH, log(9, 3), nvme(GB)),
        "Health: Failing: its spare blocks are running out, it turned read-only to protect its data. Back up its files now",
    );
    has(
        &health(NVME_HEALTH, log(2, 104), nvme(GB)),
        "Health: Watch it: its temperature is outside its limits, it is past its rated life",
    );
    let smart = |fails, raw| smart_bytes(fails, &[(5, 90, 90, raw), (197, 100, 100, 0)]);
    has(
        &health(Ask::Forecast, smart(1, 0), spinner(GB)),
        "Health: Failing: it expects to break down soon. Back up its files now",
    );
    has(
        &health(Ask::Forecast, smart(0, 1234), spinner(GB)),
        "Health: Watch it: 1,234 sectors replaced",
    );
    // A drive that answers nonsense isn't called good.
    let t = health(NVME_HEALTH, vec![0; 560], nvme(GB));
    has(&t, "Health: the drive's answer makes no sense");
}

#[test]
fn an_administrator_sees_bitlocker_and_the_dirty_mark() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        w.elevated = true;
        w.volumes[0].dirty = true;
        let e = [
            ("DriveLetter", Wmi::Text("C:".into())),
            ("ProtectionStatus", Wmi::Int(1)),
            ("ConversionStatus", Wmi::Int(1)),
        ];
        w.wmi.insert(
            "Win32_EncryptableVolume",
            vec![e.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()],
        );
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    // The mark is kept between its readings, which are far apart.
    let s = settle(&mut r, Duration::from_secs(1), None);
    let v = section(&storage_page::page(Got::Read(&s)), "Volume C:");
    has(&v, "BitLocker: on, fully encrypted");
    has(
        &v,
        "Needs a check: yes: Windows checks it at the next start",
    );
    assert_eq!((f.count("dirty"), f.count("wmi")), (1, 1));
}

/// Every number cell has its number, so tables sort by value ("2 MB" before "10 KB" never).
#[test]
fn every_number_cell_has_its_key() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    let mut tables = 0;
    for s in page(&f).sections {
        for t in s.items.iter().filter_map(|i| match i {
            Item::Table(t) => Some(t),
            _ => None,
        }) {
            tables += 1;
            for r in 0..t.rows.len() {
                for (c, col) in t.columns.iter().enumerate().filter(|(_, c)| c.right) {
                    let number = t.missing(r, c).is_none();
                    assert_eq!(
                        t.sort_key(r, c).is_some(),
                        number,
                        "{}: {:?}",
                        col.title,
                        t.rows[r][c]
                    );
                }
            }
        }
    }
    assert_eq!(tables, 3);
}

/// Whatever the drives answer, the page is built.
#[test]
fn hostile_answers_never_break_the_page() {
    let mut rng = Rng(0x5EED_57A6);
    for round in 0..150 {
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.drive(1, spinner(1000 * GB));
        f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
        f.with(|w| {
            w.elevated = round % 2 == 0;
            w.volumes[0].space = Some(Space {
                total: rng.next(),
                free: rng.next(),
                cluster: Some(rng.next() as u32),
            });
            for b in w.answers.values_mut().flatten() {
                for _ in 0..6 {
                    let at = rng.below(b.len());
                    b[at] = [0, 0x7F, 0x80, 0xFF][rng.below(4)];
                }
                if rng.below(4) == 0 {
                    b.truncate(rng.below(b.len()));
                }
            }
        });
        let work = [Activity {
            disk: 0,
            read: f64::INFINITY,
            written: f64::NAN,
            busy: Some(f64::NAN),
            queue: Some(-1.0),
        }];
        let s = settle(
            &mut Reader::new(f, Distrust::default()),
            Duration::ZERO,
            Some(&work),
        );
        let p = storage_page::page(Got::Read(&s));
        let _ = (text(&p), copy::masked(&p));
    }
}
