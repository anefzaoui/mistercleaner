//! Copies go to another drive only, never over a file, and each file's answer is true.

use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use mcl_recover::made_up::{CHANGED, CLUSTER, Made, ROOT, files};
use mcl_recover::restore::{Done, Drive, Drives, Near, Reason, Refused, allowed, restore};
use mcl_recover::{Disk, Found, Packed, Scan, State, When, quick};

/// Every folder is on this drive.
struct On(Option<Drive>);

impl Drives for On {
    fn of(&self, _: &Path) -> Option<Drive> {
        self.0.clone()
    }
}

fn drive(volume: &str, disk: u32) -> Drive {
    Drive {
        volume: volume.into(),
        disks: vec![disk],
    }
}

fn searched() -> Drive {
    drive("Volume{A}", 1)
}

fn elsewhere() -> On {
    On(Some(drive("Volume{B}", 2)))
}

fn made() -> Made {
    let mut m = Made::default();
    m.file(ROOT, "Boat.png", files::png(60, 60), true);
    m.file(ROOT, "Empty.txt", Vec::new(), true);
    let part = m.file(ROOT, "Part.jpg", files::jpeg(3 * CLUSTER), true);
    let lost = m.file(ROOT, "Lost.jpg", files::jpeg(100), true);
    let packed = m.file(ROOT, "Packed.jpg", files::jpeg(100), true);
    m.items[packed].packed = Some(Packed::Compressed);
    let used = [m.items[part].clusters[3], m.items[lost].clusters[0]];
    m.used.extend(used);
    m
}

fn search(m: &Made) -> (Disk<Cursor<Vec<u8>>>, Scan) {
    let mut disk = Disk::new(Cursor::new(m.ntfs())).unwrap();
    let scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
    (disk, scan)
}

fn names(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).unwrap();
    let mut all: Vec<String> = all
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn file<'a>(scan: &'a Scan, name: &str) -> &'a Found {
    scan.files.iter().find(|f| f.name == name).unwrap()
}

#[test]
fn each_file_gets_its_own_true_answer() {
    let (mut disk, scan) = search(&made());
    let dir = tempfile::tempdir().unwrap();
    let names_then = [
        "Boat.png",
        "Empty.txt",
        "Part.jpg",
        "Lost.jpg",
        "Packed.jpg",
    ];
    let files_then: Vec<&Found> = names_then.iter().map(|n| file(&scan, n)).collect();
    let mut last = 0;
    let mut watch = |done: u64, all: u64| {
        assert!(done >= last && done <= all);
        last = done;
        true
    };
    let (from, to) = (searched(), elsewhere());
    let done = restore(&mut disk, &files_then, &from, dir.path(), &to, &mut watch);
    let copied = |i: usize, name: &str, wanted: bool| {
        let Done::Copied { to, doubtful } = &done[i] else {
            panic!("{name}: {:?}", done[i]);
        };
        assert_eq!((to, *doubtful), (&dir.path().join(name), wanted));
        std::fs::read(to).unwrap()
    };
    assert_eq!(copied(0, "Boat.png", false), files::png(60, 60));
    assert_eq!(copied(1, "Empty.txt", false), b"");
    // A part is another file's now: copied, and said so.
    let part = copied(2, "Part.jpg", true);
    let was = files::jpeg(3 * CLUSTER);
    assert_eq!(part.len(), was.len());
    assert_eq!(part[..3 * CLUSTER], was[..3 * CLUSTER]);
    assert!(matches!(done[3], Done::Not(Reason::Lost)));
    assert!(matches!(
        done[4],
        Done::Not(Reason::Packed(Packed::Compressed))
    ));
    assert_eq!(names(dir.path()), ["Boat.png", "Empty.txt", "Part.jpg"]);
    let changed = std::fs::metadata(dir.path().join("Boat.png")).unwrap();
    let since = changed
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH);
    let wanted = When::filetime(CHANGED).unwrap().secs as u64;
    assert_eq!(since.unwrap().as_secs(), wanted);
}

#[test]
fn the_searched_drive_is_refused() {
    let (mut disk, scan) = search(&made());
    let dir = tempfile::tempdir().unwrap();
    let boat = [file(&scan, "Boat.png")];
    let none = drive("", 9);
    for (what, on, wanted) in [
        ("the same", Some(searched()), Refused::SameDrive),
        // Windows writes a volume's name in either case.
        (
            "in capitals",
            Some(drive("VOLUME{A}", 7)),
            Refused::SameDrive,
        ),
        ("not known", None, Refused::UnknownDrive),
        ("without a name", Some(none), Refused::UnknownDrive),
    ] {
        assert_eq!(
            allowed(&searched(), dir.path(), &On(on.clone())),
            Err(wanted),
            "{what}"
        );
        let mut go = |_, _| true;
        let done = restore(&mut disk, &boat, &searched(), dir.path(), &On(on), &mut go);
        let Done::Not(Reason::Refused(why)) = &done[0] else {
            panic!("{what}: {done:?}");
        };
        assert_eq!(*why, wanted, "{what}");
        assert!(names(dir.path()).is_empty(), "{what}");
    }
    let near = On(Some(drive("Volume{B}", 1)));
    assert_eq!(allowed(&searched(), dir.path(), &near), Ok(Near::SameDisk));
    assert_eq!(
        allowed(&searched(), dir.path(), &elsewhere()),
        Ok(Near::Other)
    );
    // Which disk it is on isn't known: the warning too.
    let mut unknown = drive("Volume{B}", 2);
    unknown.disks.clear();
    let answer = allowed(&searched(), dir.path(), &On(Some(unknown)));
    assert_eq!(answer, Ok(Near::SameDisk));
    let unnamed = drive("", 1);
    let answer = allowed(&unnamed, dir.path(), &elsewhere());
    assert_eq!(answer, Err(Refused::UnknownDrive));
}

/// The folder is asked about before every file: one that becomes a way to the searched drive in
/// between gets no more.
#[test]
fn a_folder_that_changes_drives_gets_no_more_files() {
    struct Moves(Cell<u32>);
    impl Drives for Moves {
        fn of(&self, _: &Path) -> Option<Drive> {
            self.0.set(self.0.get() + 1);
            Some(if self.0.get() == 1 {
                drive("Volume{B}", 2)
            } else {
                searched()
            })
        }
    }
    let (mut disk, scan) = search(&made());
    let dir = tempfile::tempdir().unwrap();
    let two = [file(&scan, "Boat.png"), file(&scan, "Empty.txt")];
    let drives = Moves(Cell::new(0));
    let done = restore(
        &mut disk,
        &two,
        &searched(),
        dir.path(),
        &drives,
        &mut |_, _| true,
    );
    assert!(matches!(done[0], Done::Copied { .. }));
    assert!(matches!(
        done[1],
        Done::Not(Reason::Refused(Refused::SameDrive))
    ));
    assert_eq!(names(dir.path()), ["Boat.png"]);
}

#[test]
fn a_file_that_is_there_is_never_overwritten() {
    let (mut disk, scan) = search(&made());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("boat.PNG"), "mine").unwrap();
    std::fs::create_dir(dir.path().join("Empty.txt")).unwrap();
    let boat = file(&scan, "Boat.png");
    let three = [boat, boat, file(&scan, "Empty.txt")];
    let done = restore(
        &mut disk,
        &three,
        &searched(),
        dir.path(),
        &elsewhere(),
        &mut |_, _| true,
    );
    let to = |d: &Done| match d {
        Done::Copied { to, .. } => to.clone(),
        Done::Not(why) => panic!("{why:?}"),
    };
    let all: Vec<PathBuf> = done.iter().map(to).collect();
    assert_eq!(std::fs::read(dir.path().join("boat.PNG")).unwrap(), b"mine");
    // Where names differ by case, the first copy has its plain name.
    if cfg!(windows) {
        let wanted = ["Boat (2).png", "Boat (3).png", "Empty (2).txt"];
        assert_eq!(all, wanted.map(|n| dir.path().join(n)));
    }
    assert_ne!(all[0], all[1]);
    for to in &all[..2] {
        assert_eq!(std::fs::read(to).unwrap(), files::png(60, 60));
    }
}

/// A disk that fails wherever byte `.1` is asked for.
struct Bad(Cursor<Vec<u8>>, u64);

impl Read for Bad {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let at = self.0.position();
        if (at..at + buf.len() as u64).contains(&self.1) {
            return Err(io::Error::other("bad sector"));
        }
        self.0.read(buf)
    }
}

impl Seek for Bad {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
    }
}

#[test]
fn what_fails_or_is_stopped_leaves_nothing() {
    let mut m = Made::default();
    // Larger than what is copied at once: both end in the middle.
    let i = m.file(ROOT, "Film.mp4", files::mp4(2_500_000), true);
    m.file(ROOT, "Boat.png", files::png(60, 60), true);
    let bad = m.items[i].clusters[500] * CLUSTER as u64;
    let mut disk = Disk::new(Bad(Cursor::new(m.ntfs()), bad)).unwrap();
    let scan = quick(&mut disk, &mut |_, _, _| true).unwrap();
    let film = file(&scan, "Film.mp4");
    assert_eq!(film.state, State::Fair);
    let dir = tempfile::tempdir().unwrap();
    let two = [film, file(&scan, "Boat.png")];
    let done = restore(
        &mut disk,
        &two,
        &searched(),
        dir.path(),
        &elsewhere(),
        &mut |_, _| true,
    );
    assert!(matches!(done[0], Done::Not(Reason::Read(_))), "{done:?}");
    // One that can't be read doesn't stop the others.
    assert!(matches!(done[1], Done::Copied { .. }), "{done:?}");
    assert_eq!(names(dir.path()), ["Boat.png"]);

    let (mut disk, scan) = search(&m);
    let dir = tempfile::tempdir().unwrap();
    let two = [file(&scan, "Film.mp4"), file(&scan, "Boat.png")];
    let mut watch = |done: u64, _: u64| done == 0;
    let done = restore(
        &mut disk,
        &two,
        &searched(),
        dir.path(),
        &elsewhere(),
        &mut watch,
    );
    assert!(
        done.iter().all(|d| matches!(d, Done::Not(Reason::Stopped))),
        "{done:?}"
    );
    assert!(names(dir.path()).is_empty());
}

#[test]
fn a_folder_that_isnt_there_is_said() {
    let (mut disk, scan) = search(&made());
    let dir = tempfile::tempdir().unwrap();
    let none = dir.path().join("none");
    let boat = [file(&scan, "Boat.png")];
    let done = restore(
        &mut disk,
        &boat,
        &searched(),
        &none,
        &elsewhere(),
        &mut |_, _| true,
    );
    assert!(matches!(done[0], Done::Not(Reason::Write(_))), "{done:?}");
    assert!(!none.exists());
}
