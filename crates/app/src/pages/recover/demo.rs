//! Made-up drives for Recover's published pictures and tests (`MCL_RECOVER_DEMO`, debug and `dev`
//! builds): what was deleted on the PC a picture is taken on is nobody else's business.
//!
//! The drives are small disks built in code ([`mcl_recover::made_up`]) which the real search looks
//! through. `MCL_RECOVER_DEMO` is `drives` (nothing searched yet) or a state of the page: `found`,
//! `deep`, `searching`, `none` (nothing deleted), `failed`. `MCL_RECOVER_DRIVE` is the drive's letter,
//! `MCL_RECOVER_GROUP` a kind of file (`pictures`), `MCL_RECOVER_FIND` fills the search box.

use std::io::{self, Cursor};

use mcl_recover::made_up::{CHANGED, Made, ROOT, bin_record, files};
use mcl_recover::{Fs, Packed};

use super::search::{Drive, Image, Source};

pub fn var(name: &str) -> Option<String> {
    if !(cfg!(debug_assertions) || cfg!(feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The made-up drives, when they are asked for. A test has none by itself: it gives its own.
pub fn source() -> Option<Source> {
    let state = var("MCL_RECOVER_DEMO")?;
    Some(Source {
        drives,
        open: match state.as_str() {
            "none" => |_| image(&Made::default(), Fs::Ntfs),
            "failed" => |_| Ok(Box::new(Cursor::new(vec![0; 1 << 20]))),
            // Its first byte never comes.
            "searching" => |_| Ok(Box::new(Slow(Cursor::new(harbour().ntfs())))),
            _ => open,
        },
    })
}

/// Whether the page starts with a search, and whether it is a deep one.
pub fn start() -> Option<bool> {
    match var("MCL_RECOVER_DEMO")?.as_str() {
        "drives" => None,
        "deep" => Some(true),
        _ => Some(false),
    }
}

pub fn drives() -> Vec<Drive> {
    let m = harbour();
    let used = m.items.iter().filter(|i| !i.deleted);
    let used = 200 + used.map(|i| i.clusters.len()).sum::<usize>() + m.used.len();
    let drive = |letter, name: &str, fs, removable| Drive {
        letter,
        name: name.into(),
        fs,
        size: (mcl_recover::made_up::CLUSTERS * mcl_recover::made_up::CLUSTER) as u64,
        used: (used * mcl_recover::made_up::CLUSTER) as u64,
        removable,
    };
    vec![
        drive('E', "Photos", Fs::Ntfs, false),
        drive('F', "Stick", Fs::Fat32, true),
        drive('G', "Camera", Fs::ExFat, true),
    ]
}

pub fn open(letter: char) -> io::Result<Box<dyn Image>> {
    let fs = drives().into_iter().find(|d| d.letter == letter);
    image(&harbour(), fs.ok_or(io::ErrorKind::NotFound)?.fs)
}

fn image(m: &Made, fs: Fs) -> io::Result<Box<dyn Image>> {
    Ok(Box::new(Cursor::new(match fs {
        Fs::Ntfs => m.ntfs(),
        Fs::Fat32 => m.fat32(),
        Fs::ExFat => m.exfat(),
    })))
}

/// A drive that takes its time, for the picture of a search that runs.
struct Slow(Cursor<Vec<u8>>);

impl io::Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.0.position() > 100_000 {
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
        self.0.read(buf)
    }
}

impl io::Seek for Slow {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

/// A drive with pictures of a harbour, some of them deleted.
fn harbour() -> Made {
    const HOUR: u64 = 3600 * 10_000_000;
    let mut m = Made::default();
    let photos = m.folder(ROOT, "Photos", false);
    let harbour = m.folder(photos, "Harbour", false);
    let old = m.folder(photos, "Old trips", true);
    let papers = m.folder(ROOT, "Papers", false);
    let sound = m.folder(ROOT, "Sound", true);
    let top = m.folder(ROOT, "$RECYCLE.BIN", false);
    let bin = m.folder(top, "S-1-5-21-1000-1000-1000-1001", false);
    m.file(photos, "Kept.png", files::png(200, 150), false);
    let note = "Before the boat leaves:\r\n\r\n- fill the water tank\r\n- fix the lamp at \
                the stern\r\n- buy rope, 20 m\r\n- ask about the weather on Friday\r\n";
    let text = |n: usize| note.repeat(n).into_bytes();
    let rest = [
        (harbour, "Red boat.png", files::png(220, 160)),
        (harbour, "Red boat, evening.png", files::png(240, 170)),
        (harbour, "Boat 0012.jpg", files::jpeg(61_000)),
        (harbour, "Boat 0013.jpg", files::jpeg(48_000)),
        (harbour, "Boat 0014.jpg", files::jpeg(75_000)),
        (old, "Lighthouse.jpg", files::jpeg(39_000)),
        (old, "Ferry.mp4", files::mp4(420_000)),
        (old, "Map of the coast.pdf", files::pdf()),
        (papers, "Before we leave.txt", text(1)),
        (papers, "Rent 2025.docx", sample("a.docx")),
        (papers, "Letters.zip", sample("a.zip")),
        (papers, "Budget.xlsx", files::noise(16_000)),
        (sound, "Harbour bell.wav", sample("a.wav")),
        (sound, "Gulls.mp3", files::noise(90_000)),
        (ROOT, "settings.dat", files::noise(700)),
    ];
    for (n, (folder, name, content)) in rest.into_iter().enumerate() {
        let i = m.file(folder, name, content, true);
        m.items[i].changed = CHANGED - (n as u64 * 31 + 5) * HOUR;
    }
    let find = |m: &Made, name: &str| m.items.iter().position(|i| i.name == name).unwrap_or(0);
    // Others have used the place of these since, in part or all.
    let half = m.items[find(&m, "Boat 0013.jpg")].clusters[6..].to_vec();
    let all = m.items[find(&m, "Boat 0014.jpg")].clusters.clone();
    let gulls = m.items[find(&m, "Gulls.mp3")].clusters.clone();
    m.used.extend(half.into_iter().chain(all).chain(gulls));
    let packed = find(&m, "Letters.zip");
    m.items[packed].packed = Some(Packed::Compressed);
    let picture = files::png(180, 180);
    for (n, (path, gone)) in [
        (r"E:\Photos\Harbour\Red boat, small.png", true),
        (r"E:\Photos\Sunset.png", false),
    ]
    .into_iter()
    .enumerate()
    {
        let i = m.binned(bin, path, picture.clone(), gone);
        let when = CHANGED + (n as u64 * 50 + 3) * HOUR;
        m.items[i - 1].content = bin_record(2, path, picture.len() as u64, when);
    }
    // Nothing but its content is left of this one: for the deep scan.
    let lost = m.file(ROOT, "x", files::png(230, 150), true);
    let clusters = m.items[lost].clusters.clone();
    let content = m.items[lost].content.clone();
    m.items.remove(lost);
    m.loose.push((clusters, content));
    m
}

fn sample(name: &str) -> Vec<u8> {
    let all = files::all().into_iter();
    all.filter(|f| f.0 == name)
        .map(|f| f.1)
        .next()
        .unwrap_or_default()
}
