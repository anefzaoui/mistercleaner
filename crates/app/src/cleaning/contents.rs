//! What `mcl_cleaners::sets` has to know about files to tell which are one database, read from the
//! disk: how a file starts, and whether a program holds a browser's lock file. Nothing is written,
//! no file that is itself a link is read, and no file that is kept in the cloud is opened. A lock
//! file is found through a folder that is a link, as the browser finds it.

use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime};

use mcl_changes::{EntryKind, System};
use mcl_cleaners::sets::{Contents, Head, Lock};

use crate::win32::changes::Win32System;

/// Windows' own numbers (winerror.h, winnt.h, fileapi.h).
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
/// A link is opened itself, not what it leads to; nothing is fetched from the cloud.
const OPEN_AS_IT_IS: u32 = 0x0020_0000 | 0x0010_0000;
/// From Windows' first date, 1601-01-01, to Unix's.
const BEFORE_UNIX: Duration = Duration::from_secs(11_644_473_600);

/// This computer's files. `stop` is asked before each: once it says yes, nothing more is opened and
/// every answer is that it can't be told. What was sorted with such answers isn't to be used.
pub struct RealFiles<F> {
    pub stop: F,
}

impl<F: Fn() -> bool + Send + Sync> Contents for RealFiles<F> {
    fn head(&self, path: &Path, len: usize) -> Head {
        if (self.stop)() {
            return Head::Unreadable;
        }
        // The engine's own look: what is kept in the cloud is the same for both.
        match Win32System::new().look(path) {
            Ok(None) => return Head::NotThere,
            Ok(Some(e)) if e.cloud => return Head::CloudOnly,
            Ok(Some(e)) if e.kind == EntryKind::File => {}
            Ok(Some(_)) | Err(_) => return Head::Unreadable,
        }
        let mut options = OpenOptions::new();
        options.read(true).custom_flags(OPEN_AS_IT_IS);
        match options.open(path) {
            Ok(file) if is_link(&file) => Head::Unreadable,
            Ok(file) => first_bytes(file, len),
            Err(e) if e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => Head::NotThere,
            Err(_) => Head::Unreadable,
        }
    }

    fn lock(&self, path: &Path) -> Lock {
        if (self.stop)() {
            return Lock::Unknown;
        }
        alone(path).map_or_else(|lock| lock, |_| Lock::Free)
    }
}

impl<F: Fn() -> bool + Send + Sync> RealFiles<F> {
    /// Whether what is at `path` is kept in the cloud, or can't be told not to be: the engine's own
    /// look, which opens nothing that is.
    pub fn in_cloud(&self, path: &Path) -> bool {
        (self.stop)()
            || match Win32System::new().look(path) {
                Ok(seen) => seen.is_some_and(|e| e.cloud),
                Err(_) => true,
            }
    }

    /// When what is at `path` was last changed in any way, by the file system's own time: a file that
    /// was moved here keeps its other dates. `None`: it can't be told.
    pub fn changed(&self, path: &Path) -> Option<SystemTime> {
        if (self.stop)() {
            return None;
        }
        match Win32System::new().look(path).ok()??.changed {
            // Not stored on this drive.
            0 => None,
            // In 100 ns since 1601.
            at => (SystemTime::UNIX_EPOCH - BEFORE_UNIX)
                .checked_add(Duration::from_secs(at / 10_000_000))?
                .checked_add(Duration::from_nanos(at % 10_000_000 * 100)),
        }
    }
}

/// The file at `path`, opened so that no other program can open it while it is held. Else what that
/// says of it, never [`Lock::Free`].
pub(super) fn alone(path: &Path) -> Result<File, Lock> {
    let mut options = OpenOptions::new();
    options.read(true).share_mode(0).custom_flags(OPEN_AS_IT_IS);
    match options.open(path) {
        Ok(file) if is_link(&file) => Err(Lock::Unknown),
        Ok(file) => Ok(file),
        Err(e) => Err(match e.raw_os_error() {
            // Not "path not found": the folder of a lock file was there a moment ago.
            Some(ERROR_FILE_NOT_FOUND) => Lock::NotThere,
            Some(ERROR_SHARING_VIOLATION) => Lock::Held,
            _ => Lock::Unknown,
        }),
    }
}

/// Whether what was opened leads elsewhere, or can't be told not to.
fn is_link(file: &File) -> bool {
    file.metadata()
        .map_or(true, |m| m.file_attributes() & ATTRIBUTE_REPARSE_POINT != 0)
}

/// The first `len` bytes, fewer only where the file ends: a read that fails on the way is no
/// shorter file.
pub(super) fn first_bytes(file: impl Read, len: usize) -> Head {
    let mut bytes = Vec::new();
    match file.take(len as u64).read_to_end(&mut bytes) {
        Ok(_) => Head::Bytes(bytes),
        Err(_) => Head::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::tests::junction;

    fn real() -> RealFiles<fn() -> bool> {
        RealFiles { stop: || false }
    }

    fn opened(path: &Path, share: u32) -> File {
        let mut options = OpenOptions::new();
        options.read(true).write(true).share_mode(share);
        options.open(path).unwrap()
    }

    /// A file with old dates, changed just now: only the file system's own time says so.
    #[test]
    fn a_change_shows_whatever_the_dates_say() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        let day = Duration::from_secs(24 * 3600);
        let before = SystemTime::now() - Duration::from_secs(60);
        let file = File::create(&path).unwrap();
        file.set_modified(before - day).unwrap();
        drop(file);
        let later = SystemTime::now() + Duration::from_secs(60);
        for path in [path.as_path(), dir.path()] {
            let changed = real().changed(path).unwrap();
            assert!(changed > before && changed < later, "{changed:?}");
        }
        assert_eq!(real().changed(&dir.path().join("none")), None);
        let stopped = RealFiles { stop: || true };
        assert_eq!(stopped.changed(&path), None);
    }

    #[test]
    fn a_files_first_bytes_are_read_to_its_end_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let (file, empty) = (dir.path().join("a"), dir.path().join("empty"));
        let all: Vec<u8> = (0..300_000u32).map(|n| n as u8).collect();
        std::fs::write(&file, &all).unwrap();
        std::fs::write(&empty, b"").unwrap();
        for len in [0, 16, 262_145, all.len(), all.len() + 1] {
            let want = all[..len.min(all.len())].to_vec();
            assert!(real().head(&file, len) == Head::Bytes(want), "{len}");
        }
        assert_eq!(real().head(&empty, 16), Head::Bytes(vec![]));
        assert_eq!(real().head(&dir.path().join("none"), 16), Head::NotThere);
        assert_eq!(real().head(dir.path(), 16), Head::Unreadable);
    }

    #[test]
    fn what_cant_be_read_to_the_end_is_no_shorter_file() {
        /// Gives some bytes, then fails.
        struct Breaks(bool);
        impl Read for Breaks {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(std::io::Error::other("the drive is gone"));
                }
                to[..4].copy_from_slice(b"SQLi");
                Ok(4)
            }
        }
        assert_eq!(first_bytes(Breaks(false), 16), Head::Unreadable);
        // A program that shares nothing, and one that locked the file's bytes.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        std::fs::write(&path, b"data").unwrap();
        let held = opened(&path, 0);
        assert_eq!(real().head(&path, 16), Head::Unreadable);
        drop(held);
        let locked = opened(&path, 7);
        locked.lock().unwrap();
        assert_eq!(real().head(&path, 16), Head::Unreadable);
        drop(locked);
        assert_eq!(real().head(&path, 16), Head::Bytes(b"data".to_vec()));
    }

    #[test]
    fn a_lock_file_is_held_while_any_program_has_it_open() {
        let dir = tempfile::tempdir().unwrap();
        let lock = dir.path().join("lockfile");
        assert_eq!(real().lock(&lock), Lock::NotThere);
        std::fs::write(&lock, b"").unwrap();
        assert_eq!(real().lock(&lock), Lock::Free);
        // Nothing shared, as Firefox; reading shared, as Chromium; everything shared.
        for share in [0, 1, 7] {
            let held = opened(&lock, share);
            assert_eq!(real().lock(&lock), Lock::Held, "{share}");
            drop(held);
            assert_eq!(real().lock(&lock), Lock::Free, "{share}");
        }
    }

    #[test]
    fn a_lock_file_that_cant_be_judged_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        // Its folder is gone, it is a folder, or a link.
        let gone = dir.path().join("gone").join("parent.lock");
        assert_eq!(real().lock(&gone), Lock::Unknown);
        let folder = dir.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(real().lock(&folder), Lock::Unknown);
        let link = dir.path().join("link");
        junction(&link, &folder);
        assert_eq!(real().lock(&link), Lock::Unknown);
        assert_eq!(real().head(&link, 16), Head::Unreadable);
        std::fs::remove_dir(&link).unwrap();
    }

    #[test]
    fn once_stopped_nothing_can_be_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        std::fs::write(&path, b"data").unwrap();
        let stopped = RealFiles { stop: || true };
        assert_eq!(stopped.head(&path, 16), Head::Unreadable);
        assert_eq!(stopped.lock(&path), Lock::Unknown);
        assert_eq!(stopped.lock(&dir.path().join("none")), Lock::Unknown);
    }
}
