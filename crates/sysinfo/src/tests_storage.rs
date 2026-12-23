//! The Storage page against a made-up PC: what it asks, what it leaves alone, what it shows, and
//! what a copy hides.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::copy::{self, HIDDEN};
use crate::model::{Item, Page};
use crate::os::{Encryption, WmiError};
use crate::storage::*;
use crate::storage_guard::LOOK;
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
    /// Its device answers with this error.
    device_error: Option<u32>,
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
    /// What the counters say.
    work: Option<Vec<Activity>>,
    /// Every question, as "what path".
    asked: Vec<String>,
    /// Questions take a while, and one sent to a drive that has another out is written down.
    slow: bool,
    out: Vec<(u32, String)>,
    together: Vec<String>,
    /// How often the drives were listed; while `list_hangs`, that never comes back.
    listed: usize,
    list_hangs: bool,
    /// What a list says that hung: what was there when it was asked for, not when it came.
    list_is_old: bool,
    /// How long a list takes.
    list_takes: Duration,
    /// Why Windows' service for BitLocker can't be connected to.
    connect_error: Option<WmiError>,
    /// While this holds the counters don't come back.
    counters_hang: bool,
    /// Windows' answer about BitLocker, and whether it doesn't come back.
    bitlocker: Result<Vec<Encryption>, WmiError>,
    bitlocker_hangs: bool,
    log: Vec<String>,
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
            work: None,
            asked: Vec::new(),
            slow: false,
            out: Vec::new(),
            together: Vec::new(),
            listed: 0,
            list_hangs: false,
            list_is_old: false,
            list_takes: Duration::ZERO,
            connect_error: None,
            counters_hang: false,
            bitlocker: Ok(Vec::new()),
            bitlocker_hangs: false,
            log: Vec::new(),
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
                ancestors: [r"PCI\VEN_0000\1", r"ACPI\PNP0A08\0", r"HTREE\ROOT\0"]
                    .map(String::from)
                    .into(),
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
                device_error: None,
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

    /// How often the drives were listed.
    fn lists(&self) -> usize {
        self.0.lock().unwrap().listed
    }

    fn asked(&self) -> Vec<String> {
        self.0.lock().unwrap().asked.clone()
    }

    /// What was sent to drive `n`; whether it is awake is the power manager's to say.
    fn sent(&self, n: u32) -> Vec<String> {
        let mut all = self.asked();
        all.retain(|a| a.ends_with(&format!(" disk{n}")) && !a.starts_with("awake"));
        all
    }

    fn count(&self, what: &str) -> usize {
        self.asked().iter().filter(|a| a.starts_with(what)).count()
    }

    /// Writes a question down. When they are slow it is out for a while, on its drives.
    fn note(&self, what: String) {
        let mut w = self.0.lock().unwrap();
        w.asked.push(what.clone());
        if !w.slow {
            return;
        }
        let on: Vec<u32> = match what.rsplit_once("disk") {
            Some((_, n)) => vec![n.parse().unwrap()],
            None => {
                let id = what.split(' ').next_back().unwrap().trim_end_matches('\\');
                let b = &w.answers[&(id.to_string(), Ask::Extents)];
                let e = crate::storage_decode::extents(b.as_ref().unwrap()).unwrap();
                e.iter().map(|x| x.disk).collect()
            }
        };
        if let Some((_, other)) = w.out.iter().find(|(n, _)| on.contains(n)) {
            let both = format!("{what} beside {other}");
            w.together.push(both);
        }
        w.out.extend(on.iter().map(|&n| (n, what.clone())));
        drop(w);
        std::thread::sleep(Duration::from_millis(3));
        self.0.lock().unwrap().out.retain(|(_, o)| *o != what);
    }

    fn encryption(&self) -> Result<Vec<Encryption>, WmiError> {
        let mut w = self.0.lock().unwrap();
        w.asked.push("bitlocker".into());
        if let Some((_, other)) = w.out.first() {
            let both = format!("bitlocker beside {other}");
            w.together.push(both);
        }
        drop(w);
        while self.0.lock().unwrap().bitlocker_hangs {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.0.lock().unwrap().bitlocker.clone()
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
        let (then, takes) = {
            let mut w = self.0.lock().unwrap();
            w.listed += 1;
            (w.disks.clone(), w.list_takes)
        };
        std::thread::sleep(takes);
        while self.0.lock().unwrap().list_hangs {
            std::thread::sleep(Duration::from_millis(5));
        }
        let w = self.0.lock().unwrap();
        if w.list_is_old { then } else { w.disks.clone() }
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
        self.note(format!("awake {path}"));
        Some(!self.0.lock().unwrap().asleep.contains(path))
    }
    fn volumes(&self) -> Option<Vec<String>> {
        let w = self.0.lock().unwrap();
        Some(w.volumes.iter().map(|v| v.id.clone()).collect())
    }
    fn volume_device(&self, volume: &str) -> Result<VolumeDevice, u32> {
        self.note(format!("device {volume}"));
        self.vol(volume, |v| v.device_error.map_or(Ok(v.device), Err))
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
    fn bitlocker(&self, asking: Asking) -> Result<Answered, Why> {
        let error = self.0.lock().unwrap().connect_error;
        match error {
            Some(e) => Ok(Err(e)),
            None => asking(&|| self.encryption()),
        }
    }
    fn windows_root(&self) -> Option<String> {
        Some(r"C:\".into())
    }
    fn activity(&self) -> Option<Vec<Activity>> {
        let mut w = self.0.lock().unwrap();
        w.asked.push("counters".into());
        if let Some((_, other)) = w.out.first() {
            let both = format!("counters beside {other}");
            w.together.push(both);
        }
        drop(w);
        while self.0.lock().unwrap().counters_hang {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.0.lock().unwrap().work.clone()
    }
    fn log(&self, line: &str) {
        self.with(|w| w.log.push(line.into()));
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

/// How long a test waits for what has to come: only a hang takes this long, however busy the
/// machine is.
const HANG: Duration = Duration::from_secs(60);

/// Waits for what other threads do.
#[track_caller]
fn until(what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + HANG;
    while !ok() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Samples at `now` until `ok`: for a question that hangs, so that not every answer comes.
#[track_caller]
fn sample_until(
    r: &mut Reader<Fake>,
    now: Duration,
    what: &str,
    ok: impl Fn(&Snapshot) -> bool,
) -> Snapshot {
    let end = Instant::now() + HANG;
    loop {
        let s = r.sample(now, Depth::Page);
        if ok(&s) {
            return s;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
    }
}

/// Samples at `now` until every answer came.
fn settle(r: &mut Reader<Fake>, now: Duration, a: Option<&[Activity]>) -> Snapshot {
    let end = Instant::now() + HANG;
    r.probe.with(|w| w.work = a.map(<[_]>::to_vec));
    loop {
        let s = r.sample(now, Depth::Page);
        if !r.waiting(Depth::Page) {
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
        }
        // The tenth question is its temperature, which its health log gave already.
        if answered < 10 {
            assert_eq!(f.sent(0).len(), answered + 1, "asked on after it was gone");
            has(&section(&p, "Volume X:"), "Size: not asked: a drive failed");
        } else {
            has(&section(&p, "Volume X:"), "Size: the drive was unplugged");
        }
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
    // Which drive a volume is on is the volume manager's to say, once.
    assert_eq!(
        f.sent(0),
        [format!("{DEVICE:?} disk0"), "Number disk0".to_string()]
    );
    let z = r"\\?\Volume{z}";
    assert_eq!(
        to_volumes(&f),
        [format!(r"device {z}\"), format!("Extents {z}")]
    );

    f.with(|w| w.asleep.clear());
    let s = settle(&mut r, Duration::from_secs(30), None);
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
    assert!(
        f.sent(0).iter().all(|a| a == "Number disk0"),
        "{:?}",
        f.sent(0)
    );
    assert_eq!(to_volumes(&f), [""; 0]);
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
        let asked = f.sent(0);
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
            let distrust = Distrust::default();
            let mut r = Reader::new(f.clone(), distrust.clone());
            settle(&mut r, Duration::ZERO, None);
            let asked = f.sent(0);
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
            assert_eq!(f.count("space"), volumes, "{code}: its volume was asked");
            let mut again = Reader::new(f.clone(), distrust);
            let s = settle(&mut again, Duration::ZERO, None);
            assert_eq!(f.sent(0), asked, "{code} at {at:?}");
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
    let page_of = |s: &Snapshot| text(&storage_page::page(Got::Read(s)));
    let mut last = sample_until(&mut r, Duration::ZERO, "drive 0", |s| {
        page_of(s).contains("Drive 0: ACME NV1 1TB") && f.count("Geometry disk1") == 1
    });
    for t in 1..=12 {
        last = r.sample(Duration::from_secs(t), Depth::Page);
    }
    let t = page_of(&last);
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
    f.with(|w| w.build = 9600);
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
fn an_administrator_sees_the_dirty_mark() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        w.elevated = true;
        w.volumes[0].dirty = true;
    });
    let v = section(&page(&f), "Volume C:");
    has(
        &v,
        "Needs a check: yes: Windows checks it at the next start",
    );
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

/// The questions a volume got, of any kind.
fn to_volumes(f: &Fake) -> Vec<String> {
    let mut all = f.asked();
    all.retain(|a| a.contains(r"\\?\Volume"));
    all
}

/// H1. A drive that fails its first question has no number, so nobody knows which volumes are on
/// it: none whose drive isn't known is asked.
#[test]
fn a_volume_of_a_failed_drive_without_a_number_is_not_asked() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        w.answers.insert(("disk0".into(), DEVICE), Err(1117));
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in [0, 31, 62, 93, 124] {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(to_volumes(&f), [""; 0]);
}

/// H1. A drive that failed on an earlier visit: its volumes stay unasked on the next one, while
/// another drive's volume, known from before, is read.
#[test]
fn the_volumes_of_a_failed_drive_are_left_alone_on_the_next_visit() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.volume("d", &[r"D:\"], &[(1, 1 << 20, GB)]);
    let distrust = Distrust::default();
    let mut r = Reader::new(f.clone(), distrust.clone());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.answers.insert(("disk0".into(), TEMPERATURE), Err(121));
    });
    settle(&mut r, Duration::from_secs(6), None);
    drop(r);
    f.with(|w| w.asked.clear());
    let mut r = Reader::new(f.clone(), distrust);
    let mut s = settle(&mut r, Duration::ZERO, None);
    for t in [31, 62, 93, 124] {
        s = settle(&mut r, Duration::from_secs(t), None);
    }
    let asked = to_volumes(&f);
    assert!(asked.iter().all(|a| !a.contains("{c}")), "{asked:?}");
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Volume C:"), "Size: not asked again");
    has(&section(&p, "Volume D:"), "Used: 512 MB");
}

/// H1. A first read that hangs: no volume is asked before every drive has answered.
#[test]
fn no_volume_is_asked_before_the_drives_answer() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| w.hangs = Some(("disk0".into(), Ask::Layout)));
    let mut r = Reader::new(f.clone(), Distrust::default());
    sample_until(&mut r, Duration::ZERO, "the question that hangs", |_| {
        f.count("Layout disk0") == 1
    });
    for t in 1..12 {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    f.with(|w| w.hangs = None);
    assert_eq!(to_volumes(&f), [""; 0]);
}

/// H2. A question that never comes back is remembered after its page closed: later visits ask
/// that drive nothing, and leave no more threads behind.
#[test]
fn a_question_still_out_is_remembered_by_the_next_visit() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.with(|w| w.hangs = Some(("disk1".into(), Ask::Geometry)));
    let distrust = Distrust::default();
    for _ in 0..5 {
        let mut r = Reader::new(f.clone(), distrust.clone());
        sample_until(&mut r, Duration::ZERO, "the question that hangs", |s| {
            s.drives.is_ok() && f.count("Geometry disk1") == 1
        });
        r.sample(Duration::from_secs(1), Depth::Page);
    }
    let to = |d: &str| {
        f.asked()
            .iter()
            .filter(|a| a.ends_with(d))
            .cloned()
            .collect::<Vec<_>>()
    };
    let asked = to("disk1");
    f.with(|w| w.hangs = None);
    let first = |a: &&String| a.starts_with(&format!("{DEVICE:?}"));
    assert_eq!(asked.iter().filter(first).count(), 1, "{asked:?}");
    assert_eq!(asked.last(), Some(&"Geometry disk1".to_string()));
}

/// M1. One question at a time for each drive and the volumes on it.
#[test]
fn a_drive_and_its_volumes_are_asked_one_at_a_time() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.volume("d", &[r"D:\"], &[(0, 200 << 20, GB)]);
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    f.volume("s", &[r"S:\"], &[(0, 9 * GB, GB), (1, 9 * GB, GB)]);
    f.with(|w| w.slow = true);
    let mut r = Reader::new(f.clone(), Distrust::default());
    // A volume on both drives makes the second drive's own wait for the next sample.
    for t in [0, 5, 31, 32, 62, 63] {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert!(f.count("space") >= 12);
    let w = f.0.lock().unwrap();
    assert_eq!(w.together, [""; 0], "asked while another question was out");
}

/// M2. "Not ready" and "no media" are answers from a drive whose card or disk comes out. From
/// any other they are failures.
#[test]
fn not_ready_is_an_answer_only_from_a_removable_drive() {
    for code in [21, 1112] {
        for removable in [false, true] {
            let f = Fake::new();
            let mut a = nvme(500 * GB);
            a[0].1 = descriptor_bytes(17, removable, ["", "ACME", "1", "S"]);
            f.drive(0, a);
            f.with(|w| {
                w.answers.insert(("disk0".into(), Ask::Media), Ok(vec![]));
                w.answers.insert(("disk0".into(), Ask::Layout), Err(code));
            });
            page(&f);
            let went_on = f.count(&format!("{ALIGNMENT:?} disk0")) == 1;
            assert_eq!(went_on, removable, "{code}");
        }
        // The same of a volume.
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
        f.with(|w| {
            w.volumes[0].info = None;
            w.volumes[0].info_error = code;
        });
        let mut r = Reader::new(f.clone(), Distrust::default());
        settle(&mut r, Duration::ZERO, None);
        let asked = f.asked().len();
        settle(&mut r, Duration::from_secs(31), None);
        assert_eq!(f.asked().len(), asked, "{code}: asked on");
    }
}

/// M4. Windows may give a drive another number while the page is open (a USB one that reset):
/// its number is asked every 30 s, and the drive is read again when it changed.
#[test]
fn a_drive_whose_number_changed_is_read_again() {
    let f = Fake::new();
    f.drive(3, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(3, 101 << 20, GB)]);
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.answers
            .insert(("disk3".into(), Ask::Number), Ok(number_bytes(5)));
        let c = r"\\?\Volume{c}".to_string();
        w.answers
            .insert((c, Ask::Extents), Ok(extents_bytes(&[(5, 101 << 20, GB)])));
    });
    let s = settle(&mut r, Duration::from_secs(30), None);
    assert_eq!(f.count("Geometry"), 2);
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Drive 5"), "Capacity: 500 GB");
    let s = settle(&mut r, Duration::from_secs(31), None);
    has(
        &section(&storage_page::page(Got::Read(&s)), "Volume C:"),
        "On: drive 5",
    );
}

/// "The buffer is too small" and "there is more" are answers: the drive is fine.
#[test]
fn an_answer_that_is_too_long_is_an_answer() {
    for code in [122, 234] {
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.with(|w| {
            w.answers.insert(("disk0".into(), Ask::Layout), Err(code));
        });
        let d = section(&page(&f), "Drive 0");
        has(&d, "Partitions: the answer is longer than this page reads");
        has(&d, "Temperature: 41 °C");
    }
}

/// Labels and free space every 30 s.
#[test]
fn a_volume_is_read_every_thirty_seconds() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in 0..90 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!((f.count("info"), f.count("space")), (3, 3));
}

/// The second lock. Windows' "inside this PC" and the bus are the drive's own word and a guess;
/// the device tree has to agree: straight on a PCI controller, and nothing on the way up is USB
/// or FireWire. A tree that couldn't be read to its top doesn't agree.
#[test]
fn the_device_tree_must_say_internal_too() {
    let root = [r"ACPI\PNP0A08\0", r"HTREE\ROOT\0"];
    let pci = r"PCI\VEN_0000&DEV_1\1";
    let trees: [(&[&str], bool); 9] = [
        (&[pci, root[0], root[1]], true),
        (
            &[r"pci\ven_0000\1", r"PCI\BRIDGE\1", root[0], root[1]],
            true,
        ),
        (&[], false),
        (&[pci], false),
        (&[root[0], root[1]], false),
        (&[r"USB\VID_0BC2\1", pci, root[0], root[1]], false),
        (&[r"USBSTOR\DISK\1", pci, root[0], root[1]], false),
        (&[pci, r"usb\vid_1\1", root[0], root[1]], false),
        (&[pci, r"1394\DISK\1", root[0], root[1]], false),
    ];
    for (tree, asked) in trees {
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.with(|w| {
            let d = &mut w.disks.as_mut().unwrap()[0];
            d.ancestors = tree.iter().map(|s| s.to_string()).collect();
        });
        page(&f);
        let n = f.count(&format!("{NVME_HEALTH:?}"));
        assert_eq!(n, usize::from(asked), "{tree:?}");
    }
}

/// H2. An answer that took longer than the limit is a failure, also when the page that asked is
/// long closed; one that comes in time lets the next visit ask again.
#[test]
fn a_late_answer_to_a_closed_page_is_a_failure() {
    for (limit, failed) in [(Duration::from_millis(1), true), (LIMIT, false)] {
        let f = Fake::new();
        f.drive(1, spinner(1000 * GB));
        f.with(|w| w.hangs = Some(("disk1".into(), Ask::Geometry)));
        let distrust = Distrust::with_limit(limit);
        if failed {
            // With so short a limit the list itself would count: only the drive is the matter.
            let out = distrust.take(vec!["disk1".into()], 0).unwrap();
            std::thread::sleep(limit * 5);
            assert!(distrust.failed("disk1"), "while it is still out");
            drop(out);
            assert!(distrust.failed("disk1"), "and once it is back");
            continue;
        }
        let mut r = Reader::new(f.clone(), distrust.clone());
        sample_until(&mut r, Duration::ZERO, "the question that hangs", |_| {
            f.count("Geometry disk1") == 1
        });
        drop(r);
        let mut r = Reader::new(f.clone(), distrust);
        sample_until(
            &mut r,
            Duration::ZERO,
            "the drive that owes an answer",
            |s| {
                text(&storage_page::page(Got::Read(s)))
                    .contains("not asked: the drive still owes an earlier answer")
            },
        );
        f.with(|w| w.hangs = None);
        // The old page's thread goes on to the end of its read.
        until("the end of its read", || {
            f.count(&format!("{TEMPERATURE:?}")) > 0
        });
        let end = Instant::now() + HANG;
        let mut n = 0;
        let s = loop {
            let s = settle(&mut r, Duration::from_secs(n), None);
            if s.drives.as_ref().unwrap()[0].facts.size.is_ok() {
                break s;
            }
            n += 1;
            assert!(Instant::now() < end);
        };
        has(
            &section(&storage_page::page(Got::Read(&s)), "Drive 1"),
            "Capacity: 1000 GB",
        );
    }
}

/// M3. The counters ask every drive, so they stop once any drive failed.
#[test]
fn the_counters_stop_once_a_drive_failed() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    let work = [0, 1].map(|disk| Activity {
        disk,
        read: 1024.0,
        ..Activity::default()
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in 0..4 {
        settle(&mut r, Duration::from_secs(t), Some(&work));
    }
    assert_eq!(f.count("counters"), 4);
    f.with(|w| {
        w.answers.insert(("disk0".into(), TEMPERATURE), Err(1117));
    });
    let mut s = settle(&mut r, Duration::from_secs(5), Some(&work));
    let n = f.count("counters");
    for t in 6..12 {
        s = settle(&mut r, Duration::from_secs(t), Some(&work));
    }
    assert_eq!(f.count("counters"), n);
    has(
        &section(&storage_page::page(Got::Read(&s)), "Drive 1"),
        "Reading: not measured any more: a drive failed to answer",
    );
    // Nor are they started where one had failed before, or still owes an answer.
    let distrust = Distrust::default();
    let _out = distrust.take(vec!["disk1".into()], 0);
    let mut r = Reader::new(f.clone(), distrust);
    settle(&mut r, Duration::ZERO, Some(&work));
    assert_eq!(f.count("counters"), n);
}

/// H3. The Summary page's letters come from the same reader: of a drive only what it is, its
/// number and whether it is awake; the volumes every 30 s; none of a sleeping or failed drive.
#[test]
fn the_letters_ask_little_and_leave_the_same_drives_alone() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.drive(2, spinner(1000 * GB));
    f.volume("c", &[r"C:\", r"D:\Folder\"], &[(0, 101 << 20, GB)]);
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    f.volume("g", &[r"G:\"], &[(2, 1 << 20, GB)]);
    f.volume("none", &[], &[(0, 9 * GB, GB)]);
    f.with(|w| {
        w.asleep.insert("disk1".into());
        w.volumes[2].device.removable = true;
    });
    let distrust = Distrust::default();
    let mut r = Reader::new(f.clone(), distrust.clone());
    let got = letters(&mut r, 0);
    let short: Vec<_> = got.iter().map(|v| (v.letter.as_str(), v.kind)).collect();
    use crate::live::DriveKind;
    assert_eq!(
        short,
        [
            ("C:", DriveKind::Fixed),
            ("E:", DriveKind::Fixed),
            ("G:", DriveKind::Removable)
        ]
    );
    assert_eq!(got[1].missing, Some(Why::Asleep));
    assert_eq!((got[0].total, got[0].free), (GB, GB / 2));
    assert_eq!(got[0].label, "LABEL-c");
    for t in 1..60 {
        letters(&mut r, t);
    }
    for n in 0..3 {
        let first = format!("{DEVICE:?} disk{n}");
        let sent = f.sent(n);
        assert_eq!(sent[0], first);
        assert!(sent[1..].iter().all(|a| *a == format!("Number disk{n}")));
    }
    assert_eq!(f.count("counters"), 0);
    assert_eq!(f.count(r"space \\?\Volume{c}"), 2);
    assert_eq!(f.count(r"space \\?\Volume{e}"), 0, "asked while asleep");
    // A drive the Storage page saw fail: the Summary leaves it alone too.
    distrust.add(&["disk2".into()]);
    f.with(|w| w.asked.clear());
    let after = letters(&mut r, 120);
    let why: Vec<_> = after.iter().map(|v| v.missing).collect();
    assert_eq!(why, [None, Some(Why::Asleep), Some(Why::Distrusted)]);
    assert_eq!(f.sent(2), [""; 0]);
    assert_eq!(f.count(r"space \\?\Volume{g}"), 0);
    // Its deeper facts are read once the Storage page opens, by the same reader.
    let s = settle(&mut r, Duration::from_secs(121), None);
    let d = section(&storage_page::page(Got::Read(&s)), "Drive 0");
    has(&d, "Temperature: 41 °C");
}

/// A volume that is on no drive (a RAM disk) is read, but not once a drive failed: what is
/// under it isn't known.
#[test]
fn a_volume_on_no_drive_is_read_while_all_is_well() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("ram", &[r"R:\"], &[(9, 0, GB)]);
    f.with(|w| {
        let id = r"\\?\Volume{ram}".to_string();
        w.answers.insert((id, Ask::Extents), Err(1));
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    let s = settle(&mut r, Duration::ZERO, None);
    has(
        &section(&storage_page::page(Got::Read(&s)), "Volume R:"),
        "Used: 512 MB",
    );
    f.with(|w| {
        w.answers.insert(("disk0".into(), TEMPERATURE), Err(1117));
    });
    settle(&mut r, Duration::from_secs(5), None);
    let n = to_volumes(&f).len();
    let s = settle(&mut r, Duration::from_secs(40), None);
    assert_eq!(to_volumes(&f).len(), n);
    has(
        &section(&storage_page::page(Got::Read(&s)), "Volume R:"),
        "Used: not asked: a drive failed to answer, and this may be on it",
    );
}

/// H1. A drive that failed and then left the list (a USB one that reset) may still have its
/// volumes listed: one whose drive isn't known isn't asked.
#[test]
fn a_failed_drive_that_left_the_list_still_counts() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    let distrust = Distrust::default();
    distrust.add(&["a drive that was here".into()]);
    let mut r = Reader::new(f.clone(), distrust);
    let s = settle(&mut r, Duration::ZERO, None);
    assert_eq!(to_volumes(&f), [""; 0]);
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Volume C:"), "Size: not asked: a drive failed");
    // The drive itself is fine.
    has(&section(&p, "Drive 0"), "Temperature: 41 °C");
}

/// M1. A question to a volume on two drives is out to both: neither is asked another, and when
/// it never comes back both have failed.
#[test]
fn a_volume_over_two_drives_holds_both() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    f.volume("s", &[r"S:\"], &[(0, 9 * GB, GB), (1, 9 * GB, GB)]);
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.asked.clear();
        w.hangs = Some((r"\\?\Volume{s}".into(), Ask::Extents));
    });
    for t in 31..45 {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    f.with(|w| w.hangs = None);
    settle(&mut r, Duration::from_secs(80), None);
    assert_eq!(f.sent(1), [""; 0]);
    let to_e = |a: &String| a.contains("{e}");
    assert!(!to_volumes(&f).iter().any(to_e), "{:?}", f.asked());
}

/// Samples for the Summary page until every answer came.
fn letters(r: &mut Reader<Fake>, t: u64) -> Vec<crate::live::Volume> {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let s = r.sample(Duration::from_secs(t), Depth::Letters);
        if !r.waiting(Depth::Letters) {
            return s.letters();
        }
        assert!(Instant::now() < end, "answers never came");
    }
}

/// N1. A drive that comes back under another path (a USB one that reset) brings its volumes
/// along: they are looked for again, and read. Those of a drive that failed aren't.
#[test]
fn a_volume_whose_drive_came_back_under_another_path_is_read_again() {
    for (failed, gap) in [(false, false), (false, true), (true, false), (true, true)] {
        let f = Fake::new();
        // A hard disk that did nothing: no question to it is due when the drives are listed again.
        // One that is out then leaves the volume for the list after.
        f.drive(0, spinner(500 * GB));
        f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
        let distrust = Distrust::default();
        let mut r = Reader::new(f.clone(), distrust.clone());
        settle(&mut r, Duration::ZERO, None);
        if failed {
            distrust.add(&["disk0".into()]);
        }
        f.with(|w| {
            w.disks = Some(Vec::new());
            w.asked.clear();
        });
        if gap {
            // Listed in between, with the volume still there.
            settle(&mut r, Duration::from_secs(5), None);
        }
        f.drive(7, spinner(500 * GB));
        f.with(|w| {
            let c = r"\\?\Volume{c}".to_string();
            let now_on = extents_bytes(&[(7, 101 << 20, GB)]);
            w.answers.insert((c, Ask::Extents), Ok(now_on));
        });
        // With the first list that has the new drive: the next one would come at 15 s.
        let lists = f.0.lock().unwrap().listed;
        settle(&mut r, Duration::from_secs(10), None);
        let s = settle(&mut r, Duration::from_secs(11), None);
        assert_eq!(f.0.lock().unwrap().listed, lists + 1);
        let v = section(&storage_page::page(Got::Read(&s)), "Volume C:");
        if failed {
            has(&v, "Size: not asked again: the drive failed");
            assert_eq!(f.count("space"), 0);
        } else {
            has(&v, "On: drive 7");
            has(&v, "Used: 512 MB");
        }
    }
}

/// N1. A question to a volume of the drive that went away is still out: its place is kept, so
/// that no second one is sent to it.
#[test]
fn a_volume_still_being_asked_is_not_looked_for_again() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    let c = r"\\?\Volume{c}".to_string();
    let extents = f.count("Extents");
    f.with(|w| w.hangs = Some((c, Ask::Extents)));
    sample_until(&mut r, Duration::from_secs(30), "the question", |_| {
        f.count("Extents") > extents
    });
    let asked = to_volumes(&f).len();
    f.with(|w| w.disks = Some(Vec::new()));
    f.drive(7, nvme(500 * GB));
    for t in [35, 36, 40, 41] {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    assert_eq!(to_volumes(&f).len(), asked, "{:?}", to_volumes(&f));
    f.with(|w| w.hangs = None);
}

/// Drive 0 with C: and drive 1 with E:, all read; then drive 1 is unplugged, and E:, still
/// listed, answers `code`: to the first question, or (`late`) to the one for its drives.
fn unplugged(distrust: &Distrust, code: u32, late: bool) -> (Fake, Reader<Fake>) {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    let mut r = Reader::new(f.clone(), distrust.clone());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.disks.as_mut().unwrap().retain(|d| d.path != "disk1");
        w.asked.clear();
        if late {
            let e = r"\\?\Volume{e}".to_string();
            w.answers.insert((e, Ask::Extents), Err(code));
        } else {
            let e = w.volumes.iter_mut().find(|v| v.id.contains("{e}"));
            e.unwrap().device_error = Some(code);
        }
    });
    (f, r)
}

/// Drive 0 and C: are still read, at `t` and half a minute on, and so are the counters: every
/// time, or once a drive said that it is gone, only when a list just came.
#[track_caller]
fn the_rest_is_read(f: &Fake, r: &mut Reader<Fake>, t: u64, case: &str) {
    for t in [t, t + 1, t + 31] {
        let before = f.lists();
        f.with(|w| w.asked.clear());
        let s = settle(r, Duration::from_secs(t), Some(&[]));
        let p = storage_page::page(Got::Read(&s));
        let (d, c) = (section(&p, "Drive 0"), section(&p, "Volume C:"));
        assert!(d.contains("Temperature: 41 °C"), "{case}, {t} s:\n{d}");
        assert!(c.contains("Used: 512 MB"), "{case}, {t} s:\n{c}");
        let want = f.lists() > before || !r.distrust.any_gone();
        assert_eq!(f.count("counters") > 0, want, "{case}, {t} s: counters");
    }
    assert!(
        f.count(r"space \\?\Volume{c}") > 0,
        "{case}: C: not read again"
    );
}

/// What Windows may answer for a volume whose drive was just unplugged.
const UNPLUGGED: [u32; 7] = [433, 1167, 55, 1617, 21, 1117, 2];

/// P1. A drive is unplugged and its volume is still listed: the volume isn't asked anything, and
/// no other drive pays for it.
#[test]
fn an_unplugged_drive_silences_no_other() {
    for (code, late) in UNPLUGGED.into_iter().flat_map(|c| [(c, false), (c, true)]) {
        let case = format!("error {code}, late {late}");
        let distrust = Distrust::default();
        let (f, mut r) = unplugged(&distrust, code, late);
        the_rest_is_read(&f, &mut r, 5, &case);
        assert!(!distrust.any_failed(), "{case}");
        let to_e = |a: &String| a.contains("{e}");
        assert!(!f.asked().iter().any(to_e), "{case}: {:?}", f.asked());
        let s = settle(&mut r, Duration::from_secs(37), None);
        let e = section(&storage_page::page(Got::Read(&s)), "Volume E:");
        assert!(e.contains("Size: the drive was unplugged"), "{case}:\n{e}");
    }
}

/// P1. To a page opened anew every drive is new, so the volume is looked for again. "No such
/// device" is then an answer about that volume, not a failure of the drives still there.
#[test]
fn a_volume_that_is_gone_silences_no_drive_on_the_next_visit() {
    for (code, late) in [2, 433, 1167, 55, 1617]
        .into_iter()
        .flat_map(|c| [(c, false), (c, true)])
    {
        let case = format!("error {code}, late {late}");
        let distrust = Distrust::default();
        let (f, first) = unplugged(&distrust, code, late);
        drop(first);
        let mut r = Reader::new(f.clone(), distrust.clone());
        the_rest_is_read(&f, &mut r, 0, &case);
        assert!(!distrust.any_failed(), "{case}");
        let s = settle(&mut r, Duration::from_secs(32), None);
        let e = section(&storage_page::page(Got::Read(&s)), "Volume E:");
        assert!(e.contains("Size: the drive was unplugged"), "{case}:\n{e}");
    }
}

/// P1. The same for a volume that knows only its drive's number, and is gone when asked for it:
/// it isn't taken for one on no drive.
#[test]
fn a_volume_gone_before_its_number_is_on_no_known_drive() {
    let distrust = Distrust::default();
    let (f, first) = unplugged(&distrust, 1, true);
    drop(first);
    f.with(|w| {
        let e = r"\\?\Volume{e}".to_string();
        w.answers.insert((e, Ask::Number), Err(433));
    });
    let mut r = Reader::new(f.clone(), distrust.clone());
    the_rest_is_read(&f, &mut r, 0, "error 433 for its number");
    assert_eq!(distrust.drives_of(r"\\?\Volume{e}\"), None);
    assert_eq!(f.count(r"info \\?\Volume{e}"), 0);
}

/// P1. The drive comes back under another path while a question to its volume is out: the volume
/// is looked for again once that question is back.
#[test]
fn a_volume_asked_while_its_drive_came_back_is_read_later() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    let distrust = Distrust::default();
    let mut r = Reader::new(f.clone(), distrust.clone());
    settle(&mut r, Duration::ZERO, None);
    let c = r"\\?\Volume{c}".to_string();
    let extents = f.count("Extents");
    f.with(|w| w.hangs = Some((c.clone(), Ask::Extents)));
    sample_until(&mut r, Duration::from_secs(30), "the question", |_| {
        f.count("Extents") > extents
    });
    f.with(|w| w.disks = Some(Vec::new()));
    f.drive(7, nvme(500 * GB));
    f.with(|w| {
        let now_on = extents_bytes(&[(7, 101 << 20, GB)]);
        w.answers.insert((c, Ask::Extents), Ok(now_on));
    });
    sample_until(&mut r, Duration::from_secs(35), "the new list", |s| {
        let new = |d: &Drive| d.device.path == "disk7";
        s.drives.as_ref().is_ok_and(|d| d.iter().any(new))
    });
    f.with(|w| w.hangs = None);
    // Its thread answers in its own time.
    until("the question's answer", || !distrust.any_out());
    for t in [36, 42] {
        settle(&mut r, Duration::from_secs(t), None);
    }
    let s = settle(&mut r, Duration::from_secs(43), None);
    let v = section(&storage_page::page(Got::Read(&s)), "Volume C:");
    has(&v, "On: drive 7");
    has(&v, "Used: 512 MB");
}

/// Drive 0 with C: and drive 1 with E: and G:, all read; then drive 1 is asked just as it goes,
/// and answers `code`: itself (`to` is its number), or for E:. Windows still lists it then.
fn unplugged_while_asked(distrust: &Distrust, code: u32, to: Ask) -> (Fake, Reader<Fake>) {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    f.volume("g", &[r"G:\"], &[(1, 2 * GB, GB)]);
    let mut r = Reader::new(f.clone(), distrust.clone());
    settle(&mut r, Duration::ZERO, Some(&[]));
    f.with(|w| {
        let whom = if to == Ask::Number {
            "disk1"
        } else {
            r"\\?\Volume{e}"
        };
        w.answers.insert((whom.into(), to), Err(code));
    });
    settle(&mut r, Duration::from_secs(31), Some(&[]));
    assert!(distrust.any_failed(), "error {code} to {to:?}: no failure");
    f.with(|w| w.asked.clear());
    (f, r)
}

fn unlist(f: &Fake, path: &str) {
    f.with(|w| w.disks.as_mut().unwrap().retain(|d| d.path != path));
}

/// Another drive is plugged in, with F: on it.
fn plug_in_another(f: &Fake) {
    f.drive(2, nvme(500 * GB));
    f.volume("f", &[r"F:\"], &[(2, 101 << 20, GB)]);
}

fn volume_text(r: &mut Reader<Fake>, t: u64, volume: &str) -> String {
    let s = settle(r, Duration::from_secs(t), Some(&[]));
    section(&storage_page::page(Got::Read(&s)), volume)
}

/// What Windows answers for a device that isn't there any more.
const GONE: [u32; 4] = [55, 433, 1167, 1617];

/// What the page says of the volumes of a drive that was unplugged while it was asked.
const LEFT_ALONE: &str = "Size: not asked again until this program is restarted: \
                          its drive was unplugged while it was asked";

/// #170. A drive that answers "gone" and is then missing from the list was unplugged: the
/// counters go on, on the next visit too, and a drive plugged in later is read with its volume.
#[test]
fn a_drive_unplugged_while_it_is_asked_holds_no_other_back() {
    for (code, to) in GONE
        .into_iter()
        .flat_map(|c| [(c, Ask::Number), (c, Ask::Extents)])
    {
        let case = format!("error {code} to {to:?}");
        let distrust = Distrust::default();
        let (f, mut r) = unplugged_while_asked(&distrust, code, to);
        unlist(&f, "disk1");
        the_rest_is_read(&f, &mut r, 37, &case);
        for v in ["Volume E:", "Volume G:"] {
            let v = volume_text(&mut r, 69, v);
            assert!(v.contains(LEFT_ALONE), "{case}:\n{v}");
        }
        plug_in_another(&f);
        settle(&mut r, Duration::from_secs(80), Some(&[]));
        let v = volume_text(&mut r, 81, "Volume F:");
        assert!(v.contains("Used: 512 MB"), "{case}:\n{v}");
        let mut again = Reader::new(f.clone(), distrust.clone());
        the_rest_is_read(&f, &mut again, 0, &case);
        assert_eq!(to_drive_1(&f), [""; 0], "{case}");
    }
}

/// #170. One that answers "gone" but stays in the list has failed: nothing goes on that may ask
/// it, and what may be on it isn't read.
#[test]
fn a_drive_that_says_gone_and_is_still_listed_has_failed() {
    for code in GONE {
        let (f, mut r) = unplugged_while_asked(&Distrust::default(), code, Ask::Number);
        plug_in_another(&f);
        for t in [37, 43, 74, 200] {
            settle(&mut r, Duration::from_secs(t), Some(&[]));
        }
        assert_eq!(f.count("counters"), 0, "{code}");
        assert_eq!(f.sent(1), [""; 0], "{code}");
        has(
            &volume_text(&mut r, 201, "Volume F:"),
            "Size: not asked: a drive failed",
        );
        has(
            &volume_text(&mut r, 202, "Volume E:"),
            "Size: not asked again: the drive failed",
        );
    }
}

/// #170. When it comes back under the same path it is the drive that failed: not asked, and it
/// holds the others back again, until it is gone once more.
#[test]
fn an_unplugged_drive_that_comes_back_is_still_not_asked() {
    let (f, mut r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
    let all = f.disks();
    unlist(&f, "disk1");
    settle(&mut r, Duration::from_secs(37), Some(&[]));
    assert!(f.count("counters") > 0, "away");
    f.with(|w| {
        w.disks = all;
        w.answers
            .insert(("disk1".into(), Ask::Number), Ok(number_bytes(1)));
    });
    settle(&mut r, Duration::from_secs(43), Some(&[]));
    f.with(|w| w.asked.clear());
    for t in [44, 50, 90] {
        settle(&mut r, Duration::from_secs(t), Some(&[]));
    }
    assert_eq!(f.count("counters"), 0, "back");
    let to_it = |a: &String| a.contains("disk1") || a.contains("{e}") || a.contains("{g}");
    assert!(!f.asked().iter().any(to_it), "{:?}", f.asked());
    has(
        &volume_text(&mut r, 91, "Volume E:"),
        "Size: not asked again: the drive failed",
    );
    unlist(&f, "disk1");
    the_rest_is_read(&f, &mut r, 97, "gone once more");
}

/// #170. Plugged in at another place it is a new drive, which is read; the volumes it brings are
/// those of the drive that said it is gone, so they aren't, and the page says why.
#[test]
fn an_unplugged_drive_under_another_path_is_read_without_its_volumes() {
    for gap in [false, true] {
        let (f, mut r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
        unlist(&f, "disk1");
        if gap {
            settle(&mut r, Duration::from_secs(37), Some(&[]));
        }
        f.drive(7, spinner(1000 * GB));
        f.with(|w| {
            for (v, at) in [("e", 1 << 20), ("g", 2 * GB)] {
                let on = extents_bytes(&[(7, at, GB)]);
                w.answers
                    .insert((format!(r"\\?\Volume{{{v}}}"), Ask::Extents), Ok(on));
            }
        });
        settle(&mut r, Duration::from_secs(43), Some(&[]));
        for v in ["Volume E:", "Volume G:"] {
            has(&volume_text(&mut r, 44, v), LEFT_ALONE);
        }
        assert_eq!(to_drive_1(&f), [""; 0], "listed in between: {gap}");
        let s = settle(&mut r, Duration::from_secs(75), Some(&[]));
        let d = section(&storage_page::page(Got::Read(&s)), "Drive 7");
        has(&d, "Temperature: 36 °C");
        assert!(f.count("counters") > 0);
    }
}

/// #170. Only "gone" and then missing is an unplugged drive. Every other failure counts for as
/// long as the program runs, also when the drive leaves the list afterwards.
#[test]
fn any_other_failure_counts_when_the_drive_is_gone() {
    for code in [21, 23, 31, 121, 1117, 1460, 4242] {
        let distrust = Distrust::default();
        let (f, mut r) = unplugged_while_asked(&distrust, code, Ask::Number);
        unlist(&f, "disk1");
        for t in [37, 43, 80] {
            settle(&mut r, Duration::from_secs(t), Some(&[]));
        }
        assert_eq!(f.count("counters"), 0, "{code}");
        assert!(distrust.any_failed(), "{code}");
    }
    // "Gone", but only after the time limit; whichever of the two is written down first.
    for late_first in [true, false] {
        let distrust = Distrust::default();
        let disk1 = ["disk1".to_string()];
        distrust.listed(&disk1.clone().into(), &Default::default());
        if late_first {
            distrust.add(&disk1);
        }
        distrust.add_gone(&disk1);
        if !late_first {
            distrust.add(&disk1);
        }
        distrust.listed(&Default::default(), &Default::default());
        assert!(distrust.any_failed(), "late first: {late_first}");
    }
}

/// #170. "Gone" from a volume over two drives doesn't say which: the one still listed has
/// failed. One from a volume on no drive counts as before, since no list tells of it.
#[test]
fn gone_from_a_volume_that_no_one_missing_drive_explains_counts() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    f.volume("s", &[r"S:\"], &[(0, 9 * GB, GB), (1, 9 * GB, GB)]);
    let gone = |f: &Fake, w: &str, r: &mut Reader<Fake>| {
        f.with(|all| {
            let v = all.volumes.iter_mut().find(|v| v.id.contains(w));
            v.unwrap().device_error = Some(433);
        });
        settle(r, Duration::from_secs(31), Some(&[]));
        unlist(f, "disk1");
        f.with(|w| w.asked.clear());
        for t in [37, 43, 80] {
            settle(r, Duration::from_secs(t), Some(&[]));
        }
        assert_eq!(f.count("counters"), 0, "{w}");
    };
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, Some(&[]));
    gone(&f, "{s}", &mut r);
    assert_eq!(f.sent(0), [""; 0]);

    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("ram", &[r"R:\"], &[(9, 0, GB)]);
    f.with(|w| {
        let ram = r"\\?\Volume{ram}".to_string();
        w.answers.insert((ram, Ask::Extents), Err(1));
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, Some(&[]));
    gone(&f, "{ram}", &mut r);
}

/// Questions to drive 1, or to E: or G: on it.
fn to_drive_1(f: &Fake) -> Vec<String> {
    let mut all = f.asked();
    all.retain(|a| a.contains("disk1") || a.contains("{e}") || a.contains("{g}"));
    all
}

/// #170, A. A drive that keeps resetting comes and goes under one path. The counters ask every
/// drive, so they aren't read while it is there, whether a list has told of it yet or not.
#[test]
fn a_drive_that_comes_and_goes_is_not_asked_by_the_counters() {
    let mut there = Vec::new();
    for (away, back) in [(3, 7), (5, 5), (7, 3), (6, 11), (11, 2)] {
        let (f, mut r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
        let (with, mut n) = (f.disks(), 0);
        unlist(&f, "disk1");
        let without = f.disks();
        for half in 0..1200 {
            let present = half / 2 % (away + back) >= away;
            let disks = if present { &with } else { &without };
            f.with(|w| {
                w.disks.clone_from(disks);
                w.asked.clear();
            });
            settle(
                &mut r,
                Duration::from_millis(32_000 + half * 500),
                Some(&[]),
            );
            assert_eq!(to_drive_1(&f), [""; 0], "{away} s away, {back} s back");
            n += if present { f.count("counters") } else { 0 };
        }
        there.push(n);
    }
    assert_eq!(there, [0; 5], "counters read while it was there");
}

/// #170, B. The page, or the Summary, is opened anew while the drive is away and its volumes are
/// still listed: they aren't asked, since it may be back by then.
#[test]
fn a_page_opened_anew_leaves_the_volumes_of_an_unplugged_drive_alone() {
    for depth in [Depth::Page, Depth::Letters] {
        let distrust = Distrust::default();
        let (f, mut r) = unplugged_while_asked(&distrust, 433, Ask::Number);
        unlist(&f, "disk1");
        settle(&mut r, Duration::from_secs(37), Some(&[]));
        drop(r);
        let mut r = Reader::new(f.clone(), distrust.clone());
        for t in [0, 1, 6, 31, 62] {
            match depth {
                Depth::Page => drop(settle(&mut r, Duration::from_secs(t), Some(&[]))),
                Depth::Letters => drop(letters(&mut r, t)),
            }
        }
        assert_eq!(to_drive_1(&f), [""; 0], "{depth:?}");
        // From the Summary to the page between two lists: nothing is waited for, and the counters
        // come with the next list.
        if depth == Depth::Letters {
            f.with(|w| w.asked.clear());
            settle(&mut r, Duration::from_secs(63), Some(&[]));
            assert_eq!(f.count("counters"), 0);
            settle(&mut r, Duration::from_secs(68), Some(&[]));
            assert_eq!(f.count("counters"), 1);
        }
    }
}

/// #170, C. Another drive is plugged in while it is away: that one is read with its volume, and
/// the volumes of the one that is away still aren't asked.
#[test]
fn a_new_drive_has_no_volume_of_an_unplugged_one_asked() {
    let (f, mut r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
    unlist(&f, "disk1");
    settle(&mut r, Duration::from_secs(37), Some(&[]));
    plug_in_another(&f);
    for t in [43, 44, 75, 106] {
        has(&volume_text(&mut r, t, "Volume F:"), "Used: 512 MB");
    }
    assert_eq!(to_drive_1(&f), [""; 0]);
}

/// #170, D. The drive is back, and the list that would tell comes a minute late, or tells what
/// was there a minute ago: no counters until a list came at once.
#[test]
fn a_late_list_starts_no_counters_for_a_drive_that_is_back() {
    for old in [false, true] {
        let (f, mut r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
        let with = f.disks();
        unlist(&f, "disk1");
        settle(&mut r, Duration::from_secs(37), Some(&[]));
        f.with(|w| (w.list_hangs, w.list_is_old) = (true, old));
        // The list is out, and says what was there when it was asked for, before the drive is back.
        let (before, end) = (f.lists(), Instant::now() + Duration::from_secs(60));
        while f.lists() == before {
            r.sample(Duration::from_secs(43), Depth::Page);
            assert!(Instant::now() < end, "no list was asked for");
        }
        f.with(|w| {
            w.disks = with;
            w.asked.clear();
        });
        for t in (44..104).step_by(3) {
            r.sample(Duration::from_secs(t), Depth::Page);
        }
        f.with(|w| w.list_hangs = false);
        for t in [104, 105, 110] {
            settle(&mut r, Duration::from_secs(t), Some(&[]));
        }
        assert_eq!(f.count("counters"), 0, "old list: {old}");
        assert_eq!(to_drive_1(&f), [""; 0], "old list: {old}");
    }
}

/// Drive 0's section, with the counters' values.
fn drive_0(s: &Snapshot) -> String {
    section(&storage_page::page(Got::Read(s)), "Drive 0")
}

/// #170, F. Once a drive said that it is gone, the counters wait for a list that comes at once.
/// While none does, the last values aren't shown as if they were now's, nor is a page opened anew
/// "reading" for good. They come back with the first list that does.
#[test]
fn counters_that_wait_for_a_list_dont_show_old_values() {
    let work = [Activity {
        disk: 0,
        read: 7.0 * 1024.0 * 1024.0,
        busy: Some(43.0),
        ..Activity::default()
    }];
    let waits = "Reading: not measured now: a drive was unplugged, and Windows is slow to say \
                 whether it is back";
    let distrust = Distrust::default();
    let (f, mut r) = unplugged_while_asked(&distrust, 433, Ask::Number);
    unlist(&f, "disk1");
    let s = settle(&mut r, Duration::from_secs(37), Some(&work));
    has(&drive_0(&s), "Reading: 7 MB/s");
    f.with(|w| w.asked.clear());
    // Every list from here on takes longer than the sample that asks for it.
    let slow = |r: &mut Reader<Fake>, t: u64| {
        let before = f.lists();
        f.with(|w| w.list_hangs = true);
        let end = Instant::now() + Duration::from_secs(60);
        let mut s = r.sample(Duration::from_secs(t), Depth::Page);
        while f.lists() == before {
            assert!(Instant::now() < end, "no list was asked for at {t} s");
            s = r.sample(Duration::from_secs(t), Depth::Page);
        }
        f.with(|w| w.list_hangs = false);
        (s, settle(r, Duration::from_secs(t + 1), Some(&work)))
    };
    // The first late one: the last values are a few seconds old.
    let (_, s) = slow(&mut r, 43);
    has(&drive_0(&s), "Reading: 7 MB/s");
    for t in [50, 56, 62, 68, 74] {
        let (during, after) = slow(&mut r, t);
        for s in [during, after] {
            let d = drive_0(&s);
            has(&d, waits);
            assert!(!d.contains("7 MB/s") && !d.contains("43 %"), "{t} s:\n{d}");
        }
    }
    assert_eq!(f.count("counters"), 0);
    // One that comes at once.
    let s = settle(&mut r, Duration::from_secs(81), Some(&work));
    has(&drive_0(&s), "Reading: 7 MB/s");
    // A page opened anew has no values yet: reading, until that takes too long.
    let mut r = Reader::new(f.clone(), distrust);
    let (_, s) = slow(&mut r, 0);
    has(&drive_0(&s), "Reading: reading...");
    slow(&mut r, 6);
    let (_, s) = slow(&mut r, 13);
    has(&drive_0(&s), waits);
    // The Summary meanwhile doesn't make the page's first values late.
    for t in [20, 26, 32, 38] {
        letters(&mut r, t);
    }
    let s = settle(&mut r, Duration::from_secs(39), Some(&work));
    has(&drive_0(&s), "Reading: reading...");
    let s = settle(&mut r, Duration::from_secs(44), Some(&work));
    has(&drive_0(&s), "Reading: 7 MB/s");
    // Nor are the values of before shown when the page is opened again.
    for t in [49, 54, 59, 64] {
        letters(&mut r, t);
    }
    let s = settle(&mut r, Duration::from_secs(65), Some(&work));
    has(&drive_0(&s), "Reading: reading...");
    let s = settle(&mut r, Duration::from_secs(69), Some(&work));
    has(&drive_0(&s), "Reading: 7 MB/s");
}

/// #170, F. One list that is very late does the same, for as long as it takes.
#[test]
fn one_very_late_list_doesnt_leave_old_values_either() {
    let work = [Activity {
        disk: 0,
        read: 7.0 * 1024.0 * 1024.0,
        ..Activity::default()
    }];
    for gone in [true, false] {
        let (f, mut r) = if gone {
            let (f, r) = unplugged_while_asked(&Distrust::default(), 433, Ask::Number);
            unlist(&f, "disk1");
            (f, r)
        } else {
            let f = Fake::new();
            f.drive(0, nvme(500 * GB));
            (f.clone(), Reader::new(f, Distrust::default()))
        };
        settle(&mut r, Duration::from_secs(37), Some(&work));
        f.with(|w| w.list_hangs = true);
        let mut last = r.sample(Duration::from_secs(43), Depth::Page);
        for t in (46..70).step_by(3) {
            last = r.sample(Duration::from_secs(t), Depth::Page);
        }
        let old = drive_0(&last).contains("Reading: 7 MB/s");
        // While no drive was unplugged the counters don't wait for the list.
        assert_eq!(old, !gone, "{}", drive_0(&last));
        f.with(|w| w.list_hangs = false);
        settle(&mut r, Duration::from_secs(70), Some(&work));
        let s = settle(&mut r, Duration::from_secs(76), Some(&work));
        has(&drive_0(&s), "Reading: 7 MB/s");
    }
}

/// #170, E. The drive says "gone" to its very first question, before it was known which volumes
/// are on it: any listed then may be, or listed later beside it, so none is asked while it is
/// away. One that comes later with another drive is read.
#[test]
fn volumes_that_may_be_on_a_drive_that_said_gone_are_not_asked() {
    for (reopened, late) in [(false, false), (true, false), (false, true), (true, true)] {
        let f = Fake::new();
        f.drive(0, nvme(500 * GB));
        f.drive(1, spinner(1000 * GB));
        let e = || f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
        if !late {
            e();
        }
        f.with(|w| {
            w.answers.insert(("disk1".into(), Ask::Number), Err(433));
        });
        let distrust = Distrust::default();
        let mut r = Reader::new(f.clone(), distrust.clone());
        settle(&mut r, Duration::ZERO, Some(&[]));
        assert!(distrust.any_failed());
        f.with(|w| w.asked.clear());
        if late {
            e();
            settle(&mut r, Duration::from_secs(5), Some(&[]));
        }
        unlist(&f, "disk1");
        settle(&mut r, Duration::from_secs(10), Some(&[]));
        if reopened {
            r = Reader::new(f.clone(), distrust.clone());
        }
        plug_in_another(&f);
        for t in [16, 17, 48] {
            settle(&mut r, Duration::from_secs(t), Some(&[]));
        }
        assert_eq!(
            to_drive_1(&f),
            [""; 0],
            "reopened: {reopened}, late: {late}"
        );
        has(&volume_text(&mut r, 49, "Volume F:"), "Used: 512 MB");
        has(
            &volume_text(&mut r, 50, "Volume E:"),
            "Size: not asked again until this program is restarted: a drive was unplugged while \
             it was asked, and this may be on it",
        );
    }
}

/// N2. "Needs a check" opens the volume with read access, and the Summary page doesn't show it:
/// it is asked for the Storage page alone, and as soon as that opens.
#[test]
fn the_dirty_mark_is_asked_for_the_storage_page_alone() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    // One on no drive, too.
    f.volume("ram", &[r"R:\"], &[(9, 0, GB)]);
    f.with(|w| {
        w.elevated = true;
        let ram = r"\\?\Volume{ram}".to_string();
        w.answers.insert((ram, Ask::Extents), Err(1));
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in [0, 31] {
        assert_eq!(letters(&mut r, t).len(), 2);
    }
    assert_eq!(f.count("space"), 4);
    assert_eq!(f.count("dirty"), 0, "asked for the Summary page");
    let s = settle(&mut r, Duration::from_secs(32), None);
    let p = storage_page::page(Got::Read(&s));
    for v in ["Volume C:", "Volume R:"] {
        has(&section(&p, v), "Needs a check: no");
    }
    assert_eq!(f.count("dirty"), 2);
}

/// N3. A list that was slow but came is asked for again, and nothing counts as failed. One that
/// is still out isn't asked for twice, and no drive is blamed for it.
#[test]
fn a_slow_list_is_no_failure() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("ram", &[r"R:\"], &[(9, 0, GB)]);
    f.with(|w| {
        w.list_hangs = true;
        let ram = r"\\?\Volume{ram}".to_string();
        w.answers.insert((ram, Ask::Extents), Err(1));
    });
    let limit = Duration::from_secs(1);
    let distrust = Distrust::default();
    let mut first = Reader::new(f.clone(), distrust.clone());
    sample_until(&mut first, Duration::ZERO, "the list", |_| {
        f.0.lock().unwrap().listed == 1
    });
    let mut r = Reader::new(f.clone(), distrust.clone());
    let says = |s: &Snapshot, why: &str| {
        let t = text(&storage_page::page(Got::Read(s)));
        has(&t, &format!("Drives: {why}"));
    };
    says(&r.sample(Duration::ZERO, Depth::Page), "reading...");
    // Too late from here on, by a limit short enough to wait for.
    (first.distrust, r.distrust) = (distrust.with(limit), distrust.with(limit));
    std::thread::sleep(limit);
    says(
        &first.sample(LIMIT, Depth::Page),
        "Windows didn't answer in time",
    );
    says(
        &r.sample(LIMIT, Depth::Page),
        "Windows didn't answer in time",
    );
    assert_eq!(f.0.lock().unwrap().listed, 1, "asked while still out");
    drop(first);
    // From here on the drives answer, on a busy machine perhaps later than that short limit.
    r.distrust = distrust.with(LIMIT);
    f.with(|w| w.list_hangs = false);
    let end = Instant::now() + HANG;
    let mut t = 11;
    let s = loop {
        let s = settle(&mut r, Duration::from_secs(t), None);
        if s.drives.as_ref().is_ok_and(|d| !d.is_empty()) {
            break s;
        }
        assert!(Instant::now() < end, "never listed again");
        std::thread::sleep(Duration::from_millis(5));
        t += 1;
    };
    let p = storage_page::page(Got::Read(&s));
    has(&section(&p, "Drive 0"), "Temperature: 41 °C");
    has(&section(&p, "Volume R:"), "Used: 512 MB");
    assert!(f.count("counters") > 0);
}

/// N3. While a later list is late the drives known so far are asked on: none of them failed.
#[test]
fn a_late_list_stops_no_drive() {
    let limit = Duration::from_millis(1);
    let distrust = Distrust::with_limit(limit);
    let out = distrust.take(vec!["lists".into()], 0).unwrap();
    std::thread::sleep(limit * 5);
    assert_eq!(distrust.why_no_lists(), Why::TimedOut);
    assert!(!distrust.any_failed(), "while it is still out");
    assert!(distrust.take(vec!["lists".into()], 0).is_none());
    drop(out);
    assert!(!distrust.any_failed(), "and once it is back");
    assert!(distrust.take(vec!["lists".into()], 0).is_some());
}

/// The five seconds between two lists count from the answer: a list that is always late isn't
/// asked for again at once.
#[test]
fn a_late_list_is_followed_by_a_pause() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    let listed = || f.0.lock().unwrap().listed;
    f.with(|w| w.list_hangs = true);
    sample_until(&mut r, Duration::from_secs(5), "the second list", |_| {
        listed() == 2
    });
    f.with(|w| w.list_hangs = false);
    for t in 17..22 {
        settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(listed(), 2, "at {t} s");
    }
    settle(&mut r, Duration::from_secs(22), None);
    assert_eq!(listed(), 3);
}

/// N4. A letter whose drive doesn't answer, or sleeps, stays on the Summary page and says why.
#[test]
fn a_letter_without_an_answer_stays_and_says_why() {
    let f = Fake::new();
    for n in 0..4 {
        f.drive(n, spinner(1000 * GB));
    }
    for (n, l) in ["C", "D", "E", "F"].iter().enumerate() {
        f.volume(l, &[&format!(r"{l}:\")], &[(n as u32, 1 << 20, GB)]);
    }
    f.with(|w| {
        w.asleep.insert("disk1".into());
    });
    let distrust = Distrust::default();
    let mut r = Reader::new(f.clone(), distrust.clone());
    let missing = |v: Vec<crate::live::Volume>| -> Vec<_> {
        v.into_iter().map(|v| (v.letter, v.missing)).collect()
    };
    let at = |l: &str, why| (format!("{l}:"), why);
    let (asleep, failed) = (Some(Why::Asleep), Some(Why::Distrusted));
    assert_eq!(
        missing(letters(&mut r, 0)),
        [at("C", None), at("D", asleep), at("E", None), at("F", None)]
    );
    distrust.add(&["disk2".into()]);
    assert_eq!(
        missing(letters(&mut r, 1)),
        [
            at("C", None),
            at("D", asleep),
            at("E", failed),
            at("F", None)
        ]
    );
    // From the start: nothing is known of any volume.
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| {
        w.answers.insert(("disk0".into(), DEVICE), Err(1117));
    });
    let mut r = Reader::new(f.clone(), Distrust::default());
    assert_eq!(missing(letters(&mut r, 0)), [at("C", Some(Why::Unsure))]);
    // An empty reader's letter isn't one to show, nor a volume Windows hasn't opened.
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, GB)]);
    f.with(|w| w.volumes[0].device.mounted = false);
    let mut r = Reader::new(f.clone(), Distrust::default());
    assert_eq!(missing(letters(&mut r, 0)), []);
}

/// N4. As the Summary page draws them: the letter, its icon, and the reason in place of numbers.
#[test]
fn the_summary_page_says_why_a_letter_has_no_space() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.volume("z", &[r"Z:\"], &[(0, 1 << 20, GB)]);
    f.with(|w| {
        w.asleep.insert("disk0".into());
    });
    let now = crate::live::Live {
        volumes: letters(&mut Reader::new(f, Distrust::default()), 0),
        ..Default::default()
    };
    let b = crate::summary::Basics::default();
    let p = crate::summary::page(&b, crate::summary::Cpu::Reading, Some(&now));
    let row = p
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .find_map(|i| match i {
            Item::Row(r) if r.label == "Z:" => Some(r),
            _ => None,
        });
    let row = row.expect("the letter's row");
    assert_eq!(row.value, Why::Asleep.text());
    assert!(row.missing && row.icon.is_some() && row.bar.is_none());
}

/// N8. The counters ask every drive, so they wait until no question is out.
#[test]
fn the_counters_wait_while_a_question_is_out() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.drive(1, spinner(1000 * GB));
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    assert_eq!(f.count("counters"), 1);
    let temperature = format!("{TEMPERATURE:?} disk0");
    let asked = f.count(&temperature);
    f.with(|w| w.hangs = Some(("disk0".into(), TEMPERATURE)));
    sample_until(&mut r, Duration::from_secs(5), "the question", |_| {
        f.count(&temperature) > asked
    });
    for t in 6..9 {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    assert_eq!(f.count("counters"), 1, "read while a question was out");
    f.with(|w| w.hangs = None);
    settle(&mut r, Duration::from_secs(9), None);
    assert_eq!(f.count("counters"), 2);
}

/// N8. Nor is a drive asked anything while the counters are being read.
#[test]
fn no_drive_is_asked_while_the_counters_are_read() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    let mut r = Reader::new(f.clone(), Distrust::default());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| w.counters_hang = true);
    sample_until(&mut r, Duration::from_secs(1), "the counters", |_| {
        f.count("counters") == 2
    });
    let asked = f.sent(0).len();
    for t in [5, 6] {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    assert_eq!(f.sent(0).len(), asked, "{:?}", f.sent(0));
    f.with(|w| w.counters_hang = false);
    settle(&mut r, Duration::from_secs(7), None);
    assert_eq!(f.sent(0).len(), asked + 1, "its temperature");
}

/// A drive's number, and whether it is awake, are asked again every 30 s, or when what Windows
/// lists changed.
#[test]
fn a_drive_is_checked_every_thirty_seconds_or_when_the_list_changed() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    let checks = || (f.count("Number disk0"), f.count("awake disk0"));
    let mut r = Reader::new(f.clone(), Distrust::default());
    for t in 0..30 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(checks(), (1, 1));
    for t in 30..36 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(checks(), (2, 2));
    // Another drive.
    f.drive(1, spinner(1000 * GB));
    for t in 36..46 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(checks(), (3, 3));
    // Another volume, of that drive: its own read asks "awake" of its drive alone.
    f.volume("e", &[r"E:\"], &[(1, 1 << 20, GB)]);
    for t in 46..56 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(checks(), (4, 4));
    // The link's speed changes with the drive's work: that is no other drive.
    f.with(|w| w.disks.as_mut().unwrap()[0].link = Some((1, 1)));
    for t in 56..76 {
        settle(&mut r, Duration::from_secs(t), None);
    }
    assert_eq!(checks(), (4, 4));
}

/// The log has a line for each question, with which drive or volume as a number, the question,
/// its answer and how long it took; nothing in it names the drive, its volumes or their owner.
#[test]
fn every_question_has_its_line_in_the_log() {
    let f = Fake::new();
    f.drive(3, nvme(500 * GB));
    f.volume("c", &[r"C:\", r"D:\FOLDERSECRET\"], &[(3, 101 << 20, GB)]);
    f.with(|w| {
        w.elevated = true;
        w.answers.insert(("disk3".into(), TRIM), Err(1));
    });
    let distrust = Distrust::default();
    let mut r = Reader::new(f.clone(), distrust.clone());
    settle(&mut r, Duration::ZERO, Some(&[]));
    f.with(|w| w.asleep = HashSet::from(["disk3".to_string()]));
    settle(&mut r, Duration::from_secs(30), Some(&[]));
    let log = f.0.lock().unwrap().log.clone();
    let all = log.join("\n");
    // As many as were asked, and one for each list.
    let lists = f.0.lock().unwrap().listed;
    assert_eq!(log.len(), f.asked().len() + lists, "{all}");
    for want in [
        "the drives and volumes, listed: ok, ",
        "drive 1, what it is: ok, ",
        "drive 1, its number: ok, ",
        "drive 1 (disk 3), awake: yes, ",
        "drive 1 (disk 3), awake: no, ",
        "drive 1 (disk 3), TRIM: error 1, ",
        "drive 1 (disk 3), NVMe health log: ok, ",
        "volume 1, its device: ok, ",
        "volume 1, its drives: ok, ",
        "volume 1 (disk 3), label and file system: ok, ",
        "volume 1 (disk 3), space: ok, ",
        "volume 1 (disk 3), needs a check: ok, ",
        "every drive, performance counters: ok, ",
    ] {
        has(&all, want);
    }
    assert!(log.iter().all(|l| l.ends_with(" ms")), "{all}");
    for never in ["SECRET", "LABEL", "Volume{", "ACME", "disk3", r":\", "5EC2"] {
        assert!(!all.contains(never), "{never} in:\n{all}");
    }
}

/// A question that doesn't come back has a line as well, once; and one more if it does.
#[test]
fn a_question_that_hangs_is_in_the_log() {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB));
    f.with(|w| w.hangs = Some(("disk0".into(), Ask::Layout)));
    let limit = Duration::from_secs(1);
    let mut r = Reader::new(f.clone(), Distrust::default());
    sample_until(&mut r, Duration::ZERO, "the question that hangs", |_| {
        f.count("Layout disk0") == 1
    });
    // Too late from here on, by a limit short enough to wait for.
    r.distrust = r.distrust.with(limit);
    std::thread::sleep(limit);
    for t in 1..4 {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    let lines = || {
        let mut log = f.0.lock().unwrap().log.clone();
        log.retain(|l| l.contains("partitions"));
        log
    };
    let log = lines();
    assert_eq!(log.len(), 1, "{log:?}");
    has(&log[0], "drive 1 (disk 0), partitions: no answer yet, ");
    f.with(|w| w.hangs = None);
    settle(&mut r, Duration::from_secs(5), None);
    let log = lines();
    assert_eq!(log.len(), 2, "{log:?}");
    has(&log[1], "drive 1 (disk 0), partitions: ok, ");
}

/// Windows 7 can't say that a drive is inside the PC, so none is asked for its records there.
#[test]
fn windows_7_asks_no_drive_for_its_records() {
    let f = Fake::new();
    f.drive(0, spinner(1000 * GB));
    f.with(|w| {
        w.build = 7601;
        w.disks.as_mut().unwrap()[0].internal = None;
    });
    let d = section(&page(&f), "Drive 0");
    has(&d, "Capacity: 1000 GB");
    for what in ["Health", "Temperature", "TRIM"] {
        has(&d, &format!("{what}: needs Windows 8 or later"));
    }
    assert_eq!(f.count("Forecast"), 0);
    // Windows 8 can say it, so there it is the drive's own doing.
    f.with(|w| w.build = 9200);
    let d = section(&page(&f), "Drive 0");
    for what in ["Health", "Temperature", "TRIM"] {
        has(&d, &format!("{what}: not asked: only internal"));
    }
    assert_eq!(f.count("Forecast"), 0);
}

// ---- BitLocker (#164): one question that Windows takes to every drive ----

/// A record whose limits a machine that stops for a while doesn't reach.
fn patient() -> Distrust {
    Distrust::with_limit(HANG * 10)
}

/// An administrator's PC: Windows on an NVMe drive, D: on a hard disk; BitLocker on for C:.
fn encrypted_pc() -> Fake {
    let f = Fake::new();
    f.drive(0, nvme(500 * GB)).drive(1, spinner(4000 * GB));
    f.volume("c", &[r"C:\"], &[(0, 101 << 20, 400 * GB)]);
    f.volume("d", &[r"D:\"], &[(1, 1 << 20, 3999 * GB)]);
    let state = |v: &str, on: i64, method: i64| Encryption {
        volume: Some(format!(r"\\?\Volume{{{v}}}\")),
        protection: Some(on),
        conversion: Some(on),
        method: Some(method),
        ..Encryption::default()
    };
    f.with(|w| {
        w.elevated = true;
        w.bitlocker = Ok(vec![state("c", 1, 6), state("d", 0, 0)]);
    });
    f
}

/// The BitLocker row of a volume.
fn bitlocker(s: &Snapshot, volume: &str) -> String {
    let all = section(&storage_page::page(Got::Read(s)), volume);
    let row = all
        .lines()
        .find_map(|l| l.trim().strip_prefix("BitLocker: "));
    row.unwrap_or_else(|| panic!("no BitLocker row in:\n{all}"))
        .into()
}

const OFF: &str = "off, not encrypted";
const ON: &str = "on, fully encrypted, XTS-AES 128";

#[test]
fn bitlocker_is_asked_once_a_visit_and_written_down() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    for t in [0, 1, 31, 62] {
        let s = settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(bitlocker(&s, "Volume C:"), ON);
        assert_eq!(bitlocker(&s, "Volume D:"), OFF);
        assert_eq!(f.count("bitlocker"), 1, "{t} s");
    }
    let log = f.0.lock().unwrap().log.clone();
    let of: Vec<&String> = log.iter().filter(|l| l.contains("BitLocker")).collect();
    assert_eq!(of.len(), 1);
    assert!(of[0].starts_with("every drive, BitLocker: ok, "), "{of:?}");
    // Another page, then this one again.
    letters(&mut r, 70);
    settle(&mut r, Duration::from_secs(75), None);
    assert_eq!(f.count("bitlocker"), 2);
    // A page that asks no drive in between: the reader is told.
    settle(&mut r, Duration::from_secs(1000), None);
    assert_eq!(f.count("bitlocker"), 2);
    r.opened();
    settle(&mut r, Duration::from_secs(1001), None);
    assert_eq!(f.count("bitlocker"), 3);
    // Every drive was seen awake right before.
    let asked = f.asked();
    let at = asked.iter().rposition(|a| a == "bitlocker").unwrap();
    let mut before: Vec<&str> = asked[at - 2..at].iter().map(String::as_str).collect();
    before.sort_unstable();
    assert_eq!(before, ["awake disk0", "awake disk1"]);
}

#[test]
fn bitlocker_is_never_asked_beside_another_question() {
    let f = encrypted_pc();
    f.with(|w| w.slow = true);
    let mut r = Reader::new(f.clone(), patient());
    for t in 0..40 {
        settle(&mut r, Duration::from_secs(t), Some(&[Activity::default()]));
    }
    assert_eq!(f.count("bitlocker"), 1);
    assert_eq!(f.0.lock().unwrap().together, Vec::<String>::new());
}

/// Nothing else is asked while its answer is out: neither a drive, a volume nor the counters.
#[test]
fn nothing_is_asked_while_bitlocker_is_out() {
    let f = encrypted_pc();
    f.with(|w| w.bitlocker_hangs = true);
    // However long the machine stops, it isn't late.
    let mut r = Reader::new(f.clone(), patient());
    sample_until(&mut r, Duration::ZERO, "the question", |_| {
        f.count("bitlocker") == 1
    });
    let n = f.asked().len();
    for t in 1..9 {
        r.sample(Duration::from_secs(t), Depth::Page);
    }
    // Another page's reader, with the same record.
    let mut other = Reader::new(f.clone(), r.distrust.clone());
    other.sample(Duration::ZERO, Depth::Page);
    assert_eq!(f.asked().len(), n, "{:?}", &f.asked()[n..]);
    f.with(|w| w.bitlocker_hangs = false);
}

/// One that takes too long hangs on a drive, but which isn't known: as with the counters.
#[test]
fn bitlocker_that_doesnt_come_back_is_a_failure() {
    let f = encrypted_pc();
    f.with(|w| w.bitlocker_hangs = true);
    let distrust = patient();
    let mut r = Reader::new(f.clone(), distrust.clone());
    sample_until(&mut r, Duration::ZERO, "the question", |_| {
        f.count("bitlocker") == 1
    });
    r.sample(Duration::ZERO, Depth::Page);
    let s = r.sample(Duration::from_secs(11), Depth::Page);
    assert_eq!(bitlocker(&s, "Volume C:"), "didn't answer in time");
    f.with(|w| w.bitlocker_hangs = false);
    let counted = f.count("counters");
    let mut again = Reader::new(f.clone(), distrust);
    let s = settle(&mut again, Duration::ZERO, None);
    assert_eq!(bitlocker(&s, "Volume C:"), FAILED);
    assert_eq!((f.count("bitlocker"), f.count("counters")), (1, counted));

    // Windows' own time limit says the same.
    let f = encrypted_pc();
    f.with(|w| w.bitlocker = Err(WmiError::TimedOut));
    let distrust = patient();
    let s = settle(
        &mut Reader::new(f.clone(), distrust.clone()),
        Duration::ZERO,
        None,
    );
    assert_eq!(bitlocker(&s, "Volume C:"), "didn't answer in time");
    assert!(distrust.any_failed());
}

const FAILED: &str = "not asked: a drive failed to answer, and Windows would ask them all";
const NOT_INSIDE: &str = "not asked: Windows would ask every drive, and one of them isn't an \
                          internal SATA or NVMe drive";
const ASLEEP: &str = "not asked: Windows would ask every drive, and one of them is asleep";
const CLOSED: &str = "not asked: Windows would ask every volume, and one of them isn't open or \
                      its drive isn't known";
const OWN: &str = "not asked: only internal SATA and NVMe drives are, others may reset";

/// What each row says, and that nothing was asked.
#[track_caller]
fn left_alone(f: &Fake, rows: &[(&str, &str)]) {
    let mut r = Reader::new(f.clone(), patient());
    for t in [0, 1, 31, 62] {
        let s = settle(&mut r, Duration::from_secs(t), None);
        for (volume, why) in rows {
            assert_eq!(bitlocker(&s, volume), *why, "{volume} at {t} s");
        }
    }
    assert_eq!(f.count("bitlocker"), 0);
}

#[test]
fn bitlocker_needs_an_administrator() {
    let f = encrypted_pc();
    f.with(|w| w.elevated = false);
    let why = "needs administrator rights: close Mister Cleaner, then right-click it and choose \
               \"Run as administrator\"";
    left_alone(&f, &[("Volume C:", why), ("Volume D:", why)]);
    // A drive that failed or sleeps may answer the next start: still the first thing to do.
    f.with(|w| {
        w.asleep.insert("disk1".into());
    });
    left_alone(&f, &[("Volume C:", why), ("Volume D:", why)]);
    f.with(|w| {
        w.asleep.clear();
        w.answers.insert(("disk1".into(), Ask::Geometry), Err(1117));
    });
    left_alone(&f, &[("Volume C:", why), ("Volume D:", why)]);
}

/// The owner's kind of PC: a USB disk beside the internal drives.
#[test]
fn bitlocker_isnt_asked_while_a_usb_drive_is_there() {
    let usb = descriptor_bytes(7, false, ["", "ACME HUB", "1", "X"]);
    let f = encrypted_pc();
    f.drive(2, vec![(DEVICE, usb.clone())]);
    f.volume("e", &[r"E:\"], &[(2, 1 << 20, 100 * GB)]);
    let rows = [
        ("Volume C:", NOT_INSIDE),
        ("Volume D:", NOT_INSIDE),
        ("Volume E:", OWN),
    ];
    left_alone(&f, &rows);
    // Nor would a start as administrator change that, so the row doesn't send anyone there.
    f.with(|w| w.elevated = false);
    left_alone(&f, &rows);
    // Without a volume of its own too, and one that says SATA behind a USB bridge.
    let f = encrypted_pc();
    f.drive(2, vec![(DEVICE, usb)]);
    left_alone(&f, &rows[..2]);
    let f = encrypted_pc();
    f.drive(2, spinner(100 * GB));
    f.with(|w| {
        let d = &mut w.disks.as_mut().unwrap()[2];
        d.ancestors.insert(1, r"USB\VID_0000&PID_0000\1".into());
    });
    left_alone(&f, &rows[..2]);
    // One that can't be read at all.
    let f = encrypted_pc();
    f.drive(2, vec![]);
    left_alone(&f, &rows[..2]);
}

/// Plugged in after the answer came: that stays for this visit, and the next one doesn't ask.
#[test]
fn bitlocker_isnt_asked_on_a_visit_with_a_new_usb_drive() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    f.drive(
        2,
        vec![(
            DEVICE,
            descriptor_bytes(7, false, ["", "ACME HUB", "1", "X"]),
        )],
    );
    f.volume("e", &[r"E:\"], &[(2, 1 << 20, 100 * GB)]);
    let s = settle(&mut r, Duration::from_secs(6), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(bitlocker(&s, "Volume E:"), OWN);
    letters(&mut r, 12);
    let s = settle(&mut r, Duration::from_secs(18), None);
    assert_eq!(bitlocker(&s, "Volume C:"), NOT_INSIDE);
    assert_eq!(f.count("bitlocker"), 1);
}

/// A USB disk, with a volume or before Windows found one on it.
fn plug_in_usb(f: &Fake, volume: bool) {
    let usb = descriptor_bytes(7, false, ["", "ACME HUB", "1", "X"]);
    f.drive(2, vec![(DEVICE, usb)]);
    if volume {
        f.volume("e", &[r"E:\"], &[(2, 1 << 20, 100 * GB)]);
    }
}

/// Plugged in between two lists, then the page is opened: the last list doesn't know of it.
#[test]
fn bitlocker_isnt_asked_when_a_usb_drive_came_since_the_last_list() {
    for volume in [false, true] {
        let f = encrypted_pc();
        let mut r = Reader::new(f.clone(), patient());
        letters(&mut r, 0);
        plug_in_usb(&f, volume);
        for t in [3, 4] {
            let s = settle(&mut r, Duration::from_secs(t), None);
            assert_eq!(bitlocker(&s, "Volume C:"), "reading...", "{t} s");
        }
        let s = settle(&mut r, Duration::from_secs(5), None);
        assert_eq!(bitlocker(&s, "Volume C:"), NOT_INSIDE);
        assert_eq!(f.count("bitlocker"), 0);
        // Looked at once in between, not every second.
        assert_eq!(f.lists(), 3);
    }
}

/// The same with a volume alone, on an internal drive: asked after the next list.
#[test]
fn bitlocker_waits_for_a_volume_that_came_since_the_last_list() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    f.volume("n", &[r"N:\"], &[(1, 1 << 20, GB)]);
    let s = settle(&mut r, Duration::from_secs(3), None);
    assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
    assert_eq!(f.count("bitlocker"), 0);
    let s = settle(&mut r, Duration::from_secs(5), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(f.count("bitlocker"), 1);
}

/// Plugged in, and the reader's own list, which would tell, hangs.
#[test]
fn bitlocker_isnt_asked_while_a_list_hangs() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    plug_in_usb(&f, true);
    f.with(|w| w.list_hangs = true);
    let lists = f.lists();
    sample_until(&mut r, Duration::from_secs(5), "the list", |_| {
        f.lists() > lists
    });
    for t in 6..12 {
        let s = r.sample(Duration::from_secs(t), Depth::Page);
        assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
    }
    assert_eq!((f.count("bitlocker"), f.lists()), (0, lists + 1));
    f.with(|w| w.list_hangs = false);
    let s = settle(&mut r, Duration::from_secs(12), None);
    assert_eq!(bitlocker(&s, "Volume C:"), NOT_INSIDE);
    assert_eq!(f.count("bitlocker"), 0);
}

/// Or the look at the list right before the question hangs: no drive's failure, and what it says
/// in the end isn't believed.
#[test]
fn bitlocker_isnt_asked_after_a_look_at_the_list_that_hung() {
    for old in [false, true] {
        let f = encrypted_pc();
        let distrust = patient();
        let mut r = Reader::new(f.clone(), distrust.clone());
        letters(&mut r, 0);
        f.with(|w| (w.list_hangs, w.list_is_old) = (true, old));
        r.distrust = distrust.with(LIMIT);
        let lists = f.lists();
        sample_until(&mut r, Duration::from_secs(3), "the look", |_| {
            f.lists() > lists
        });
        plug_in_usb(&f, false);
        // Nothing is asked meanwhile, as while the question itself is out.
        let n = f.asked().len();
        let s = r.sample(Duration::from_secs(4), Depth::Page);
        assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
        assert_eq!(f.asked().len(), n);
        // Too late from here on.
        let late = distrust.with(Duration::ZERO);
        assert!(!late.any_failed(), "a list is no drive's failure");
        assert!(!late.any_out() && !late.asking_all(), "the page goes on");
        let s = r.sample(Duration::from_secs(4) + LIMIT, Depth::Page);
        assert_eq!(bitlocker(&s, "Volume C:"), "didn't answer in time");
        assert!(!distrust.any_failed(), "a list is no drive's failure");
        // What it says at last is from before; it took too long to be believed.
        std::thread::sleep(SLOW);
        f.with(|w| w.list_hangs = false);
        settle(&mut r, Duration::from_secs(20), None);
        let s = settle(&mut r, Duration::from_secs(26), None);
        assert_eq!(bitlocker(&s, "Volume C:"), NOT_INSIDE);
        assert_eq!(f.count("bitlocker"), 0, "old list: {old}");
    }
}

/// A look that hung for so long that drives are asked again: BitLocker isn't asked beside them
/// when it comes at last.
#[test]
fn bitlocker_isnt_asked_beside_what_a_hung_look_let_through() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    assert_eq!(f.count("bitlocker"), 1);
    letters(&mut r, 1);
    f.with(|w| w.list_hangs = true);
    let lists = f.lists();
    sample_until(&mut r, Duration::from_secs(2), "the look", |_| {
        f.lists() > lists
    });
    // Another question to a drive is out by now.
    let out = r.distrust.take(vec!["disk0".into()], 0);
    assert!(out.is_some());
    f.with(|w| w.list_hangs = false);
    until("the looks", || {
        r.distrust.take(vec![LOOK.into()], 0).is_some()
    });
    assert_eq!(f.count("bitlocker"), 1);
    // Once it is over, after the next list: the one after the look's end was heard of.
    drop(out);
    for (t, asked) in [(8, 1), (14, 2)] {
        settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(f.count("bitlocker"), asked, "{t} s");
    }
}

/// A drive that failed while the look was out: BitLocker isn't asked after it.
#[test]
fn bitlocker_isnt_asked_when_a_drive_failed_during_the_look() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    look_hangs(&f, &mut r, 3);
    // As another page's reader writes it down.
    r.distrust.add(&["disk1".into()]);
    f.with(|w| w.list_hangs = false);
    let s = settle(&mut r, Duration::from_secs(4), None);
    assert_eq!(bitlocker(&s, "Volume C:"), FAILED);
    assert_eq!(f.count("bitlocker"), 0);
}

/// Opens the page at `t`, where the look at the lists hangs.
#[track_caller]
fn look_hangs(f: &Fake, r: &mut Reader<Fake>, t: u64) {
    f.with(|w| w.list_hangs = true);
    let lists = f.lists();
    sample_until(r, Duration::from_secs(t), "the look", |_| f.lists() > lists);
}

/// A look that hung for longer than a question may: the question after it has its own time.
#[test]
fn bitlockers_time_starts_with_the_question() {
    let f = encrypted_pc();
    f.with(|w| w.bitlocker_hangs = true);
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    look_hangs(&f, &mut r, 2);
    // Late already, and the page says so.
    let asked = Duration::from_secs(2) + LIMIT;
    let s = r.sample(asked, Depth::Page);
    assert_eq!(bitlocker(&s, "Volume C:"), "didn't answer in time");
    f.with(|w| w.list_hangs = false);
    sample_until(&mut r, asked, "the question", |_| f.count("bitlocker") == 1);
    for (after, why) in [
        (0, "reading..."),
        (9, "reading..."),
        (11, "didn't answer in time"),
    ] {
        let s = r.sample(asked + Duration::from_secs(after), Depth::Page);
        assert_eq!(bitlocker(&s, "Volume C:"), why, "{after} s");
        assert_eq!(r.distrust.any_failed(), after > 10, "{after} s");
    }
    f.with(|w| w.bitlocker_hangs = false);
}

/// A look that was late even by a question's limit is forgotten: BitLocker is asked after it, the
/// counters go on, and nothing counts as failed.
#[test]
fn bitlocker_is_asked_after_a_late_look() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    // Late from its first moment.
    let late = r.distrust.with(Duration::ZERO).take(vec![LOOK.into()], 0);
    assert!(late.is_some());
    drop(late);
    assert!(!r.distrust.any_failed());
    let s = settle(&mut r, Duration::from_secs(1), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!((f.count("bitlocker"), f.count("counters")), (1, 1));
}

/// A question that ends when another reader looks already: each takes back its own mark only.
#[test]
fn bitlockers_marks_are_each_readers_own() {
    let distrust = patient();
    let look = || vec![LOOK.to_string()];
    let first = distrust.take(look(), 1).unwrap();
    assert!(distrust.look_is_over(first.since, 1));
    let second = distrust.take(look(), 2).unwrap();
    drop(first);
    assert!(!distrust.asking_bitlocker(), "its question is over");
    assert!(distrust.take(look(), 3).is_none(), "the second still looks");
    drop(second);
    assert!(distrust.take(look(), 3).is_some());
    assert!(!distrust.any_failed());
}

/// Longer than the look may take: half a second, as it is without a test's patience.
const SLOW: Duration = Duration::from_millis(600);

/// A PC whose lists always take long: the row says so, and it is tried again now and then.
#[test]
fn bitlocker_isnt_asked_where_lists_are_slow() {
    let slow = "not asked: Windows is slow to list the drives";
    let f = encrypted_pc();
    f.with(|w| w.list_takes = SLOW);
    let mut r = Reader::new(f.clone(), Distrust::default());
    let s = settle(&mut r, Duration::ZERO, None);
    assert_eq!(bitlocker(&s, "Volume C:"), slow);
    assert_eq!(f.lists(), 2);
    let s = settle(&mut r, Duration::from_secs(6), None);
    assert_eq!(bitlocker(&s, "Volume C:"), slow);
    assert_eq!(f.lists(), 3, "no other look yet");
    assert_eq!(f.count("bitlocker"), 0);
    f.with(|w| w.list_takes = Duration::ZERO);
    r.distrust = r.distrust.with(HANG * 10);
    let s = settle(&mut r, Duration::from_secs(36), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
}

/// Connecting to Windows' service asks no drive, so none is to blame when it doesn't answer.
#[test]
fn bitlockers_service_that_doesnt_answer_is_no_drives_failure() {
    let f = encrypted_pc();
    f.with(|w| w.connect_error = Some(WmiError::TimedOut));
    let mut r = Reader::new(f.clone(), patient());
    let s = settle(&mut r, Duration::ZERO, None);
    assert_eq!(bitlocker(&s, "Volume C:"), "didn't answer in time");
    assert_eq!(f.count("bitlocker"), 0);
    assert!(!r.distrust.any_failed());
}

/// The page is closed while the look is out: nobody waits for the answer, so it isn't asked.
#[test]
fn bitlocker_isnt_asked_once_the_page_is_closed() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    look_hangs(&f, &mut r, 2);
    let distrust = r.distrust.clone();
    drop(r);
    f.with(|w| w.list_hangs = false);
    until("its end", || {
        !distrust.asking_bitlocker() && distrust.take(vec![LOOK.into()], 0).is_some()
    });
    assert_eq!(f.count("bitlocker"), 0);
    assert!(!distrust.any_failed());
}

/// Nor when that look fails: what is there isn't known then.
#[test]
fn bitlocker_isnt_asked_when_the_look_at_the_list_fails() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    letters(&mut r, 0);
    let disks = f.0.lock().unwrap().disks.take();
    let s = settle(&mut r, Duration::from_secs(3), None);
    assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
    assert_eq!(f.count("bitlocker"), 0);
    f.with(|w| w.disks = disks);
    let s = settle(&mut r, Duration::from_secs(5), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
}

#[test]
fn bitlocker_before_windows_8_isnt_asked() {
    let f = encrypted_pc();
    f.with(|w| {
        w.build = 7601;
        for d in w.disks.iter_mut().flatten() {
            d.internal = None;
        }
    });
    let why = "needs Windows 8 or later";
    for elevated in [true, false] {
        f.with(|w| w.elevated = elevated);
        left_alone(&f, &[("Volume C:", why), ("Volume D:", why)]);
    }
}

#[test]
fn bitlocker_waits_for_a_sleeping_drive() {
    let f = encrypted_pc();
    f.with(|w| {
        w.asleep.insert("disk1".into());
    });
    let own = "the drive is asleep, and isn't woken to read this";
    let mut r = Reader::new(f.clone(), patient());
    for t in [0, 1, 31, 62] {
        let s = settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(bitlocker(&s, "Volume C:"), ASLEEP);
        assert_eq!(bitlocker(&s, "Volume D:"), own);
    }
    assert_eq!(f.count("bitlocker"), 0);
    // It wakes while the page is open.
    f.with(|w| w.asleep.clear());
    settle(&mut r, Duration::from_secs(93), None);
    let s = settle(&mut r, Duration::from_secs(124), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(bitlocker(&s, "Volume D:"), OFF);
    assert_eq!(f.count("bitlocker"), 1);
}

/// One that slept when its facts were read and says that it is awake a moment later: they are
/// read again first. No volume is on it, which would say the same.
#[test]
fn bitlocker_waits_until_a_drive_that_slept_was_read() {
    let f = encrypted_pc();
    f.with(|w| {
        w.elevated = false;
        w.volumes.truncate(1);
        w.asleep.insert("disk1".into());
    });
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.elevated = true;
        w.asleep.clear();
    });
    for t in 1..5 {
        let s = settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(bitlocker(&s, "Volume C:"), ASLEEP);
    }
    assert_eq!(f.count("bitlocker"), 0);
    settle(&mut r, Duration::from_secs(31), None);
    let s = settle(&mut r, Duration::from_secs(62), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(f.count("bitlocker"), 1);
}

/// A drive that fell asleep keeps what it said before, but its volume knows. Awake again a moment
/// later: the volume is read again first.
#[test]
fn bitlocker_waits_until_a_volume_that_slept_was_read() {
    let f = encrypted_pc();
    f.with(|w| w.elevated = false);
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.asleep.insert("disk1".into());
    });
    let s = settle(&mut r, Duration::from_secs(31), None);
    for d in s.drives.as_ref().unwrap() {
        assert_eq!(d.facts.quiet, None);
    }
    f.with(|w| {
        w.elevated = true;
        w.asleep.clear();
    });
    for t in 32..35 {
        let s = settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(bitlocker(&s, "Volume C:"), ASLEEP);
    }
    assert_eq!(f.count("bitlocker"), 0);
    settle(&mut r, Duration::from_secs(62), None);
    let s = settle(&mut r, Duration::from_secs(93), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(f.count("bitlocker"), 1);
}

/// One that hasn't answered its first question: what it is isn't known yet, and the row says no
/// more than that.
#[test]
fn bitlocker_waits_for_a_drive_that_hasnt_answered() {
    let f = encrypted_pc();
    f.with(|w| w.hangs = Some(("disk1".into(), DEVICE)));
    let mut r = Reader::new(f.clone(), patient());
    sample_until(&mut r, Duration::ZERO, "the question", |_| {
        !f.sent(1).is_empty()
    });
    for t in 1..5 {
        let s = r.sample(Duration::from_secs(t), Depth::Page);
        assert_eq!(s.drives.as_ref().unwrap().len(), 2);
        assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
    }
    assert_eq!(f.count("bitlocker"), 0);
    f.with(|w| w.hangs = None);
    let s = settle(&mut r, Duration::from_secs(5), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(f.count("bitlocker"), 1);
}

/// A drive that fell asleep since its facts were read: whether each is awake is looked at right
/// before, and not every second from then on.
#[test]
fn bitlocker_looks_whether_every_drive_is_awake_right_before() {
    let f = encrypted_pc();
    f.volume("r", &[], &[(0, 401 * GB, GB)]);
    f.with(|w| w.volumes[2].device.mounted = false);
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    settle(&mut r, Duration::from_secs(31), None);
    // What held it back goes, but now a drive sleeps.
    f.with(|w| {
        w.volumes.truncate(2);
        w.asleep.insert("disk1".into());
    });
    let s = settle(&mut r, Duration::from_secs(36), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ASLEEP);
    let looks = f.count("awake disk1");
    for t in 37..46 {
        let s = settle(&mut r, Duration::from_secs(t), None);
        assert_eq!(bitlocker(&s, "Volume C:"), ASLEEP);
    }
    assert_eq!((f.count("bitlocker"), f.count("awake disk1")), (0, looks));
    f.with(|w| w.asleep.clear());
    settle(&mut r, Duration::from_secs(67), None);
    let s = settle(&mut r, Duration::from_secs(68), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(f.count("bitlocker"), 1);
}

#[test]
fn bitlocker_isnt_asked_once_a_drive_failed() {
    let f = encrypted_pc();
    f.with(|w| {
        w.answers.insert(("disk1".into(), Ask::Geometry), Err(1117));
    });
    left_alone(&f, &[("Volume C:", FAILED), ("Volume D:", FAILED)]);
    // It fails after the answer came: known to be D:'s drive by then.
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    f.with(|w| {
        w.answers.insert(("disk1".into(), Ask::Number), Err(1117));
    });
    let own = "not asked again: the drive failed to answer before";
    let s = settle(&mut r, Duration::from_secs(31), None);
    assert_eq!(bitlocker(&s, "Volume C:"), ON);
    assert_eq!(bitlocker(&s, "Volume D:"), own);
    letters(&mut r, 32);
    let s = settle(&mut r, Duration::from_secs(37), None);
    assert_eq!(bitlocker(&s, "Volume C:"), FAILED);
    assert_eq!(bitlocker(&s, "Volume D:"), own);
    assert_eq!(f.count("bitlocker"), 1);
}

/// A recovery partition Windows hasn't opened, a RAM disk, and an optical drive: the question
/// would go to them too.
#[test]
fn bitlocker_isnt_asked_while_a_volume_isnt_open_or_known() {
    let f = encrypted_pc();
    f.volume("r", &[], &[(0, 401 * GB, GB)]);
    f.with(|w| w.volumes[2].device.mounted = false);
    for elevated in [true, false] {
        f.with(|w| w.elevated = elevated);
        left_alone(&f, &[("Volume C:", CLOSED), ("Volume D:", CLOSED)]);
    }
    for optical in [false, true] {
        let f = encrypted_pc();
        f.volume("x", &[r"X:\"], &[]);
        f.with(|w| {
            w.volumes[2].device.optical = optical;
            let id = w.volumes[2].id.trim_end_matches('\\').to_string();
            w.answers.insert((id, Ask::Extents), Err(1));
        });
        left_alone(&f, &[("Volume C:", CLOSED), ("Volume D:", CLOSED)]);
    }
}

/// More drives or volumes than are read: what the others are isn't known.
#[test]
fn bitlocker_isnt_asked_when_the_lists_are_cut() {
    let f = encrypted_pc();
    for n in 2..MAX_DRIVES as u32 {
        f.drive(n, nvme(500 * GB));
    }
    let mut r = Reader::new(f.clone(), patient());
    settle(&mut r, Duration::ZERO, None);
    assert_eq!(f.count("bitlocker"), 1, "as many as are read");
    let usb = descriptor_bytes(7, false, ["", "ACME HUB", "1", "X"]);
    f.with(|w| w.asked.clear());
    f.drive(MAX_DRIVES as u32, vec![(DEVICE, usb)]);
    left_alone(&f, &[("Volume C:", CLOSED), ("Volume D:", CLOSED)]);

    let f = encrypted_pc();
    for n in 2..MAX_VOLUMES as u64 {
        f.volume(&format!("v{n}"), &[], &[(0, 400 * GB + (n << 20), 1 << 20)]);
    }
    left_alone(&f, &[("Volume C:", CLOSED), ("Volume D:", CLOSED)]);
}

/// #170: one that was only unplugged doesn't count, once it is off the list.
#[test]
fn bitlocker_is_asked_after_a_drive_was_only_unplugged() {
    let distrust = patient();
    let (f, mut r) = unplugged_while_asked(&distrust, 433, Ask::Number);
    unlist(&f, "disk1");
    f.with(|w| {
        w.elevated = true;
        w.volumes.truncate(1);
        w.asked.clear();
    });
    settle(&mut r, Duration::from_secs(37), None);
    assert_eq!(f.count("bitlocker"), 1);
    // The next visit, once more, but not before a new list: it may be back by now.
    letters(&mut r, 38);
    let s = settle(&mut r, Duration::from_secs(39), None);
    assert_eq!(bitlocker(&s, "Volume C:"), "reading...");
    assert_eq!(f.count("bitlocker"), 1);
    settle(&mut r, Duration::from_secs(43), None);
    settle(&mut r, Duration::from_secs(48), None);
    assert_eq!(f.count("bitlocker"), 2);
    // It is back under the same path: a failure again.
    f.with(|w| w.asked.clear());
    letters(&mut r, 49);
    f.drive(1, spinner(4000 * GB));
    let s = settle(&mut r, Duration::from_secs(54), None);
    assert_eq!(bitlocker(&s, "Volume C:"), FAILED);
    assert_eq!(f.count("bitlocker"), 0);
}

/// The list that would tell whether the unplugged drive is back doesn't come.
#[test]
fn bitlocker_waits_for_the_list_after_a_drive_was_unplugged() {
    let distrust = patient();
    let (f, mut r) = unplugged_while_asked(&distrust, 433, Ask::Number);
    unlist(&f, "disk1");
    f.with(|w| {
        w.elevated = true;
        w.volumes.truncate(1);
        w.asked.clear();
    });
    letters(&mut r, 37);
    f.with(|w| w.list_hangs = true);
    for (t, why) in [(43, "reading..."), (56, SLOW_LIST)] {
        let s = r.sample(Duration::from_secs(t), Depth::Page);
        assert_eq!(bitlocker(&s, "Volume C:"), why, "{t} s");
    }
    assert_eq!(f.count("bitlocker"), 0);
    f.with(|w| w.list_hangs = false);
}

const SLOW_LIST: &str = "not measured now: a drive was unplugged, and Windows is slow to say \
                         whether it is back";

#[test]
fn bitlockers_other_answers_say_why() {
    for (answer, why) in [
        (Err(WmiError::Missing), "not available on this Windows"),
        (
            Err(WmiError::Denied),
            "Windows refused to tell (access denied)",
        ),
        (Err(WmiError::Failed(-1)), crate::summary::NOT_READ),
        (Ok(Vec::new()), "Windows gives none for this volume"),
    ] {
        let f = encrypted_pc();
        f.with(|w| w.bitlocker = answer);
        let distrust = patient();
        let mut r = Reader::new(f.clone(), distrust.clone());
        for t in [0, 31] {
            let s = settle(&mut r, Duration::from_secs(t), None);
            assert_eq!(bitlocker(&s, "Volume C:"), why);
        }
        assert_eq!(f.count("bitlocker"), 1);
        assert!(!distrust.any_failed(), "no drive's failure");
    }
}

/// The Summary's letters come from the same reader: they never bring the question.
#[test]
fn the_summary_never_asks_for_bitlocker() {
    let f = encrypted_pc();
    let mut r = Reader::new(f.clone(), patient());
    for t in [0, 1, 31, 62] {
        letters(&mut r, t);
    }
    assert_eq!(f.count("bitlocker"), 0);
}
