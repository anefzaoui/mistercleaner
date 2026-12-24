//! The store's tests, on temporary folders only. Several are adapted from Mister Download
//! Manager's `store.rs` tests (GPL-3.0-or-later).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::*;
use crate::file::{backup_path, generation_path};

mod carry;
mod newer;
mod ticks;

/// Writes only when told to ([`Store::flush`], or the store going).
const PATIENT: Timing = Timing {
    settle: Duration::from_secs(600),
    longest: Duration::from_secs(600),
};

fn settings_at(dir: &Path) -> Store<Settings> {
    Store::open_timed(dir, PATIENT)
}

/// Save `settings` with `last_section` = `n` and wait for it.
fn save_n(dir: &Path, n: u32) {
    let mut s = settings_at(dir);
    s.edit(|s| s.last_section = Some(format!("section {n}")))
        .unwrap();
    assert!(s.flush(None));
    assert_eq!(s.outcome(), Some(Ok(())));
}

fn section_in(p: &Path) -> Option<String> {
    file::decode::<Settings>(&std::fs::read(p).ok()?)?.last_section
}

fn n(k: u32) -> Option<String> {
    Some(format!("section {k}"))
}

/// `written` has every key of `expected`, with its value. A key added to the settings later is
/// written too, and is none of the caller's business.
#[track_caller]
fn assert_holds(written: &serde_json::Value, expected: &serde_json::Value) {
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(written.get(key), Some(value), "{key} in {written}");
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn corrupt_copies(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().contains(".corrupt-"))
        .collect();
    found.sort();
    found
}

/// Pretend `.1.bak` was written `age` ago.
fn age_generation(p: &Path, age: Duration) {
    let f = std::fs::File::options()
        .write(true)
        .open(generation_path(p, 1))
        .unwrap();
    f.set_modified(std::time::SystemTime::now() - age).unwrap();
}

// ---- Settings ----

#[test]
fn the_defaults() {
    let s = Settings::default();
    assert_eq!(s.version, Settings::VERSION);
    assert_eq!(s.language, None, "Windows' language");
    assert!(s.check_updates_at_start);
    assert_eq!(s.last_section, None);
    assert!(s.extra.is_empty());
}

#[test]
fn a_first_start_has_the_defaults_and_writes_nothing_until_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let s = settings_at(dir.path());
    assert_eq!(s.get(), &Settings::default());
    assert_eq!(
        s.report(),
        &LoadReport {
            source: Source::Defaults,
            set_aside: Vec::new(),
            read_only: false,
            first_start: true,
            marked_read_only: false,
            renamed: None,
            unsaved: false,
        }
    );
    drop(s);
    assert!(
        names_in(dir.path()).is_empty(),
        "nothing changed, nothing written"
    );
}

#[test]
fn an_empty_object_reads_as_the_defaults_and_a_bom_is_tolerated() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    std::fs::write(&p, b"\xef\xbb\xbf{}").unwrap();
    let s = settings_at(dir.path());
    assert_eq!(s.report().source, Source::File);
    assert!(!s.report().first_start);
    assert_eq!(s.get(), &Settings::default());
}

#[test]
fn a_change_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut s = settings_at(dir.path());
        s.get_mut().language = Some("de".into());
        s.get_mut().check_updates_at_start = false;
        s.commit().unwrap();
        // Dropped without a flush: what is waiting is written as the store goes.
    }
    let s = settings_at(dir.path());
    assert_eq!(s.report().source, Source::File);
    assert_eq!(s.get().language.as_deref(), Some("de"));
    assert!(!s.get().check_updates_at_start);
}

// ---- Damaged files ----

#[test]
fn a_damaged_file_is_set_aside_and_the_defaults_used() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let damaged = b"{ \"language\": \"de\", \"check_upd".to_vec();
    std::fs::write(&p, &damaged).unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.get(), &Settings::default());
    let report = s.report().clone();
    assert_eq!(report.source, Source::Defaults);
    assert!(!report.read_only && !report.first_start);
    assert_eq!(report.set_aside.len(), 1, "{report:?}");
    assert_eq!(std::fs::read(&report.set_aside[0]).unwrap(), damaged);
    // Saving writes a new file; the damaged copy stays as it was.
    s.edit(|s| s.language = Some("fr".into())).unwrap();
    assert!(s.flush(None));
    assert_eq!(s.outcome(), Some(Ok(())));
    assert_eq!(std::fs::read(&report.set_aside[0]).unwrap(), damaged);
    assert_eq!(corrupt_copies(dir.path()), report.set_aside);
}

#[test]
fn a_second_damaged_file_never_overwrites_the_first_copy() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    std::fs::write(&p, b"first damage").unwrap();
    drop(settings_at(dir.path()));
    std::fs::write(&p, b"second damage").unwrap();
    drop(settings_at(dir.path()));
    let copies = corrupt_copies(dir.path());
    assert_eq!(copies.len(), 2, "{copies:?}");
    let mut held: Vec<Vec<u8>> = copies.iter().map(|c| std::fs::read(c).unwrap()).collect();
    held.sort();
    assert_eq!(held, [b"first damage".to_vec(), b"second damage".to_vec()]);
}

#[test]
fn a_damaged_file_falls_back_to_the_previous_generation() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 7);
    save_n(dir.path(), 9);
    assert_eq!(settings_at(dir.path()).get().last_section, n(9));
    std::fs::write(&p, b"{ not json").unwrap();
    let s = settings_at(dir.path());
    assert_eq!(
        s.get().last_section,
        n(7),
        "the backup holds the file before the last save"
    );
    assert_eq!(s.report().source, Source::Backup(backup_path(&p)));
    assert_eq!(
        corrupt_copies(dir.path()).len(),
        1,
        "damaged file set aside"
    );
}

#[test]
fn loading_falls_back_through_the_generations() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 1);
    save_n(dir.path(), 2);
    std::fs::write(&p, b"broken").unwrap();
    std::fs::write(backup_path(&p), b"broken too").unwrap();
    let s = settings_at(dir.path());
    assert_eq!(s.get().last_section, n(1), "from .1.bak");
    assert_eq!(s.report().source, Source::Backup(generation_path(&p, 1)));
    // Both damaged copies are kept aside: the next saves rotate the backups over their names.
    assert_eq!(s.report().set_aside.len(), 2, "{:?}", s.report());
    assert!(
        s.report()
            .set_aside
            .iter()
            .any(|a| a.to_string_lossy().ends_with(".gen0.bak"))
    );
}

#[test]
fn a_value_of_the_wrong_kind_counts_as_damaged() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    std::fs::write(&p, br#"{ "version": 1, "check_updates_at_start": "yes" }"#).unwrap();
    let s = settings_at(dir.path());
    assert_eq!(s.get(), &Settings::default());
    assert_eq!(s.report().set_aside.len(), 1);
}

#[test]
fn an_unreadable_file_is_never_saved_over() {
    let dir = tempfile::tempdir().unwrap();
    // A folder where the file should be: it is there, but reading it fails.
    let p = dir.path().join(Settings::FILE);
    std::fs::create_dir(&p).unwrap();
    let mut s = settings_at(dir.path());
    assert!(s.report().read_only);
    assert!(s.edit(|s| s.language = Some("de".into())).is_err());
    assert!(s.flush(Some(Instant::now() + Duration::from_secs(10))));
    drop(s);
    assert!(p.is_dir());
    assert_eq!(names_in(dir.path()), [Settings::FILE]);
}

/// A file another program holds for a moment at start (a scanner, an indexer) is read once it
/// lets go, not taken as unreadable for the whole session.
#[test]
fn a_file_held_for_a_moment_at_start_is_read_once_it_is_let_go() {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(Settings::FILE);
        save_n(dir.path(), 1);
        // Shared with no one: every read fails with a sharing violation while it is held.
        let held = std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&p)
            .unwrap();
        assert!(std::fs::read(&p).is_err());
        let let_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        let s = settings_at(dir.path());
        let_go.join().unwrap();
        assert_eq!(s.report().source, Source::File);
        assert!(!s.report().read_only);
        assert_eq!(s.get().last_section, n(1));
    }
}

/// Held for longer than the retries: unreadable, read-only for the session, its backup used.
#[test]
fn a_file_held_through_every_retry_is_never_saved_over() {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(Settings::FILE);
        save_n(dir.path(), 1);
        save_n(dir.path(), 2);
        let held = std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&p)
            .unwrap();
        let start = Instant::now();
        let mut s = settings_at(dir.path());
        assert!(
            start.elapsed() >= Duration::from_millis(500),
            "tried again first"
        );
        assert!(s.report().read_only);
        assert_eq!(s.report().source, Source::Backup(backup_path(&p)));
        assert_eq!(s.get().last_section, n(1));
        assert!(s.edit(|s| s.last_section = n(3)).is_err());
        drop(s);
        drop(held);
        assert_eq!(section_in(&p), n(2), "never saved over");
    }
}

#[test]
fn a_damaged_file_held_open_is_copied_aside_and_never_saved_over_while_it_is_the_only_copy() {
    // A held-open file Windows won't rename is copied aside instead (MDM's test, without its
    // keychain). Elsewhere a rename of an open file succeeds: nothing to test.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(Settings::FILE);
        std::fs::write(&p, b"damaged, held").unwrap();
        // Read and written by others meanwhile, but neither renamed nor deleted.
        let held = std::fs::File::options()
            .read(true)
            .share_mode(0x1 | 0x2)
            .open(&p)
            .unwrap();
        assert!(std::fs::rename(&p, dir.path().join("moved")).is_err());
        let mut s = settings_at(dir.path());
        drop(held);
        let aside = corrupt_copies(dir.path());
        assert_eq!(aside.len(), 1, "{aside:?}");
        assert_eq!(std::fs::read(&aside[0]).unwrap(), b"damaged, held");
        assert!(
            !s.report().read_only,
            "a copy is kept: the file may be replaced"
        );
        s.edit(|s| s.language = Some("de".into())).unwrap();
        assert!(s.flush(None));
        assert_eq!(s.outcome(), Some(Ok(())));
        assert_eq!(std::fs::read(&aside[0]).unwrap(), b"damaged, held");
        // The damaged file, read before the save, is refused as a backup.
        assert!(!backup_path(&p).exists());
        assert_eq!(section_in(&p), None);
        assert_eq!(
            settings_at(dir.path()).get().language.as_deref(),
            Some("de")
        );
    }
}

// ---- Backups ----

#[test]
fn older_generations_rotate_at_most_every_ten_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 1);
    save_n(dir.path(), 2); // .bak = 1, .1 = 1
    save_n(dir.path(), 3); // too soon: .1 stays 1
    assert_eq!(section_in(&generation_path(&p, 1)), n(1));
    assert_eq!(section_in(&backup_path(&p)), n(2));
    assert!(!generation_path(&p, 2).exists());
    age_generation(&p, Duration::from_secs(11 * 60));
    save_n(dir.path(), 4); // .1 = 3, .2 = 1
    assert_eq!(section_in(&p), n(4));
    assert_eq!(section_in(&backup_path(&p)), n(3));
    assert_eq!(section_in(&generation_path(&p, 1)), n(3));
    assert_eq!(section_in(&generation_path(&p, 2)), n(1));
}

/// Whether the file changed since `.1.bak` was written is told from what this store wrote there,
/// not by reading it again; after a start, before it has written one, by reading it.
#[test]
fn the_older_backup_is_compared_without_reading_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let (g1, g2) = (generation_path(&p, 1), generation_path(&p, 2));
    let mut s = settings_at(dir.path());
    for k in [1, 2] {
        s.edit(|s| s.last_section = n(k)).unwrap();
        assert!(s.flush(None));
    }
    // .1 = 1. What is in `.1.bak` now reads as the file as it is: it isn't read, so it is rotated.
    std::fs::copy(&p, &g1).unwrap();
    age_generation(&p, Duration::from_secs(11 * 60));
    s.edit(|s| s.last_section = n(3)).unwrap();
    assert!(s.flush(None));
    drop(s);
    assert_eq!(section_in(&g2), n(2), "rotated");
    assert_eq!(section_in(&g1), n(2));
    // After a start, nothing written to it yet: read, the same file, so not rotated.
    std::fs::remove_file(&g2).unwrap();
    std::fs::copy(&p, &g1).unwrap();
    age_generation(&p, Duration::from_secs(11 * 60));
    save_n(dir.path(), 4);
    assert!(!g2.exists(), "not rotated");
}

#[test]
fn saving_backs_up_the_last_written_file_without_reading_it() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let mut s = settings_at(dir.path());
    s.edit(|s| s.last_section = n(1)).unwrap();
    assert!(s.flush(None));
    s.edit(|s| s.last_section = n(2)).unwrap();
    assert!(s.flush(None));
    // Damaged behind the store's back: the backup is made from what it wrote.
    std::fs::write(&p, b"{ not settings").unwrap();
    s.edit(|s| s.last_section = n(3)).unwrap();
    assert!(s.flush(None));
    assert_eq!(section_in(&backup_path(&p)), n(2));
}

#[test]
fn a_damaged_file_never_replaces_a_good_backup() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 3);
    save_n(dir.path(), 4);
    let first = settings_at(dir.path());
    // Damaged after the first store read it, as by another program.
    std::fs::write(&p, b"garbage").unwrap();
    drop(first);
    let mut s = settings_at(dir.path());
    // The damaged file set aside, `.bak` (3) used...
    assert_eq!(s.get().last_section, n(3));
    s.edit(|s| s.last_section = n(5)).unwrap();
    assert!(s.flush(None));
    // ...and its save, with nothing remembered and no file, kept `.bak` as it was.
    assert_eq!(section_in(&backup_path(&p)), n(3));
    assert_eq!(section_in(&p), n(5));
}

// ---- Versions and unknown keys ----

/// A document in its second format: `color` was `colour` in format 1, and format 1 wrote
/// `size` in kilobytes, now bytes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Two {
    version: u32,
    color: String,
    size: u64,
    #[serde(flatten)]
    extra: Object,
}

impl Default for Two {
    fn default() -> Self {
        Two {
            version: Two::VERSION,
            color: "blue".into(),
            size: 0,
            extra: Object::new(),
        }
    }
}

impl Document for Two {
    const FILE: &'static str = "two.json";
    const VERSION: u32 = 2;

    fn migrate(json: &mut Object, from: u32) {
        if from < 2 {
            if let Some(c) = json.remove("colour") {
                json.insert("color".into(), c);
            }
            if let Some(kb) = json.get("size").and_then(|s| s.as_u64()) {
                json.insert("size".into(), (kb * 1024).into());
            }
        }
    }
}

#[test]
fn a_version_1_file_is_migrated_and_kept_as_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Two::FILE);
    let v1 = br#"{ "version": 1, "colour": "red", "size": 3, "later": [1, 2] }"#;
    std::fs::write(&p, v1).unwrap();
    let mut s: Store<Two> = Store::open_timed(dir.path(), PATIENT);
    assert_eq!(s.report().source, Source::File);
    assert_eq!(s.get().version, 2);
    assert_eq!(s.get().color, "red");
    assert_eq!(s.get().size, 3 * 1024);
    assert!(!s.get().extra.contains_key("colour"));
    assert_eq!(s.get().extra["later"], serde_json::json!([1, 2]));
    s.edit(|t| t.color = "green".into()).unwrap();
    assert!(s.flush(None));
    drop(s);
    let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    assert_eq!(
        written,
        serde_json::json!({ "version": 2, "color": "green", "size": 3072, "later": [1, 2] })
    );
    assert_eq!(
        std::fs::read(backup_path(&p)).unwrap(),
        v1,
        "the v1 file kept"
    );
    // Read again: format 2 now, not migrated twice.
    let s: Store<Two> = Store::open_timed(dir.path(), PATIENT);
    assert_eq!(s.get().size, 3072);
}

#[test]
fn a_file_without_a_version_is_migrated_from_0() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(Two::FILE), br#"{ "colour": "red" }"#).unwrap();
    let s: Store<Two> = Store::open_timed(dir.path(), PATIENT);
    assert_eq!((s.get().version, s.get().color.as_str()), (2, "red"));
}

#[test]
fn a_newer_versions_file_keeps_its_number_and_its_keys() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let newer = Settings::VERSION + 1;
    std::fs::write(
        &p,
        format!(r#"{{ "version": {newer}, "language": "ar", "scan_depth": 3 }}"#),
    )
    .unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.get().version, newer);
    s.edit(|s| s.last_section = Some("registry".into()))
        .unwrap();
    assert!(s.flush(None));
    let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    assert_eq!(written["version"], newer);
    assert_eq!(written["scan_depth"], 3);
    assert_eq!(written["language"], "ar");
}

#[test]
fn unknown_keys_survive_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    std::fs::write(
        &p,
        br#"{
  "version": 1,
  "language": "de",
  "a_newer_setting": { "nested": [true, null, 1.5], "name": "x" },
  "another": "kept"
}"#,
    )
    .unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.get().extra.len(), 2);
    s.edit(|s| s.check_updates_at_start = false).unwrap();
    assert!(s.flush(None));
    drop(s);
    let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
    assert_holds(
        &written,
        &serde_json::json!({
            "version": 1,
            "language": "de",
            "check_updates_at_start": false,
            "a_newer_setting": { "nested": [true, null, 1.5], "name": "x" },
            "another": "kept"
        }),
    );
}

// ---- Crashes mid-write ----

/// The real file system, but a step of the write can fail, never return or be held.
#[derive(Default)]
struct Faulty {
    fail_sync: bool,
    /// Where a failing flush leaves a folder.
    in_the_way: Option<PathBuf>,
    die_at_rename: bool,
    hold_after_rename: Option<Hold>,
}

/// Says when the new file is in place, then holds the writer until it is told to go on (or the
/// test is over).
struct Hold {
    in_place: mpsc::Sender<()>,
    go_on: Mutex<mpsc::Receiver<()>>,
}

impl craft_atomic::AtomicFs for Faulty {
    fn create_new(
        &self,
        path: &Path,
        permissions: craft_atomic::NewFilePermissions,
    ) -> io::Result<std::fs::File> {
        craft_atomic::RealFs.create_new(path, permissions)
    }
    fn sync(&self, file: &std::fs::File) -> io::Result<()> {
        if let Some(p) = &self.in_the_way {
            std::fs::create_dir(p)?;
            std::fs::write(p.join("x"), b"x")?;
        }
        if self.fail_sync {
            return Err(io::Error::other("the disk went away"));
        }
        craft_atomic::RealFs.sync(file)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.die_at_rename {
            // The process ends here: nothing after this line runs, no clean-up either.
            panic!("killed before the rename");
        }
        craft_atomic::RealFs.rename(from, to)?;
        if let Some(hold) = &self.hold_after_rename {
            let _ = hold.in_place.send(());
            let _ = hold.go_on.lock().unwrap().recv();
        }
        Ok(())
    }
    fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
        craft_atomic::RealFs.hard_link(from, to)
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        craft_atomic::RealFs.remove(path)
    }
    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        craft_atomic::RealFs.sync_dir(dir)
    }
    fn set_permissions(&self, file: &std::fs::File, perms: std::fs::Permissions) -> io::Result<()> {
        craft_atomic::RealFs.set_permissions(file, perms)
    }
    #[cfg(unix)]
    fn set_group(&self, file: &std::fs::File, gid: u32) -> io::Result<()> {
        craft_atomic::RealFs.set_group(file, gid)
    }
}

#[test]
fn a_write_that_fails_midway_keeps_the_last_good_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 1);
    let good = std::fs::read(&p).unwrap();
    let faulty = Faulty {
        fail_sync: true,
        ..Faulty::default()
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
    s.edit(|s| s.last_section = n(2)).unwrap();
    assert!(s.flush(None));
    let outcome = s.outcome().unwrap().unwrap_err();
    assert!(outcome.contains("the disk went away"), "{outcome}");
    assert_eq!(s.writes(), 0);
    assert_eq!(std::fs::read(&p).unwrap(), good, "the last good file");
    assert!(
        !names_in(dir.path())
            .iter()
            .any(|n| n.ends_with(".craft_tmp")),
        "the half-written file removed: {:?}",
        names_in(dir.path())
    );
    drop(s);
    assert_eq!(settings_at(dir.path()).get().last_section, n(1));
}

/// A save that never worked is said at each start until the person has seen it, or something is
/// saved; one that worked leaves nothing.
#[test]
fn a_change_that_was_never_saved_is_said_until_it_is_seen() {
    for seen in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(Settings::FILE);
        save_n(dir.path(), 1);
        let faulty = Faulty {
            fail_sync: true,
            ..Faulty::default()
        };
        let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
        s.edit(|s| s.language = Some("de".into())).unwrap();
        assert!(!s.close(Duration::from_secs(60)), "it can't be saved");
        for _ in 0..2 {
            let said = settings_at(dir.path()).report().notice(&p);
            let said = said.expect("nothing said");
            assert!(said.contains("before your last change"), "{said}");
        }
        if seen {
            let mut s = settings_at(dir.path());
            s.loss_seen();
            assert!(s.close(Duration::from_secs(60)));
        } else {
            save_n(dir.path(), 3);
        }
        assert_eq!(settings_at(dir.path()).report().notice(&p), None);
        let names = names_in(dir.path());
        assert!(!names.iter().any(|n| n.ends_with(".unsaved")), "{names:?}");
    }
}

/// A mark cut off as it was written tells of a loss all the same; one that says what the file holds
/// doesn't, and goes.
#[test]
fn a_mark_is_read_as_what_it_says() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 1);
    let mark = dir.path().join("settings.json.unsaved");
    let holds = format!("{:016x}", mark::of(settings_at(dir.path()).get()));
    for (says, lost) in [("", true), ("12", true), (holds.as_str(), false)] {
        std::fs::write(&mark, says).unwrap();
        let s = settings_at(dir.path());
        assert_eq!(s.report().notice(&p).is_some(), lost, "{says:?}");
        assert!(s.close(Duration::from_secs(60)));
        assert_eq!(mark.exists(), lost, "{says:?}");
    }
}

/// What a start says if the program ends right now, its folder `dir` as it is.
fn said_after_an_end_now(dir: &Path) -> Option<String> {
    let copy = tempfile::tempdir().unwrap();
    for name in names_in(dir) {
        // One that goes meanwhile was going.
        let _ = std::fs::copy(dir.join(&name), copy.path().join(&name));
    }
    let s = settings_at(copy.path());
    s.report().notice(s.path())
}

/// A second change made while the first is being saved: once the first is on the disk, the second
/// still waits, and a program that ends then has lost it. (Only that wait is an hour long.)
#[test]
fn a_change_made_during_a_save_is_said_when_the_program_ends_before_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let never = Duration::from_secs(3600);
    let timing = Timing {
        settle: never,
        longest: never,
    };
    let (began, has_begun) = mpsc::channel();
    let (go, may_go) = mpsc::channel::<()>();
    let may_go = Mutex::new(may_go);
    let mut s: Store<Settings> = Store::open_held(dir.path(), timing, move || {
        let _ = began.send(());
        // Once `go` is dropped, a write isn't held any more.
        let _ = may_go.lock().unwrap().recv();
    });
    let hang = Duration::from_secs(60);
    s.edit(|s| s.language = Some("de".into())).unwrap();
    assert!(!s.last_call().save(Duration::ZERO), "no time to wait");
    has_begun.recv_timeout(hang).unwrap();
    s.edit(|s| s.language = Some("ar".into())).unwrap();
    drop(go);
    let end = Instant::now() + hang;
    while s.writes() < 1 {
        assert!(Instant::now() < end, "the first change never saved");
        std::thread::sleep(Duration::from_millis(5));
    }
    let said = loop {
        let said = said_after_an_end_now(dir.path());
        if said.is_some() || Instant::now() >= end {
            break said;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(s.writes(), 1, "the second change was saved");
    let said = said.expect("the second change is lost without a word");
    assert!(said.contains("before your last change"), "{said}");
}

/// The program ends once the change is in the file, before anything else is done: nothing is lost,
/// and nothing said.
#[test]
fn a_change_that_is_in_the_file_is_never_said_to_be_missing() {
    let dir = tempfile::tempdir().unwrap();
    let (in_place, is_in_place) = mpsc::channel();
    let (go, may_go) = mpsc::channel();
    let faulty = Faulty {
        hold_after_rename: Some(Hold {
            in_place,
            go_on: Mutex::new(may_go),
        }),
        ..Faulty::default()
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
    s.edit(|s| s.language = Some("de".into())).unwrap();
    assert!(!s.last_call().save(Duration::ZERO), "no time to wait");
    is_in_place.recv_timeout(Duration::from_secs(60)).unwrap();
    // The mark has a thread of its own: once it is whole.
    let end = Instant::now() + Duration::from_secs(60);
    let mark = dir.path().join("settings.json.unsaved");
    while std::fs::metadata(&mark).map_or(0, |m| m.len()) != 16 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    let said = said_after_an_end_now(dir.path());
    drop(go);
    assert_eq!(said, None);
}

/// The section last gone to is saved too, but nobody set it: it goes without a word.
#[test]
fn a_section_that_was_never_saved_is_not_said() {
    let dir = tempfile::tempdir().unwrap();
    save_n(dir.path(), 1);
    let faulty = Faulty {
        fail_sync: true,
        ..Faulty::default()
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
    s.edit(|s| s.last_section = n(2)).unwrap();
    assert!(!s.close(Duration::from_secs(60)), "it can't be saved");
    assert_eq!(said_after_an_end_now(dir.path()), None);
}

/// The last save failed and nobody has looked at how it went: closing tries it once more.
#[test]
fn a_save_that_failed_is_tried_again_as_the_store_closes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    std::fs::write(&dir, b"in the way").unwrap();
    let mut s = settings_at(&dir);
    s.edit(|s| s.last_section = n(1)).unwrap();
    assert!(s.flush(None));
    std::fs::remove_file(&dir).unwrap();
    assert!(s.close(Duration::from_secs(60)));
    assert_eq!(section_in(&dir.join(Settings::FILE)), n(1));
}

#[test]
fn a_process_killed_mid_write_leaves_the_last_good_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    save_n(dir.path(), 1);
    save_n(dir.path(), 2);
    let good = std::fs::read(&p).unwrap();
    // The write itself, on this thread, dying where a crash or a power cut would hurt most: the
    // new content written and flushed, not yet in place.
    let mut disk = file::Disk::new::<Settings>(
        Some(good.clone()),
        false,
        Box::new(Faulty {
            die_at_rename: true,
            ..Faulty::default()
        }),
    );
    let new = file::encode(&Settings {
        last_section: n(3),
        ..Settings::default()
    })
    .unwrap();
    let died = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        file::write(&p, &new, &mut disk)
    }));
    assert!(died.is_err());
    assert_eq!(std::fs::read(&p).unwrap(), good, "the last good file");
    let left: Vec<String> = names_in(dir.path())
        .into_iter()
        .filter(|n| n.ends_with(".craft_tmp"))
        .collect();
    assert_eq!(left.len(), 1, "the staging file a crash leaves");
    // The next start reads the last good file, and the leftover is the app's to sweep
    // (craft_atomic::sweep_temp_files on the data folder at start).
    let s = settings_at(dir.path());
    assert_eq!(s.report().source, Source::File);
    assert_eq!(s.get().last_section, n(2));
    assert!(s.report().set_aside.is_empty());
}

// ---- The writer thread ----

#[test]
fn many_quick_changes_are_written_once() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let mut s = settings_at(dir.path());
    for k in 0..1000 {
        s.edit(|s| s.last_section = n(k)).unwrap();
    }
    // A commit with nothing changed hands nothing over.
    for _ in 0..1000 {
        s.commit().unwrap();
    }
    assert!(s.flush(None));
    assert_eq!(s.writes(), 1);
    assert_eq!(section_in(&p), n(999));
    assert!(!backup_path(&p).exists(), "nothing before it to back up");
}

#[test]
fn changes_settle_before_they_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let timing = Timing {
        settle: Duration::from_secs(1),
        longest: Duration::from_secs(600),
    };
    let mut s: Store<Settings> = Store::open_timed(dir.path(), timing);
    for k in 0..20 {
        s.edit(|s| s.last_section = n(k)).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    // Written by itself once quiet, without a flush: the last change, in far fewer writes than
    // changes (one, unless a busy computer held this thread for a whole second between two).
    // The saver says when it is done: the file shows the change before the write is counted.
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(s.saver.wait_until_idle(deadline), "never written");
    assert_eq!(section_in(&p), n(19));
    assert!((1..20).contains(&s.writes()), "{}", s.writes());
}

/// The file shows a change before the write is counted and its outcome known: the saver doesn't
/// hold its lock while it writes. So the file can't tell that the saver is done (#123).
#[test]
fn a_write_is_counted_after_its_file_is_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let (in_place, placed) = mpsc::channel();
    let (let_go, go_on) = mpsc::channel();
    let held = Faulty {
        hold_after_rename: Some(Hold {
            in_place,
            go_on: Mutex::new(go_on),
        }),
        ..Faulty::default()
    };
    let at_once = Timing {
        settle: Duration::ZERO,
        longest: Duration::ZERO,
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), at_once, Box::new(held));
    s.edit(|s| s.last_section = n(1)).unwrap();
    placed.recv_timeout(Duration::from_secs(60)).unwrap();
    assert_eq!(section_in(&p), n(1), "in place");
    assert_eq!(s.writes(), 0, "not counted yet");
    assert_eq!(s.outcome(), None);
    assert!(!s.saver.wait_until_idle(Instant::now()), "still writing");
    let_go.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(s.saver.wait_until_idle(deadline), "never done");
    assert_eq!(s.writes(), 1);
    assert_eq!(s.outcome(), Some(Ok(())));
}

/// Changes that never stop for `settle` are still written, `longest` after the first.
#[test]
fn changes_that_never_settle_are_written_within_the_longest_wait() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let timing = Timing {
        settle: Duration::from_secs(600),
        longest: Duration::from_millis(200),
    };
    let mut s: Store<Settings> = Store::open_timed(dir.path(), timing);
    let start = Instant::now();
    let deadline = start + Duration::from_secs(60);
    let mut k = 0;
    while s.writes() == 0 && Instant::now() < deadline {
        s.edit(|s| s.last_section = n(k)).unwrap();
        k += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(s.writes() >= 1, "written without settling or a flush");
    assert!(start.elapsed() >= Duration::from_millis(200));
    assert!(section_in(&p).is_some());
}

#[test]
fn a_change_undone_before_it_is_written_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    save_n(dir.path(), 1);
    let mut s = settings_at(dir.path());
    s.edit(|s| s.last_section = n(2)).unwrap();
    s.edit(|s| s.last_section = n(1)).unwrap();
    assert!(s.flush(None));
    assert_eq!(s.writes(), 0, "the file already holds it");
}

#[test]
fn a_change_hands_over_at_once_while_the_disk_holds_its_writes() {
    static HELD: (Mutex<bool>, Condvar) = (Mutex::new(true), Condvar::new());
    /// A disk that holds every write until it is let go (Windows making a shadow copy). It lets go by
    /// itself after a minute: a change or a flush that waits for it then finds the file written.
    struct Held;
    impl craft_atomic::AtomicFs for Held {
        fn create_new(
            &self,
            path: &Path,
            permissions: craft_atomic::NewFilePermissions,
        ) -> io::Result<std::fs::File> {
            let (held, cv) = &HELD;
            let hang = Duration::from_secs(60);
            let (mut held, _) = cv
                .wait_timeout_while(held.lock().unwrap(), hang, |held| *held)
                .unwrap();
            *held = false;
            drop(held);
            craft_atomic::RealFs.create_new(path, permissions)
        }
        fn sync(&self, file: &std::fs::File) -> io::Result<()> {
            craft_atomic::RealFs.sync(file)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            craft_atomic::RealFs.rename(from, to)
        }
        fn hard_link(&self, from: &Path, to: &Path) -> io::Result<()> {
            craft_atomic::RealFs.hard_link(from, to)
        }
        fn remove(&self, path: &Path) -> io::Result<()> {
            craft_atomic::RealFs.remove(path)
        }
        fn sync_dir(&self, dir: &Path) -> io::Result<()> {
            craft_atomic::RealFs.sync_dir(dir)
        }
        fn set_permissions(
            &self,
            file: &std::fs::File,
            perms: std::fs::Permissions,
        ) -> io::Result<()> {
            craft_atomic::RealFs.set_permissions(file, perms)
        }
        #[cfg(unix)]
        fn set_group(&self, file: &std::fs::File, gid: u32) -> io::Result<()> {
            craft_atomic::RealFs.set_group(file, gid)
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let timing = Timing {
        settle: Duration::ZERO,
        longest: Duration::ZERO,
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), timing, Box::new(Held));
    for k in 0..50 {
        s.edit(|s| s.last_section = n(k)).unwrap();
    }
    assert!(!p.exists() && s.outcome().is_none(), "the disk holds it");
    // Windows ending the session waits only until its deadline.
    assert!(!s.flush(Some(Instant::now() + Duration::from_millis(100))));
    *HELD.0.lock().unwrap() = false;
    HELD.1.notify_all();
    assert!(s.flush(Some(Instant::now() + Duration::from_secs(60))));
    assert_eq!(section_in(&p), n(49));
    assert!(s.writes() <= 2, "{}", s.writes());
}

/// A change handed over while a flush waits for the write before it is written with that flush: it
/// doesn't wait for changes to settle. The settle time is an hour, so the first write starts only
/// because the flush asked for it, and the second change is made during that write.
#[test]
fn a_change_during_a_flush_is_written_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let never = Duration::from_secs(3600);
    let timing = Timing {
        settle: never,
        longest: never,
    };
    let (started, has_started) = mpsc::channel();
    let (go, may_go) = mpsc::channel::<()>();
    let may_go = Mutex::new(may_go);
    let mut s: Store<Settings> = Store::open_held(dir.path(), timing, move || {
        let _ = started.send(());
        // Once `go` is dropped, a write isn't held any more.
        let _ = may_go.lock().unwrap().recv();
    });
    s.edit(|s| s.last_section = n(1)).unwrap();
    let last = s.last_call();
    let flush = std::thread::spawn(move || last.save(Duration::from_secs(60)));
    has_started.recv_timeout(Duration::from_secs(60)).unwrap();
    s.edit(|s| s.last_section = n(2)).unwrap();
    drop(go);
    assert!(flush.join().unwrap(), "the newer change was left to settle");
    assert_eq!(section_in(&dir.path().join(Settings::FILE)), n(2));
}

/// Windows' question before the session's end can't wait for a slow disk: what it asked to be
/// written is written all the same, without the wait for changes to settle.
#[test]
fn a_last_call_out_of_time_still_has_the_change_written() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let never = Duration::from_secs(3600);
    let timing = Timing {
        settle: never,
        longest: never,
    };
    let mut s: Store<Settings> = Store::open_timed(dir.path(), timing);
    s.edit(|s| s.last_section = n(1)).unwrap();
    assert!(!s.last_call().save(Duration::ZERO), "no time to wait");
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(s.saver.wait_until_idle(deadline), "never written");
    assert_eq!(section_in(&p), n(1));
    // Only that one: the next change settles again.
    s.edit(|s| s.last_section = n(2)).unwrap();
    let soon = Instant::now() + Duration::from_millis(200);
    assert!(!s.saver.wait_until_idle(soon), "written at once");
}
