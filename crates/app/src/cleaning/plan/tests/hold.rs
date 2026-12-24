//! The last look at a set before it moves, at real files, with other programs' handles on them.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;

use super::*;
use crate::cleaning::hold::NotHeld;
use crate::win32::tests::lock_bytes;

/// A file that another program has open; `share`: what it lets others do meanwhile.
fn opened(path: &Path, share: u32) -> File {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).share_mode(share);
    options.open(path).unwrap()
}

/// A closed browser's database, and one of its files that is none.
fn browser() -> (World, CleanPlan) {
    let w = World::new(&[r"FileKey1=%AppData%\User Data\Default|*.sqlite;*-wal;*.txt"]);
    w.file(r"User Data\Default\1.sqlite", &database());
    w.file(r"User Data\Default\1.sqlite-wal", b"newest changes");
    w.file(r"User Data\Default\2.txt", b"x");
    let p = w.plan();
    assert_eq!(p.stays, []);
    assert_eq!(p.sets.len(), 2, "{p:?}");
    (w, p)
}

fn at(w: &World, name: &str) -> PathBuf {
    w.data(r"User Data\Default").join(name)
}

/// The set with this file.
fn set<'a>(w: &World, p: &'a CleanPlan, name: &str) -> &'a Together {
    let has = |s: &&Together| s.files.iter().any(|f| f.path == at(w, name));
    p.sets.iter().find(has).unwrap()
}

#[test]
fn a_set_as_the_plan_saw_it_is_held() {
    let (w, p) = browser();
    let (db, single) = (set(&w, &p, "1.sqlite"), set(&w, &p, "2.txt"));
    assert_eq!((db.files.len(), db.database), (2, true));
    assert_eq!((single.files.len(), single.database), (1, false));
    let lock = w.data(r"User Data\lockfile");
    assert_eq!(db.locks, std::slice::from_ref(&lock));
    // A lock file that isn't there isn't made, and what is to move can be opened again.
    let held = db.hold().unwrap();
    assert!(!lock.exists());
    drop(opened(&at(&w, "1.sqlite"), 0));
    drop(held);
    // One that a crash left behind stays held until the last file has moved.
    fs::write(&lock, b"").unwrap();
    for set in [db, single] {
        let held = set.hold().unwrap();
        assert!(File::open(&lock).is_err(), "a browser can't take it now");
        drop(held);
        File::open(&lock).unwrap();
    }
}

#[test]
fn a_browser_that_runs_keeps_the_set() {
    let (w, p) = browser();
    let lock = w.data(r"User Data\lockfile");
    fs::write(&lock, b"").unwrap();
    for name in ["1.sqlite", "2.txt"] {
        // Reading is shared, as Chromium does it.
        let running = opened(&lock, 1);
        assert_eq!(set(&w, &p, name).hold().unwrap_err(), NotHeld::InUse);
        drop(running);
        set(&w, &p, name).hold().unwrap();
    }
}

/// Its lock file comes while the files are looked at, whether it is held already or not yet.
#[test]
fn a_browser_started_meanwhile_keeps_the_set() {
    let (w, p) = browser();
    let lock = w.data(r"User Data\lockfile");
    for held in [true, false] {
        let mut browser = None;
        let set = set(&w, &p, "1.sqlite");
        let r = set.hold_after(|| {
            fs::write(&lock, b"").unwrap();
            browser = held.then(|| opened(&lock, 1));
        });
        assert_eq!(r.unwrap_err(), NotHeld::InUse, "held: {held}");
        drop(browser);
        fs::remove_file(&lock).unwrap();
        set.hold().unwrap();
    }
}

/// All files are held at once: none can be opened by another program between two of them.
#[test]
fn every_file_is_held_while_the_rest_is_looked_at() {
    let (w, p) = browser();
    let held = set(&w, &p, "1.sqlite").hold_after(|| {
        for name in ["1.sqlite", "1.sqlite-wal"] {
            assert!(File::open(at(&w, name)).is_err(), "{name}");
        }
    });
    held.unwrap();
}

/// A program shares its file with everybody and has only locked some bytes, not those at its start:
/// neither its first bytes nor an ordinary opening show it.
#[test]
fn a_file_with_locked_bytes_keeps_the_whole_set() {
    let (w, p) = browser();
    for (locked, name) in [
        ("1.sqlite-wal", "1.sqlite"),
        ("1.sqlite", "1.sqlite"),
        ("2.txt", "2.txt"),
    ] {
        let program = opened(&at(&w, locked), 7);
        lock_bytes(&program, 3, 2);
        File::open(at(&w, locked)).expect("others may open it");
        let r = set(&w, &p, name).hold();
        assert_eq!(r.unwrap_err(), NotHeld::InUse, "{locked}");
        drop(program);
        set(&w, &p, name).hold().unwrap();
    }
}

/// What belongs to the database and came after the plan: a journal, or the folder or a file of the
/// name that Firefox gives a database's large values.
#[test]
fn what_came_since_keeps_the_set() {
    let (w, p) = browser();
    let set = set(&w, &p, "1.sqlite");
    for name in ["1.sqlite-shm", "1.sqlite-journal", "1.files", r"1.files\7"] {
        let path = w.file(&format!(r"User Data\Default\{name}"), b"x");
        assert_eq!(set.hold().unwrap_err(), NotHeld::Changed, "{name}");
        fs::remove_file(path).unwrap();
        let _ = fs::remove_dir(at(&w, "1.files"));
    }
    // An empty one counts too, and what belongs to nothing doesn't.
    fs::create_dir(at(&w, "1.files")).unwrap();
    assert_eq!(set.hold().unwrap_err(), NotHeld::Changed);
    fs::remove_dir(at(&w, "1.files")).unwrap();
    w.file(r"User Data\Default\3.txt", b"x");
    set.hold().unwrap();
}

/// A browser's file named like Firefox's databases, which is none: large values that came beside it
/// are a doubt all the same.
#[test]
fn large_values_beside_a_file_that_is_no_database_keep_it() {
    let w = World::new(&[r"FileKey1=%AppData%\User Data\Default|*.sqlite"]);
    w.file(r"User Data\Default\1.sqlite", b"none yet");
    let p = w.plan();
    let [set] = &p.sets[..] else { panic!("{p:?}") };
    assert!(!set.database);
    set.hold().unwrap();
    fs::create_dir(at(&w, "1.files")).unwrap();
    assert_eq!(set.hold().unwrap_err(), NotHeld::Changed);
}

/// A new file anywhere in a folder that goes whole.
#[test]
fn a_new_file_deep_in_a_store_keeps_it() {
    let w = World::new(&[r"FileKey1=%AppData%\User Data\Default\Service Worker|*.*|RECURSE"]);
    w.file(r"User Data\Default\Service Worker\a\1", b"x");
    let p = w.plan();
    let [set] = &p.sets[..] else { panic!("{p:?}") };
    set.hold().unwrap();
    // An empty folder is nothing that could be missing.
    fs::create_dir_all(at(&w, r"Service Worker\b\c")).unwrap();
    set.hold().unwrap();
    let new = w.file(r"User Data\Default\Service Worker\b\c\2", b"x");
    assert_eq!(set.hold().unwrap_err(), NotHeld::Changed);
    fs::remove_file(new).unwrap();
    // Nobody knows what is behind a link.
    junction(&at(&w, r"Service Worker\link"), &w.data("User Data"));
    assert_eq!(set.hold().unwrap_err(), NotHeld::Changed);
}

#[test]
fn a_changed_or_replaced_file_keeps_the_set() {
    let (w, p) = browser();
    let db = set(&w, &p, "1.sqlite");
    let wal = at(&w, "1.sqlite-wal");
    // Written to, its date as before.
    let date = fs::metadata(&wal).unwrap().modified().unwrap();
    fs::write(&wal, b"even newer changes").unwrap();
    let file = File::options().write(true).open(&wal).unwrap();
    file.set_modified(date).unwrap();
    drop(file);
    assert_eq!(db.hold().unwrap_err(), NotHeld::Changed);
    fs::remove_file(&wal).unwrap();
    assert_eq!(db.hold().unwrap_err(), NotHeld::Changed, "it is gone");
}

/// The same size and dates, and since the plan a database.
#[test]
fn a_file_that_has_become_a_database_stays() {
    let w = World::new(&[r"FileKey1=%AppData%\User Data\Default|*.txt"]);
    let path = w.file(r"User Data\Default\2.txt", &[b'x'; 512]);
    let p = w.plan();
    let [set] = &p.sets[..] else { panic!("{p:?}") };
    set.hold().unwrap();
    let date = fs::metadata(&path).unwrap().modified().unwrap();
    let mut file = File::options().write(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &database()).unwrap();
    file.set_modified(date).unwrap();
    drop(file);
    assert_eq!(set.hold().unwrap_err(), NotHeld::Changed);
}

/// As long as before, and only one of its dates tells: written to, or another file in its place.
#[test]
fn a_file_of_the_same_size_with_another_date_keeps_the_set() {
    use std::os::windows::fs::FileTimesExt;
    let (w, p) = browser();
    let db = set(&w, &p, "1.sqlite");
    let wal = at(&w, "1.sqlite-wal");
    let was = fs::metadata(&wal).unwrap();
    let (created, written) = (was.created().unwrap(), was.modified().unwrap());
    let dates = |created, written| {
        let file = File::options().write(true).open(&wal).unwrap();
        let times = fs::FileTimes::new()
            .set_created(created)
            .set_modified(written);
        file.set_times(times).unwrap();
    };
    let later = Duration::from_secs(1);
    for (now, holds) in [
        ((created, written + later), false),
        ((created + later, written), false),
        ((created, written), true),
    ] {
        dates(now.0, now.1);
        assert_eq!(db.hold().err(), (!holds).then_some(NotHeld::Changed));
    }
}

/// A folder where the browser's lock file should be can't be opened as one.
#[test]
fn a_lock_file_that_cant_be_judged_keeps_the_set() {
    let (w, p) = browser();
    let lock = w.data(r"User Data\lockfile");
    fs::create_dir(&lock).unwrap();
    for name in ["1.sqlite", "2.txt"] {
        assert_eq!(set(&w, &p, name).hold().unwrap_err(), NotHeld::Unknown);
    }
    fs::remove_dir(&lock).unwrap();
    // Or one that comes while the files are looked at.
    let r = set(&w, &p, "2.txt").hold_after(|| fs::create_dir(&lock).unwrap());
    assert_eq!(r.unwrap_err(), NotHeld::Unknown);
    fs::remove_dir(&lock).unwrap();
    set(&w, &p, "1.sqlite").hold().unwrap();
}
