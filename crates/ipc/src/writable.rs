//! Somewhere Mister Cleaner can write: when the folder it wants (its data folder, a folder of its
//! own in it) can't be written, the first of a short list of places that are usually writable is
//! used instead, proved by a real write, remembered, and forgotten again when the folder it
//! belongs in can be written once more. The caller tells the user where things went; only when
//! every place failed does it say something can't work.
//!
//! [`find_writable`] tries places in order; [`settle`] adds what is remembered ([`Moved`], kept in
//! the app's settings) around it. [`take_writable`] proves a place: taken as the data folder is
//! ([`crate::take_dir`]: never through a link, held for the run, and, by an elevated copy, refused
//! when the account's unelevated programs made it or can change it), then [`probe`]'s test write;
//! the path to use is the one the hold gives. [`app_places`] is the list; [`settle_own`] puts
//! them together.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The name of the folder of Mister Cleaner's own in the places that aren't its own (the
/// system's temporary folder, Local application data).
const OWN: &str = crate::FOLDER;

/// Proves `dir` can be written: made when it isn't there ([`crate::private_dir`]: never through a
/// link), a small file written and removed. Why not, in the system's words, when it can't.
pub fn probe(dir: &Path) -> Result<(), String> {
    try_write(dir).map_err(|(step, e)| format!("{} {step}: {e}", dir.display()))
}

/// [`probe`] with the system's error, and which step failed ("can't be made", "takes no file",
/// "keeps its files").
pub fn try_write(dir: &Path) -> Result<(), (&'static str, std::io::Error)> {
    crate::private_dir(dir).map_err(|e| ("can't be made", e))?;
    let file = dir.join(format!(".mcl-write-check-{}", std::process::id()));
    write_and_remove(
        &file,
        |f| std::fs::write(f, b"MCL"),
        |f| std::fs::remove_file(f),
        craft_atomic::RenameRetry::platform(),
    )
}

/// The test write of [`try_write`]: `write` the file, then `remove` it whatever the write did (it
/// may have made the file and failed after); a write that failed and left no file has nothing to
/// remove.
///
/// The remove is tried again for a moment while the file is held (an antivirus, the indexer or a
/// backup tool opening a new file, often on Windows 7), as craft-atomic does for the rename that
/// saves a file (`retry`: seven more tries on Windows, 10 ms apart and doubling, under a second in
/// all). The data folder is chosen once per run, and a moment's hold would send a portable copy
/// to the profile's folder for the whole run. Windows reports a held file as access denied too,
/// so that is tried again as well; a folder that still keeps its file is refused.
fn write_and_remove(
    file: &Path,
    write: impl FnOnce(&Path) -> std::io::Result<()>,
    mut remove: impl FnMut(&Path) -> std::io::Result<()>,
    retry: craft_atomic::RenameRetry,
) -> Result<(), (&'static str, std::io::Error)> {
    let wrote = write(file);
    if wrote.is_err() && matches!(file.try_exists(), Ok(false)) {
        return wrote.map_err(|e| ("takes no file", e));
    }
    let removed = craft_atomic::retry_rename(retry, || remove(file));
    wrote.map_err(|e| ("takes no file", e))?;
    // A folder whose files can't be removed can't have them replaced either (a settings file is
    // written beside itself and moved over the old one): not a place to write.
    removed.map_err(|e| ("keeps its files", e))
}

/// The folder `dir` taken as one of Mister Cleaner's own and proved writable: the path to use
/// for it (the hold's: links resolved), or why not.
pub fn take_writable(dir: &Path) -> Result<PathBuf, String> {
    take_writable_with(dir, crate::take_dir)
}

/// [`take_writable`], with `take` taking the folder (tests: a hold of their own).
pub fn take_writable_with(
    dir: &Path,
    take: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    let held = take(dir)?;
    probe(&held)?;
    Ok(held)
}

/// A place tried, and why it can't be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tried {
    pub dir: PathBuf,
    pub why: String,
}

/// The first of `places` that `prove` accepts, with its index and the path `prove` gives for it;
/// else why each one failed. A place listed twice is tried once.
pub fn find_writable(
    places: &[PathBuf],
    prove: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Result<(usize, PathBuf), Vec<Tried>> {
    let mut tried: Vec<Tried> = Vec::new();
    for (k, dir) in places.iter().enumerate() {
        if places[..k].contains(dir) {
            continue;
        }
        match prove(dir) {
            Ok(used) => return Ok((k, used)),
            Err(why) => tried.push(Tried {
                dir: dir.clone(),
                why,
            }),
        }
    }
    Err(tried)
}

/// Something of Mister Cleaner's kept elsewhere than where it belongs, remembered (the app's
/// settings) so that it stays where it went: `what` (`backups`...), the folder it belongs in, and
/// the one used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub what: String,
    pub original: PathBuf,
    pub used: PathBuf,
}

/// Where [`settle`] put something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settled {
    /// Where it belongs, by the path proving it gave (`dir`); `forgot`: the place it had gone to,
    /// forgotten now.
    Original {
        dir: PathBuf,
        forgot: Option<PathBuf>,
    },
    /// Elsewhere: `why` the original can't be used, `new` when it wasn't there at the last
    /// start (the user is told once).
    Elsewhere {
        dir: PathBuf,
        why: String,
        new: bool,
    },
    /// Nowhere: why each place failed, the original first.
    AllFailed(Vec<Tried>),
}

impl Settled {
    /// The folder to use, if any: the path proving gave for it.
    pub fn dir(&self) -> Option<&Path> {
        match self {
            Settled::Original { dir, .. } => Some(dir),
            Settled::Elsewhere { dir, .. } => Some(dir),
            Settled::AllFailed(_) => None,
        }
    }
}

/// `what`'s folder: `original` when `prove` accepts it (what was remembered for it is forgotten),
/// else the place remembered for it in `remembered`, else the first of `others` that works (then
/// remembered). Each step logged, with its cause. The folder to use is the path `prove` gives
/// ([`take_writable`] in the app: the held folder's, links resolved), and so is the one
/// remembered.
pub fn settle(
    what: &str,
    original: &Path,
    others: &[PathBuf],
    remembered: &mut Vec<Moved>,
    prove: impl Fn(&Path) -> Result<PathBuf, String>,
) -> Settled {
    let before = remembered.iter().position(|m| m.what == what);
    let why = match prove(original) {
        Ok(dir) => {
            let forgot = before.map(|k| remembered.remove(k).used);
            if let Some(f) = &forgot {
                tracing::info!(
                    "{what}: {} can be written again: {} is no longer used",
                    original.display(),
                    f.display()
                );
            }
            return Settled::Original { dir, forgot };
        }
        Err(why) => why,
    };
    tracing::warn!("{what}: {why}");
    // The place it went to before first: what is there (backups made there) stays in use.
    let mut places: Vec<PathBuf> = before
        .filter(|&k| remembered[k].original == original)
        .map(|k| remembered[k].used.clone())
        .into_iter()
        .collect();
    places.extend(others.iter().filter(|p| p.as_path() != original).cloned());
    match find_writable(&places, &prove) {
        Ok((_, dir)) => {
            let new = before.is_none_or(|k| remembered[k].used != dir);
            if let Some(k) = before {
                remembered.remove(k);
            }
            remembered.push(Moved {
                what: what.to_owned(),
                original: original.to_owned(),
                used: dir.clone(),
            });
            tracing::info!("{what}: using {} instead", dir.display());
            Settled::Elsewhere { dir, why, new }
        }
        Err(mut tried) => {
            for t in &tried {
                tracing::warn!("{what}: {}", t.why);
            }
            tried.insert(
                0,
                Tried {
                    dir: original.to_owned(),
                    why,
                },
            );
            Settled::AllFailed(tried)
        }
    }
}

/// `what`'s folder (`backups`, `tools`...), `original` in the data folder, settled in Mister
/// Cleaner's places ([`app_places`]) as [`settle`] does, each taken and proved by
/// [`take_writable`]: the way the app settles a folder of its own. A copy started as administrator
/// has no other place: programs without its rights can change all of these (#177).
pub fn settle_own(what: &str, original: &Path, remembered: &mut Vec<Moved>) -> Settled {
    let others = other_places(crate::in_elevated_place(), || app_places(what));
    settle(what, original, &others, remembered, take_writable)
}

/// The places tried after a folder's own: `places`, none for a copy with a place of its own as
/// administrator (`elevated`).
fn other_places(elevated: bool, places: impl FnOnce() -> Vec<PathBuf>) -> Vec<PathBuf> {
    if elevated { Vec::new() } else { places() }
}

/// The places for a folder of Mister Cleaner's own (`sub`: `backups`...) when its data folder's
/// can't be written: the profile's application data (Local, then Roaming: fixed places in the
/// profile, as the data folder's, #83), then the system's temporary folder. A data folder chosen
/// with `MCL_DATA_DIR` (a test copy, a second setup) keeps out of the per-user ones, which are the
/// installed copy's: the temporary folder only.
pub fn app_places(sub: &str) -> Vec<PathBuf> {
    places_for(sub, crate::chosen_dir().is_some(), &crate::profile())
}

/// [`app_places`], for a data folder chosen with `MCL_DATA_DIR` (`chosen`) or not, and the
/// profile's places where `profile` says.
fn places_for(sub: &str, chosen: bool, profile: &crate::Profile) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = if chosen {
        Vec::new()
    } else {
        crate::app_data(profile, crate::known_app_data)
            .into_iter()
            .rev()
            .map(|d| d.join(OWN).join(sub))
            .collect()
    };
    places.push(std::env::temp_dir().join(OWN).join(sub));
    places.dedup();
    places
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A prover that accepts only `good`, and says which it was asked, in order.
    fn prover<'a>(
        good: &'a [&'a str],
        asked: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&Path) -> Result<PathBuf, String> + 'a {
        move |p: &Path| {
            let s = p.to_string_lossy().into_owned();
            asked.borrow_mut().push(s.clone());
            if good.contains(&s.as_str()) {
                Ok(p.to_owned())
            } else {
                Err(format!("{s} is read-only"))
            }
        }
    }

    fn paths(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    /// Started as administrator, a folder that can't be written has no other place: the usual ones are
    /// open to the person's other programs.
    #[test]
    fn as_administrator_there_is_no_other_place() {
        let none = other_places(true, || panic!("looked for"));
        assert_eq!(none, paths(&[]));
        assert_eq!(other_places(false, || paths(&["there"])), paths(&["there"]));
        let mut remembered = Vec::new();
        let refuse = |_: &Path| Err::<PathBuf, _>("it is read-only".to_owned());
        let got = settle("backups", Path::new("own"), &none, &mut remembered, refuse);
        assert!(matches!(got, Settled::AllFailed(_)), "{got:?}");
        assert!(remembered.is_empty());
    }

    #[test]
    fn the_first_place_that_works_is_used_in_order() {
        let asked = RefCell::new(Vec::new());
        let got = find_writable(&paths(&["a", "b", "c", "b"]), prover(&["b", "c"], &asked));
        assert_eq!(got, Ok((1, PathBuf::from("b"))));
        assert_eq!(*asked.borrow(), ["a", "b"]);
    }

    #[test]
    fn all_failed_says_why_for_each_once() {
        let asked = RefCell::new(Vec::new());
        let got = find_writable(&paths(&["a", "b", "a"]), prover(&[], &asked)).unwrap_err();
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].why, "b is read-only");
    }

    #[test]
    fn the_test_write_makes_the_folder_and_leaves_it_clean() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("x").join("tools");
        assert_eq!(probe(&dir), Ok(()));
        assert!(dir.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        // A file where the folder goes: it can't be made.
        let file = tmp.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert!(
            probe(&file.join("tools"))
                .unwrap_err()
                .contains("can't be made")
        );
    }

    #[test]
    fn a_place_that_worked_is_remembered_kept_and_forgotten() {
        let mut remembered = Vec::new();
        let asked = RefCell::new(Vec::new());
        // The original is read-only: the first other that works, remembered and new.
        let s = settle(
            "backups",
            Path::new("orig"),
            &paths(&["x", "y"]),
            &mut remembered,
            prover(&["y"], &asked),
        );
        assert!(matches!(&s, Settled::Elsewhere { dir, new: true, .. } if dir == Path::new("y")));
        assert_eq!(remembered.len(), 1);
        assert_eq!(remembered[0].used, PathBuf::from("y"));
        // The next start: the remembered place first (before x, which works now too), not new.
        asked.borrow_mut().clear();
        let s = settle(
            "backups",
            Path::new("orig"),
            &paths(&["x", "y"]),
            &mut remembered,
            prover(&["x", "y"], &asked),
        );
        assert!(matches!(&s, Settled::Elsewhere { dir, new: false, .. } if dir == Path::new("y")));
        assert_eq!(*asked.borrow(), ["orig", "y"]);
        // The original works again: used, and the other one forgotten.
        let s = settle(
            "backups",
            Path::new("orig"),
            &paths(&["x", "y"]),
            &mut remembered,
            prover(&["orig"], &asked),
        );
        assert_eq!(
            s,
            Settled::Original {
                dir: PathBuf::from("orig"),
                forgot: Some(PathBuf::from("y"))
            }
        );
        assert!(remembered.is_empty());
    }

    /// The folder used, and the one remembered, is the path proving gave (the hold's, links
    /// resolved), not the one asked for.
    #[test]
    fn the_folder_used_is_the_one_proving_gave() {
        let held = |p: &Path| -> Result<PathBuf, String> {
            if p == Path::new("orig") {
                Err("orig is read-only".into())
            } else {
                Ok(Path::new("held").join(p))
            }
        };
        let mut remembered = Vec::new();
        let s = settle(
            "backups",
            Path::new("orig"),
            &paths(&["x"]),
            &mut remembered,
            held,
        );
        assert_eq!(s.dir(), Some(Path::new("held").join("x").as_path()));
        assert_eq!(remembered[0].used, Path::new("held").join("x"));
        let s = settle("backups", Path::new("x"), &[], &mut Vec::new(), held);
        assert_eq!(
            s,
            Settled::Original {
                dir: Path::new("held").join("x"),
                forgot: None
            }
        );
    }

    /// A place is taken first (as the data folder is: never through a link, held, and refused by
    /// an elevated copy when the account's programs made it), then written in where it was
    /// taken; a place refused isn't written in at all.
    #[test]
    fn a_place_is_taken_before_it_is_written_in() {
        let tmp = tempfile::tempdir().unwrap();
        let asked = tmp.path().join("asked");
        let held = tmp.path().join("held");
        let took = RefCell::new(Vec::new());
        let take = |p: &Path| {
            took.borrow_mut().push(p.to_owned());
            Ok(held.clone())
        };
        assert_eq!(take_writable_with(&asked, take), Ok(held.clone()));
        assert_eq!(*took.borrow(), std::slice::from_ref(&asked));
        assert!(held.is_dir(), "written in where it was taken");
        assert!(!asked.exists(), "not where it was asked for");
        let refuse = |p: &Path| {
            Err(format!(
                "{} was made by a program that wasn't elevated",
                p.display()
            ))
        };
        let why = take_writable_with(&asked, refuse).unwrap_err();
        assert!(why.contains("wasn't elevated"), "{why}");
        assert!(!asked.exists(), "nothing made or written");
    }

    #[test]
    fn nowhere_lists_the_original_first_and_remembers_nothing() {
        let mut remembered = Vec::new();
        let asked = RefCell::new(Vec::new());
        let s = settle(
            "backups",
            Path::new("orig"),
            &paths(&["x"]),
            &mut remembered,
            prover(&[], &asked),
        );
        let Settled::AllFailed(tried) = s else {
            panic!("{s:?}")
        };
        assert_eq!(tried[0].dir, PathBuf::from("orig"));
        assert_eq!(tried.len(), 2);
        assert!(remembered.is_empty());
    }

    #[test]
    fn the_lists_end_with_what_is_usually_writable() {
        let app = app_places("tools");
        assert!(app.last().unwrap().starts_with(std::env::temp_dir()));
        assert!(!app.is_empty());
        assert!(
            app.iter()
                .all(|p| p.ends_with(Path::new(OWN).join("tools")))
        );
    }

    /// A data folder chosen with `MCL_DATA_DIR` keeps out of the installed copy's per-user
    /// places; otherwise they come first, the temporary folder last.
    #[test]
    fn a_chosen_data_folder_keeps_out_of_the_per_user_places() {
        let known = crate::Profile::Known;
        let chosen = places_for("tools", true, &known);
        assert_eq!(
            chosen,
            [std::env::temp_dir().join(OWN).join("tools")],
            "the temporary folder only"
        );
        let installed = places_for("tools", false, &known);
        assert!(installed.len() > chosen.len(), "{installed:?}");
        assert_eq!(installed.last(), chosen.last());
    }

    /// The per-user places are fixed places in the profile when the app knows it (#83), Local
    /// first; none when it can't be found: the temporary folder only.
    #[test]
    fn the_per_user_places_are_in_the_profile() {
        let profile = PathBuf::from(r"C:\Users\someone");
        let data = profile.join("AppData");
        let temp = std::env::temp_dir().join(OWN).join("tools");
        assert_eq!(
            places_for("tools", false, &crate::Profile::In(profile.clone())),
            [
                data.join("Local").join(OWN).join("tools"),
                data.join("Roaming").join(OWN).join("tools"),
                temp.clone()
            ]
        );
        assert_eq!(
            places_for("tools", false, &crate::Profile::Unknown("none".into())),
            [temp]
        );
    }

    /// A write that made the file and failed after: the file is removed all the same, and the
    /// folder is refused for the write.
    #[test]
    fn a_failed_write_leaves_no_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".mcl-write-check-1");
        let got = write_and_remove(
            &file,
            |f| {
                std::fs::write(f, b"MCL")?;
                Err(std::io::Error::other("the disk is full"))
            },
            |f| std::fs::remove_file(f),
            QUICK,
        );
        assert_eq!(got.unwrap_err().0, "takes no file");
        assert!(!file.exists(), "removed after the failed write");
    }

    /// A write that failed and made no file: nothing to remove, so no remove is tried (and none
    /// tried again for a second, as a held file would be).
    #[test]
    fn a_failed_write_with_no_file_tries_no_remove() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".mcl-write-check-1");
        let got = write_and_remove(
            &file,
            |_| Err(std::io::ErrorKind::PermissionDenied.into()),
            |_| panic!("no remove"),
            QUICK,
        );
        assert_eq!(got.unwrap_err().0, "takes no file");
    }

    /// A folder whose files can't be removed isn't a place to write, and the probe says so.
    #[test]
    fn a_folder_that_keeps_its_files_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".mcl-write-check-1");
        let tries = std::cell::Cell::new(0);
        let got = write_and_remove(
            &file,
            |f| std::fs::write(f, b"MCL"),
            |_| {
                tries.set(tries.get() + 1);
                Err(std::io::ErrorKind::PermissionDenied.into())
            },
            QUICK,
        );
        assert_eq!(got.unwrap_err().0, "keeps its files");
        assert_eq!(tries.get(), 1 + QUICK.attempts, "tried again, then refused");
        // Not the write's fault: it was made.
        assert!(file.is_file());
    }

    /// A file held for a moment (an antivirus scanning it, without letting it be removed): the
    /// remove is tried again, the folder is taken, and nothing is left behind.
    #[test]
    fn a_file_held_for_a_moment_is_removed_and_the_folder_taken() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".mcl-write-check-1");
        let tries = std::cell::Cell::new(0);
        let got = write_and_remove(
            &file,
            |f| std::fs::write(f, b"MCL"),
            |f| {
                tries.set(tries.get() + 1);
                if tries.get() == 1 {
                    // Windows' sharing violation, as the held file answers.
                    return Err(if cfg!(windows) {
                        std::io::Error::from_raw_os_error(32)
                    } else {
                        std::io::ErrorKind::PermissionDenied.into()
                    });
                }
                std::fs::remove_file(f)
            },
            QUICK,
        );
        assert!(got.is_ok(), "{got:?}");
        assert_eq!(tries.get(), 2);
        assert!(!file.exists(), "removed on the second try");
    }

    /// An error that isn't a hold (the file is gone, the disk failed) isn't tried again.
    #[test]
    fn only_a_hold_is_tried_again() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join(".mcl-write-check-1");
        let tries = std::cell::Cell::new(0);
        let got = write_and_remove(
            &file,
            |f| std::fs::write(f, b"MCL"),
            |_| {
                tries.set(tries.get() + 1);
                Err(std::io::Error::other("the disk failed"))
            },
            QUICK,
        );
        assert_eq!(got.unwrap_err().0, "keeps its files");
        assert_eq!(tries.get(), 1);
        let _ = std::fs::remove_file(&file);
    }

    /// The retries of these tests: a few, quick.
    const QUICK: craft_atomic::RenameRetry = craft_atomic::RenameRetry {
        attempts: 3,
        first_delay_ms: 1,
    };
}
