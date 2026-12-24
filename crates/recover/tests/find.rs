//! The same made-up files, deleted on NTFS, FAT32 and exFAT, and what a search says of them.

use std::io::Cursor;

use mcl_recover::made_up::{CHANGED, CLUSTER, FIRST, Made, ROOT, files};
use mcl_recover::{
    Content, Disk, Error, Found, Fs, Origin, Packed, Place, Scan, State, Step, When, Why,
    deep, quick,
};

type Image = Disk<Cursor<Vec<u8>>>;

const ALL: [Fs; 3] = [Fs::Ntfs, Fs::Fat32, Fs::ExFat];

fn image(m: &Made, fs: Fs) -> Image {
    let bytes = match fs {
        Fs::Ntfs => m.ntfs(),
        Fs::Fat32 => m.fat32(),
        Fs::ExFat => m.exfat(),
    };
    Disk::new(Cursor::new(bytes)).unwrap()
}

fn search(m: &Made, fs: Fs) -> (Image, Scan) {
    let mut disk = image(m, fs);
    let scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
    assert_eq!(scan.fs, Some(fs));
    assert!(!scan.stopped && !scan.full, "{fs:?}");
    assert_eq!((scan.damaged, scan.unreadable), (0, 0), "{fs:?}");
    (disk, scan)
}

#[track_caller]
fn file<'a>(scan: &'a Scan, name: &str) -> &'a Found {
    let mut named = scan.files.iter().filter(|f| f.name == name);
    let all = || scan.files.iter().map(|f| &f.name).collect::<Vec<_>>();
    let found = named.next().unwrap_or_else(|| panic!("no {name}: {:?}", all()));
    assert!(named.next().is_none(), "{name} twice");
    found
}

fn content(disk: &mut Image, f: &Found) -> Vec<u8> {
    let mut b = vec![0; f.size as usize + 10];
    let n = f.read(disk, 0, &mut b).unwrap();
    b.truncate(n);
    b
}

#[test]
fn deleted_files_come_back_with_name_folder_size_and_date() {
    let mut m = Made::default();
    let photos = m.folder(ROOT, "Photos", false);
    let old = m.folder(photos, "Old harbour pictures", true);
    m.file(photos, "Kept.png", files::png(10, 10), false);
    let long = "Boat in the harbour, late in the evening (2).png";
    let cases = [
        (ROOT, "Boat.png", files::png(60, 60), "\\"),
        (photos, "Größe 船.jpg", files::jpeg(12_000), "\\Photos"),
        (old, long, files::png(50, 40), "\\Photos\\Old harbour pictures"),
        (old, "Notes.txt", b"A boat, a lamp.".to_vec(), "\\Photos\\Old harbour pictures"),
    ];
    for (folder, name, content, _) in &cases {
        m.file(*folder, name, content.clone(), true);
    }
    for fs in ALL {
        let (mut disk, scan) = search(&m, fs);
        assert_eq!(scan.files.len(), cases.len(), "{fs:?}: only the deleted ones");
        for (_, name, wanted, folder) in &cases {
            let f = file(&scan, name);
            assert_eq!((&*f.folder, f.folder_known), (*folder, true), "{fs:?} {name}");
            assert_eq!(f.size, wanted.len() as u64, "{fs:?} {name}");
            assert_eq!(f.state, State::Excellent, "{fs:?} {name}: {:?}", f.why);
            assert_eq!(f.origin, Origin::Deleted);
            assert_eq!(&content(&mut disk, f), wanted, "{fs:?} {name}");
            // FAT32 counts in steps of two seconds, by the clock on the wall.
            let when = f.changed.unwrap();
            let secs = When::filetime(CHANGED).unwrap().secs;
            assert!(secs - when.secs < 2 && when.utc == (fs != Fs::Fat32), "{fs:?}");
        }
        assert_eq!(file(&scan, "Notes.txt").content, Content::NoKnownKind);
    }
}

/// The rating follows the clusters, and says why.
#[test]
fn what_was_used_again_is_poor_or_lost() {
    let mut m = Made::default();
    let four = files::jpeg(3 * CLUSTER);
    assert_eq!(four.len().div_ceil(CLUSTER), 4);
    let clusters = |m: &Made, i: usize| m.items[i].clusters.clone();
    m.file(ROOT, "Free.jpg", four.clone(), true);
    let part = m.file(ROOT, "Part.jpg", four.clone(), true);
    let all = m.file(ROOT, "All.jpg", four.clone(), true);
    let start = m.file(ROOT, "Start.jpg", four.clone(), true);
    m.file(ROOT, "Zeros.jpg", vec![0; 9000], true);
    m.file(ROOT, "Zeros.dat", vec![0; 9000], true);
    m.file(ROOT, "Other.jpg", files::noise(3000), true);
    m.file(ROOT, "Empty.txt", Vec::new(), true);
    m.used.extend(&clusters(&m, part)[2..]);
    m.used.extend(clusters(&m, all));
    m.used.push(clusters(&m, start)[0]);
    for fs in ALL {
        let (_, scan) = search(&m, fs);
        for (name, wanted) in [
            ("Free.jpg", (State::Excellent, Why::Free)),
            ("Part.jpg", (State::Poor, Why::SomeUsed(2, 4))),
            ("All.jpg", (State::Lost, Why::AllUsed)),
            ("Start.jpg", (State::Poor, Why::SomeUsed(1, 4))),
            ("Zeros.jpg", (State::Lost, Why::Zeros)),
            ("Zeros.dat", (State::Lost, Why::Zeros)),
            ("Other.jpg", (State::Poor, Why::OtherContent)),
            ("Empty.txt", (State::Excellent, Why::Empty)),
        ] {
            let f = file(&scan, name);
            assert_eq!((f.state, f.why), wanted, "{fs:?} {name}");
        }
    }
}

/// A file in parts: NTFS knows the order; exFAT's table may still have it, and the content proves it;
/// FAT32 takes the parts to follow each other, which is wrong here, and says that it can't be sure.
#[test]
fn a_file_in_parts() {
    let mut m = Made::default();
    let photo = files::jpeg(3 * CLUSTER);
    let i = m.file(ROOT, "Parts.jpg", photo.clone(), true);
    m.items[i].clusters = vec![FIRST + 20, FIRST + 21, FIRST + 5, FIRST + 40];
    let text = m.file(ROOT, "Parts.txt", files::noise(2 * CLUSTER), true);
    m.items[text].clusters = vec![FIRST + 60, FIRST + 50];
    for fs in ALL {
        let (mut disk, scan) = search(&m, fs);
        let f = file(&scan, "Parts.jpg");
        let same = content(&mut disk, f) == photo;
        let text = file(&scan, "Parts.txt");
        if fs == Fs::Fat32 {
            assert_eq!((f.state, f.why, same), (State::Poor, Why::Assumed, false));
        } else {
            assert_eq!((f.state, same), (State::Excellent, true), "{fs:?}: {:?}", f.why);
        }
        // Nothing in a text proves the order that exFAT's table still has.
        let sure = fs == Fs::Ntfs;
        assert_eq!(text.state == State::Excellent, sure, "{fs:?}: {:?}", text.why);
    }
}

/// Whatever is called excellent and has a content that could be compared is the file as it was.
#[test]
fn excellent_and_compared_means_whole() {
    let mut m = Made::default();
    let folder = m.folder(ROOT, "Mixed", false);
    let mut were = Vec::new();
    for round in 0..2 {
        for (n, (name, content)) in files::all().into_iter().enumerate() {
            let name = format!("{round}{n}{}", &name[1..]);
            let i = m.file(folder, &name, content.clone(), true);
            if round == 1 {
                let last = *m.items[i].clusters.last().unwrap();
                m.used.push(last);
            }
            were.push((name, content));
        }
    }
    for fs in ALL {
        let (mut disk, scan) = search(&m, fs);
        assert_eq!(scan.files.len(), were.len());
        for (name, content_then) in &were {
            let f = file(&scan, name);
            let excellent = f.state == State::Excellent;
            assert_eq!(excellent, name.starts_with('0'), "{fs:?} {name}: {:?}", f.why);
            if excellent {
                assert_eq!(&content(&mut disk, f), content_then, "{fs:?} {name}");
            }
        }
    }
}

#[test]
fn files_of_the_recycle_bin_have_their_old_names() {
    let mut m = Made::default();
    let top = m.folder(ROOT, "$RECYCLE.BIN", false);
    let bin = m.folder(top, "S-1-5-21-1-2-3-1001", false);
    let photo = files::png(30, 30);
    m.binned(bin, r"E:\Photos\Emptied boat.png", photo.clone(), true);
    m.binned(bin, r"E:\Photos\Kept boat.png", photo.clone(), false);
    // Named alike, but not in the bin.
    m.file(ROOT, "$Report.txt", b"live".to_vec(), false);
    m.file(ROOT, "$Results.txt", b"deleted".to_vec(), true);
    for fs in ALL {
        let (mut disk, scan) = search(&m, fs);
        assert_eq!(scan.files.len(), 3, "{fs:?}");
        for (name, origin, why) in [
            ("Emptied boat.png", Origin::Deleted, Why::Free),
            ("Kept boat.png", Origin::Bin, Why::InBin),
        ] {
            let f = file(&scan, name);
            assert_eq!((f.origin, f.why), (origin, why), "{fs:?} {name}");
            assert_eq!((&*f.folder, f.folder_known), ("\\Photos", true));
            assert_eq!(f.deleted, When::filetime(CHANGED));
            assert_eq!(content(&mut disk, f), photo, "{fs:?} {name}");
        }
        assert_eq!(file(&scan, "$Results.txt").deleted, None);
    }
}

#[test]
fn a_folder_from_the_bin_gives_its_files_their_old_path() {
    let mut m = Made::default();
    let top = m.folder(ROOT, "$Recycle.Bin", false);
    let bin = m.folder(top, "S-1-5-21-1-2-3-1001", false);
    let record = mcl_recover::made_up::bin_record(1, r"E:\Work\Trip", 0, CHANGED);
    m.file(bin, "$IABCDEF", record, true);
    let trip = m.folder(bin, "$RABCDEF", true);
    m.file(trip, "Map.png", files::png(20, 20), true);
    for fs in ALL {
        let (_, scan) = search(&m, fs);
        let f = file(&scan, "Map.png");
        assert_eq!((&*f.folder, f.folder_known), ("\\Work\\Trip", true), "{fs:?}");
        assert_eq!(scan.files.len(), 1, "{fs:?}: the bin's own record isn't listed");
    }
}

#[test]
fn packed_files_are_said_to_be_so() {
    let mut m = Made::default();
    for (name, packed) in [
        ("Small.jpg", Packed::Compressed),
        ("Secret.jpg", Packed::Encrypted),
    ] {
        let i = m.file(ROOT, name, files::jpeg(5000), true);
        m.items[i].packed = Some(packed);
    }
    let (_, scan) = search(&m, Fs::Ntfs);
    for (name, packed) in [
        ("Small.jpg", Packed::Compressed),
        ("Secret.jpg", Packed::Encrypted),
    ] {
        let f = file(&scan, name);
        assert_eq!(f.packed, Some(packed), "{name}");
        assert_eq!((f.state, f.why), (State::Poor, Why::Packed), "{name}");
    }
}

#[test]
fn ntfs_keeps_small_files_in_the_record_and_long_ones_in_several() {
    let mut m = Made::default();
    let note = m.file(ROOT, "Note.txt", b"Water the plants.".to_vec(), true);
    m.items[note].inside = true;
    m.items[note].clusters.clear();
    let photo = files::jpeg(5 * CLUSTER);
    let spread = m.file(ROOT, "Spread.jpg", photo.clone(), true);
    m.items[spread].spread = true;
    m.items[spread].clusters = [9, 3, 4, 30, 20, 21].map(|c| FIRST + 100 + c).to_vec();
    let (mut disk, scan) = search(&m, Fs::Ntfs);
    let f = file(&scan, "Note.txt");
    assert!(matches!(f.place, Place::Record { .. }));
    assert_eq!((f.state, f.why), (State::Excellent, Why::InRecord));
    assert_eq!(content(&mut disk, f), b"Water the plants.");
    let f = file(&scan, "Spread.jpg");
    assert_eq!((f.state, f.why), (State::Excellent, Why::Free));
    assert_eq!(content(&mut disk, f), photo);
}

/// Two deleted files at one place: one of them is gone, and nothing says which.
#[test]
fn files_at_the_same_place_are_both_poor() {
    let mut m = Made::default();
    let new = m.file(ROOT, "New.jpg", files::jpeg(2 * CLUSTER), true);
    let old = m.file(ROOT, "Old.jpg", files::jpeg(2 * CLUSTER), true);
    m.items[old].clusters = m.items[new].clusters.iter().map(|c| c + 1).collect();
    m.file(ROOT, "Alone.jpg", files::jpeg(100), true);
    // One file under two names: moved, then deleted.
    let one = m.file(ROOT, "Before.jpg", files::jpeg(100), true);
    let two = m.file(ROOT, "After.jpg", files::jpeg(100), true);
    m.items[two].clusters = m.items[one].clusters.clone();
    // Their content is written in this order: "Old" lies over "New".
    let (_, scan) = search(&m, Fs::Ntfs);
    for name in ["Alone.jpg", "Before.jpg", "After.jpg"] {
        assert_eq!(file(&scan, name).state, State::Excellent, "{name}");
    }
    assert_eq!(file(&scan, "New.jpg").why, Why::SamePlace);
    assert_ne!(file(&scan, "Old.jpg").state, State::Excellent);
}

/// FAT32's short names lose their first letter; a long name has it still.
#[test]
fn a_short_name_lost_its_first_letter() {
    let mut m = Made::default();
    m.file(ROOT, "BOAT.JPG", files::jpeg(100), true);
    m.file(ROOT, "Lamp.jpg", files::jpeg(100), true);
    let (_, scan) = search(&m, Fs::Fat32);
    assert!(file(&scan, "_OAT.JPG").first_letter_gone);
    assert!(!file(&scan, "Lamp.jpg").first_letter_gone);
    let (_, scan) = search(&m, Fs::Ntfs);
    assert!(!file(&scan, "BOAT.JPG").first_letter_gone);
}

/// The deep scan finds what no record tells of, and nothing a second time.
#[test]
fn the_deep_scan_finds_files_by_their_content() {
    let mut m = Made::default();
    let all = files::all();
    m.file(ROOT, "Listed.jpg", files::jpeg(500), true);
    m.file(ROOT, "Live.jpg", files::jpeg(600), false);
    for (name, content) in &all {
        m.file(ROOT, name, content.clone(), true);
    }
    for fs in ALL {
        let mut bytes = match fs {
            Fs::Ntfs => m.ntfs(),
            Fs::Fat32 => m.fat32(),
            Fs::ExFat => m.exfat(),
        };
        // The records of all but the first two are overwritten.
        let plain = Made {
            items: m.items[..3].to_vec(),
            ..m.clone()
        };
        let without = match fs {
            Fs::Ntfs => plain.ntfs(),
            Fs::Fat32 => plain.fat32(),
            Fs::ExFat => plain.exfat(),
        };
        let heap = bytes.len() - 1024 * CLUSTER;
        let files_from = heap + FIRST as usize * CLUSTER;
        bytes[..files_from].copy_from_slice(&without[..files_from]);
        let mut disk = Disk::new(Cursor::new(bytes)).unwrap();
        let mut scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
        assert_eq!(scan.files.len(), 1, "{fs:?}");
        deep(&mut disk, &mut scan, &mut |_, _, _| true);
        assert!(!scan.stopped);
        let found = &scan.files[1..];
        assert_eq!(found.len(), all.len(), "{fs:?}: {found:#?}");
        for (f, (name, wanted)) in found.iter().zip(&all) {
            assert_eq!(f.origin, Origin::Content);
            assert_eq!(f.name.split_once('.').unwrap().1, &name[2..]);
            assert_eq!(f.state, State::Excellent);
            assert_eq!(&content(&mut disk, f), wanted, "{fs:?} {name}");
        }
    }
}

/// A disk without a file system, as after a quick format to another one gone wrong.
#[test]
fn the_deep_scan_needs_no_file_system() {
    let mut bytes = vec![0; 100 * CLUSTER];
    let photo = files::png(30, 30);
    let at = 7 * 512;
    bytes[at..at + photo.len()].copy_from_slice(&photo);
    let mut disk = Disk::new(Cursor::new(bytes)).unwrap();
    let mut go = |_: Step, _: u64, _: u64| true;
    assert_eq!(quick(&mut disk, &mut go).unwrap_err(), Error::NoFileSystem);
    let mut scan = Scan::default();
    deep(&mut disk, &mut scan, &mut go);
    assert_eq!(scan.files.len(), 1);
    assert_eq!(content(&mut disk, &scan.files[0]), photo);
}

#[test]
fn a_search_stops_when_told_to_and_keeps_what_it_has() {
    let mut m = Made::default();
    m.file(ROOT, "Boat.jpg", files::jpeg(500), true);
    for fs in ALL {
        let mut disk = image(&m, fs);
        // Its records are read, their content isn't compared any more.
        let mut go = |step: Step, _: u64, _: u64| step == Step::Records;
        let scan = quick(&mut disk, &mut go).unwrap();
        assert!(scan.stopped, "{fs:?}");
        assert_eq!(file(&scan, "Boat.jpg").content, Content::NotCompared);
        let mut scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
        deep(&mut disk, &mut scan, &mut |_, _, _| false);
        assert!(scan.stopped && scan.files.len() == 1, "{fs:?}");
    }
}

/// Folders and chains that lead in a circle end; so does a file that says it is far larger than
/// the disk.
#[test]
fn circles_and_giants_end() {
    let mut m = Made::default();
    let folder = m.folder(ROOT, "Round", false);
    m.file(folder, "Boat.txt", files::noise(3 * CLUSTER), true);
    let photo = m.file(ROOT, "Photo.jpg", files::jpeg(3 * CLUSTER), true);
    let mut fat = m.fat32();
    let heap = fat.len() - 1024 * CLUSTER;
    let table = 32 * 512;
    // The folder's chain leads back to itself, and an entry in it names it again.
    let own = m.items[folder].clusters[0] as u32 + 2;
    let at = table + own as usize * 4;
    fat[at..at + 4].copy_from_slice(&own.to_le_bytes());
    let mut disk = Disk::new(Cursor::new(fat.clone())).unwrap();
    let scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
    // Each entry once, however often the chain comes round.
    assert_eq!(scan.files.len(), 2);
    file(&scan, "Boat.txt");
    // The photo's size, the last entry of the root, becomes 4 GB.
    let root = &mut fat[heap..heap + CLUSTER];
    let first = m.items[photo].clusters[0] as u16 + 2;
    let entry = root.chunks_mut(32).find(|e| e[26..28] == first.to_le_bytes()).unwrap();
    entry[28..32].fill(0xFF);
    let mut disk = Disk::new(Cursor::new(fat)).unwrap();
    let scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
    let f = file(&scan, "Photo.jpg");
    assert_eq!((f.size, f.state, f.why), (u64::from(u32::MAX), State::Poor, Why::Damaged));
}
