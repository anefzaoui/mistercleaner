//! The monitor's folders follow the data folder's rule: they are taken through the app's own hold
//! (`mcl_ipc::set_folder_hold`) and kept from being moved from then on. A process of its own, as a
//! hold is set once for a whole program; this one is made of what the standard library can do (the
//! app's checks more: win32.rs `hold_dir`, tested there).
#![cfg(windows)]

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once, PoisonError};

use mcl_crash::protocol::{Kind, Notes};
use mcl_crash::report::{self, Made};

/// The folders held, by their real paths.
static HELD: Mutex<Vec<(PathBuf, File)>> = Mutex::new(Vec::new());

/// A folder with this in its path is refused.
const REFUSED: &str = "refused";
/// A link of this name is an administrator's.
const KEPT: &str = "kept";

fn hold(dir: &Path) -> Result<PathBuf, mcl_ipc::Refused> {
    if dir.to_string_lossy().contains(REFUSED) {
        return Err(mcl_ipc::Refused {
            why: "refused by the test".into(),
            busy: false,
            cause: mcl_ipc::Cause::Other,
        });
    }
    let refused = |e: std::io::Error| mcl_ipc::Refused {
        why: e.to_string(),
        busy: false,
        cause: mcl_ipc::Cause::Other,
    };
    // Made, held and used by its real path, as the app's hold gives it.
    let dir = &real(dir.parent().unwrap()).join(dir.file_name().unwrap());
    std::fs::create_dir_all(dir).map_err(refused)?;
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let handle = File::options()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)
        .map_err(refused)?;
    held().push((dir.to_owned(), handle));
    Ok(dir.to_owned())
}

/// The path of a folder that is there, links resolved, without its `\\?\`.
fn real(dir: &Path) -> PathBuf {
    let real = dir.canonicalize().unwrap();
    let text = real.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

fn held() -> std::sync::MutexGuard<'static, Vec<(PathBuf, File)>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A data folder for one test; what is held in it is let go of before it is removed.
struct Data {
    path: PathBuf,
    /// Removes the folder.
    _dir: tempfile::TempDir,
}

impl Data {
    fn new() -> Data {
        static SET: Once = Once::new();
        SET.call_once(|| {
            assert!(mcl_ipc::set_folder_hold(hold));
            assert!(mcl_ipc::trust::set_link_check(|link| link.ends_with(KEPT)));
        });
        let dir = tempfile::tempdir().unwrap();
        let path = real(dir.path());
        Data { path, _dir: dir }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        held().retain(|(dir, _)| !dir.starts_with(&self.path));
    }
}

fn exit_report(data: &Path) -> Made {
    report::make(None, Kind::Exit, Notes::default(), data, &[])
}

/// The crashes and log folders are taken once and held: neither can be moved away between two
/// reports, for another to take its place.
#[test]
fn the_folders_are_held_from_the_first_report_on() {
    let data = Data::new();
    let logs = data.path().join("logs");
    std::fs::create_dir(&logs).unwrap();
    std::fs::write(logs.join("mcl.log"), "a line of the log\n").unwrap();
    let first = exit_report(data.path());
    assert!(first.text.contains("a line of the log"), "{}", first.text);
    for name in ["crashes", "logs"] {
        let dir = data.path().join(name);
        let moved = std::fs::rename(&dir, data.path().join("moved"));
        assert!(moved.is_err(), "{name} was moved away");
        assert!(dir.is_dir());
    }
    let second = exit_report(data.path());
    assert!(first.path.is_file() && second.path.is_file());
    let mut taken: Vec<PathBuf> = held()
        .iter()
        .filter(|(dir, _)| dir.starts_with(data.path()))
        .map(|(dir, _)| dir.clone())
        .collect();
    taken.sort();
    assert_eq!(taken, [data.path().join("crashes"), logs]);
}

/// A folder the hold refuses is neither written in nor read from.
#[test]
fn a_refused_folder_is_not_used() {
    let data = Data::new();
    let refused = data.path().join(REFUSED);
    let logs = refused.join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("mcl.log"), "not for a report\n").unwrap();
    std::fs::create_dir(refused.join("crashes")).unwrap();
    let made = exit_report(&refused);
    assert!(!made.text.contains("not for a report"), "{}", made.text);
    let left = std::fs::read_dir(refused.join("crashes")).unwrap().count();
    assert_eq!(left, 0, "a report was written in a refused folder");
}

/// A profile an administrator moved to another disk (a junction they keep) has its reports, as it
/// has its data folder.
#[test]
fn a_link_an_administrator_keeps_is_passed() {
    let data = Data::new();
    let disk = data.path().join("disk");
    std::fs::create_dir(&disk).unwrap();
    let link = data.path().join(KEPT);
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&link)
            .arg(&disk)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap()
    };
    assert!(out.status.success(), "mklink: {out:?}");
    // A dump's file first: it says why when it can't be made.
    let by = mcl_crash::dumpfile::ByHandle {
        going: |_, _| Err(std::io::Error::other("not marked, by the test")),
        rename: |_, _| Err(std::io::Error::other("not renamed, by the test")),
    };
    mcl_crash::dumpfile::stage(&report::crashes_dir(&link), "x-crash", by).unwrap();
    let made = exit_report(&link);
    assert!(
        made.path.is_file(),
        "{} wasn't written",
        made.path.display()
    );
    assert_eq!(std::fs::read_to_string(&made.path).unwrap(), made.text);
}
