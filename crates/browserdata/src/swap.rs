//! The checked copy put in the place of the browser's file, and the way back: the order of the steps
//! and what is looked at before each. What does them is behind [`Places`].
//!
//! **Switched off.** The steps belong into the change engine, as one change it writes down before it
//! starts, so that a crash between two of them is put right at the next start. It has no such change
//! yet: it takes a set of files away, but puts none in its place. Until then only the tests, on files
//! of their own, come here.

use std::path::{Path, PathBuf};

use crate::prepare::{Prepared, SIDES, Stamp, beside, same_name};

/// Whether a browser's file is ever replaced. [`swap`] asks it itself, whoever calls. Whoever sets
/// it also gives the app its switch (`crates/app/src/abilities.rs`) and the rows their word in
/// `mcl_cleaners::page::OWN_CODE`.
pub const SWITCHED_ON: bool = false;

/// The drive, as the steps need it.
pub trait Places {
    /// Whether the browser is closed, by all its lock files. Not sure is no.
    fn closed(&mut self, locks: &[PathBuf]) -> bool;
    /// `None` when nothing of that name is there; an error when that can't be told.
    fn stamp(&mut self, file: &Path) -> Result<Option<Stamp>, String>;
    fn hash(&mut self, file: &Path) -> Result<[u8; 32], String>;
    /// Takes all of them away to be kept, or none: each opened for itself alone first.
    fn hold(&mut self, files: &[PathBuf]) -> Result<(), String>;
    /// Puts held files back where they were, all or none, over nothing that is there.
    fn put_back(&mut self, files: &[PathBuf]) -> Result<(), String>;
    /// Moves the copy to `file`, where nothing may be, with the held file's owner and access rules.
    fn put(&mut self, copy: &Path, file: &Path) -> Result<(), String>;
    /// Takes the copy that was put at `file` away again, to where it was.
    fn take(&mut self, file: &Path, copy: &Path) -> Result<(), String>;
}

/// What became of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Swapped {
    /// The copy is in place. The stamp says later whether the browser has used it since.
    Done(Stamp),
    /// Nothing changed, and why.
    Left(Left),
    /// The old files are held and nothing is in their place: the browser would start anew. The
    /// person has to be told; the old files can still be put back.
    Open(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Left {
    SwitchedOff,
    BrowserOpen,
    /// The browser's files aren't the ones that were copied any more.
    Changed,
    /// The copy isn't the one that was checked.
    CopyChanged,
    Failed(String),
}

/// Puts `ready` in its place. Refused while [`SWITCHED_ON`] is false.
pub fn swap(ready: &Prepared, places: &mut dyn Places) -> Swapped {
    if SWITCHED_ON {
        steps(ready, places)
    } else {
        Swapped::Left(Left::SwitchedOff)
    }
}

fn steps(ready: &Prepared, places: &mut dyn Places) -> Swapped {
    if let Err(left) = still_as_copied(ready, places) {
        return Swapped::Left(left);
    }
    let old: Vec<PathBuf> = ready.old.iter().map(|(p, _)| p.clone()).collect();
    if let Err(why) = places.hold(&old) {
        return Swapped::Left(Left::Failed(why));
    }
    // A browser started in between finds no file, and may be making a new one right now.
    let put = if places.closed(&ready.locks) {
        places.put(&ready.copy, &ready.file).map_err(Left::Failed)
    } else {
        Err(Left::BrowserOpen)
    };
    let put = put.and_then(|()| match places.stamp(&ready.file) {
        Ok(Some(stamp)) => Ok(stamp),
        Ok(None) => Err(Left::Failed("the copy is gone".into())),
        Err(why) => {
            // It is there and can't be looked at: away with it before the old one comes back.
            places
                .take(&ready.file, &ready.copy)
                .map_err(Left::Failed)?;
            Err(Left::Failed(why))
        }
    });
    match put {
        Ok(stamp) => Swapped::Done(stamp),
        Err(left) => match places.put_back(&old) {
            Ok(()) => Swapped::Left(left),
            Err(why) => Swapped::Open(why),
        },
    }
}

fn still_as_copied(ready: &Prepared, places: &mut dyn Places) -> Result<(), Left> {
    if places.hash(&ready.copy).map_err(Left::Failed)? != ready.hash {
        return Err(Left::CopyChanged);
    }
    if !places.closed(&ready.locks) {
        return Err(Left::BrowserOpen);
    }
    for (file, stamp) in &ready.old {
        if places.stamp(file).map_err(Left::Failed)? != Some(*stamp) {
            return Err(Left::Changed);
        }
    }
    // One that came since: the database has rows the copy hasn't.
    for side in SIDES.map(|s| beside(&ready.file, s)) {
        let known = ready.old.iter().any(|(p, _)| same_name(p, &side));
        if !known && places.stamp(&side).map_err(Left::Failed)?.is_some() {
            return Err(Left::Changed);
        }
    }
    Ok(())
}

/// The old files back in place of the copy, which was `Done(put)`. Once the browser has used the
/// file, it holds newer things: then nothing moves, and [`Left::Changed`] says so.
pub fn undo(ready: &Prepared, put: Stamp, places: &mut dyn Places) -> Swapped {
    if !places.closed(&ready.locks) {
        return Swapped::Left(Left::BrowserOpen);
    }
    match places.stamp(&ready.file) {
        Ok(Some(now)) if now == put => {}
        Ok(_) => return Swapped::Left(Left::Changed),
        Err(why) => return Swapped::Left(Left::Failed(why)),
    }
    for side in SIDES.map(|s| beside(&ready.file, s)) {
        match places.stamp(&side) {
            Ok(None) => {}
            Ok(Some(_)) => return Swapped::Left(Left::Changed),
            Err(why) => return Swapped::Left(Left::Failed(why)),
        }
    }
    if let Err(why) = places.take(&ready.file, &ready.copy) {
        return Swapped::Left(Left::Failed(why));
    }
    let old: Vec<PathBuf> = ready.old.iter().map(|(p, _)| p.clone()).collect();
    match places.put_back(&old) {
        Ok(()) => Swapped::Done(put),
        // The copy goes in again: better the cleaned file than none.
        Err(why) => match places.put(&ready.copy, &ready.file) {
            Ok(()) => Swapped::Left(Left::Failed(why)),
            Err(_) => Swapped::Open(why),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::{Duration, SystemTime};

    use super::*;

    const DB: &str = r"C:\p\History";
    const WAL: &str = r"C:\p\History-wal";
    const COPY: &str = r"C:\own\History";

    /// Made-up files: a name and what it holds. The step numbered `fails` fails.
    #[derive(Clone, Default)]
    struct Drive {
        files: BTreeMap<PathBuf, &'static str>,
        held: BTreeMap<PathBuf, &'static str>,
        /// The answers of `closed`, first to last; then yes.
        open_at: Vec<usize>,
        asked: usize,
        fails: Vec<&'static str>,
    }

    fn stamp(what: &str) -> Stamp {
        let n = what.bytes().map(u64::from).sum();
        Stamp {
            len: n,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(n),
        }
    }

    fn hash(what: &str) -> [u8; 32] {
        [stamp(what).len as u8; 32]
    }

    impl Drive {
        fn fail(&self, step: &str) -> Result<(), String> {
            match self.fails.contains(&step) {
                true => Err(step.to_owned()),
                false => Ok(()),
            }
        }
    }

    impl Places for Drive {
        fn closed(&mut self, _: &[PathBuf]) -> bool {
            self.asked += 1;
            !self.open_at.contains(&self.asked)
        }
        fn stamp(&mut self, file: &Path) -> Result<Option<Stamp>, String> {
            Ok(self.files.get(file).map(|w| stamp(w)))
        }
        fn hash(&mut self, file: &Path) -> Result<[u8; 32], String> {
            self.files.get(file).map(|w| hash(w)).ok_or("gone".into())
        }
        fn hold(&mut self, files: &[PathBuf]) -> Result<(), String> {
            self.fail("hold")?;
            for f in files {
                let what = self.files.remove(f).unwrap();
                self.held.insert(f.clone(), what);
            }
            Ok(())
        }
        fn put_back(&mut self, files: &[PathBuf]) -> Result<(), String> {
            self.fail("put back")?;
            assert!(files.iter().all(|f| !self.files.contains_key(f)));
            for f in files {
                let what = self.held.remove(f).unwrap();
                self.files.insert(f.clone(), what);
            }
            Ok(())
        }
        fn put(&mut self, copy: &Path, file: &Path) -> Result<(), String> {
            self.fail("put")?;
            assert!(!self.files.contains_key(file));
            let what = self.files.remove(copy).unwrap();
            self.files.insert(file.to_path_buf(), what);
            Ok(())
        }
        fn take(&mut self, file: &Path, copy: &Path) -> Result<(), String> {
            self.put(file, copy)
        }
    }

    /// The one file there once the copy is in.
    fn cleaned() -> BTreeMap<PathBuf, &'static str> {
        BTreeMap::from([(PathBuf::from(DB), "cleaned")])
    }

    fn made() -> (Prepared, Drive) {
        let drive = Drive {
            files: [(DB, "old"), (WAL, "newest"), (COPY, "cleaned")]
                .map(|(p, w)| (PathBuf::from(p), w))
                .into(),
            ..Drive::default()
        };
        let ready = Prepared {
            copy: COPY.into(),
            hash: hash("cleaned"),
            file: DB.into(),
            old: vec![(DB.into(), stamp("old")), (WAL.into(), stamp("newest"))],
            locks: vec![r"C:\lockfile".into()],
            entries: 1,
            freed: 0,
        };
        (ready, drive)
    }

    #[test]
    fn switched_off_nothing_is_even_looked_at() {
        let (ready, mut drive) = made();
        drive.open_at = vec![1];
        assert_eq!(swap(&ready, &mut drive), Swapped::Left(Left::SwitchedOff));
        assert_eq!(drive.asked, 0);
    }

    #[test]
    fn the_copy_takes_the_place_and_goes_again() {
        let (ready, mut drive) = made();
        let before = drive.files.clone();
        let Swapped::Done(put) = steps(&ready, &mut drive) else {
            panic!("not done");
        };
        assert_eq!(drive.files, cleaned());
        assert_eq!(drive.held.len(), 2);
        assert_eq!(undo(&ready, put, &mut drive), Swapped::Done(put));
        assert_eq!(drive.files, before);
        assert!(drive.held.is_empty());
    }

    /// Whatever goes wrong, the old files are where they were.
    #[test]
    fn a_step_that_fails_leaves_the_old_files() {
        type Wrong = fn(&mut Drive);
        let cases: [(Wrong, Left); 8] = [
            (|d| d.fails = vec!["hold"], Left::Failed("hold".into())),
            (|d| d.fails = vec!["put"], Left::Failed("put".into())),
            (|d| d.open_at = vec![1], Left::BrowserOpen),
            // Started between the first look and the second.
            (|d| d.open_at = vec![2], Left::BrowserOpen),
            (
                |d| {
                    let _ = d.files.insert(DB.into(), "other");
                },
                Left::Changed,
            ),
            (
                |d| {
                    let _ = d.files.remove(Path::new(WAL));
                },
                Left::Changed,
            ),
            (
                |d| {
                    let _ = d.files.insert(r"C:\p\History-journal".into(), "x");
                },
                Left::Changed,
            ),
            (
                |d| {
                    let _ = d.files.insert(COPY.into(), "x");
                },
                Left::CopyChanged,
            ),
        ];
        for (n, (wrong, left)) in cases.into_iter().enumerate() {
            let (ready, mut drive) = made();
            wrong(&mut drive);
            let before = drive.files.clone();
            assert_eq!(steps(&ready, &mut drive), Swapped::Left(left), "case {n}");
            assert_eq!(drive.files, before, "case {n}");
            assert!(drive.held.is_empty(), "case {n}");
        }
    }

    #[test]
    fn old_files_that_cant_go_back_are_said() {
        let (ready, mut drive) = made();
        drive.fails = vec!["put", "put back"];
        assert_eq!(steps(&ready, &mut drive), Swapped::Open("put back".into()));
        assert_eq!(drive.held.len(), 2);
    }

    #[test]
    fn no_undo_over_what_the_browser_wrote_since() {
        type Since = fn(&mut Drive);
        let cases: [(Since, Left); 3] = [
            (
                |d| {
                    let _ = d.files.insert(DB.into(), "used");
                },
                Left::Changed,
            ),
            (
                |d| {
                    let _ = d.files.insert(WAL.into(), "used");
                },
                Left::Changed,
            ),
            (|d| d.open_at = vec![3], Left::BrowserOpen),
        ];
        for (n, (since, left)) in cases.into_iter().enumerate() {
            let (ready, mut drive) = made();
            let Swapped::Done(put) = steps(&ready, &mut drive) else {
                panic!("not done");
            };
            since(&mut drive);
            let before = drive.files.clone();
            assert_eq!(
                undo(&ready, put, &mut drive),
                Swapped::Left(left),
                "case {n}"
            );
            assert_eq!(drive.files, before, "case {n}");
            assert_eq!(drive.held.len(), 2, "case {n}");
        }
        // When the old files can't go back, the cleaned one is there again.
        let (ready, mut drive) = made();
        let Swapped::Done(put) = steps(&ready, &mut drive) else {
            panic!("not done");
        };
        drive.fails = vec!["put back"];
        assert_eq!(
            undo(&ready, put, &mut drive),
            Swapped::Left(Left::Failed("put back".into()))
        );
        assert_eq!(drive.files, cleaned());
    }
}
