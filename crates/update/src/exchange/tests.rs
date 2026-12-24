//! Every test works in a folder of its own.

use std::cell::Cell;
use std::io::ErrorKind;
use std::rc::Rc;

use super::*;
use crate::unpack::tests::zip_of;

/// A copy of the old version, and the new one's zip beside it.
struct Copy {
    dir: tempfile::TempDir,
}

/// Every file of the program's folder: path and content, without what an update keeps there.
type Tree = Vec<(String, String)>;

impl Copy {
    fn new() -> Copy {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("program");
        std::fs::create_dir_all(p.join("licences")).unwrap();
        std::fs::create_dir_all(p.join("data")).unwrap();
        for (name, content) in [
            (PROGRAM, "old program"),
            ("README.txt", "old words"),
            ("licences/a.txt", "old a"),
            ("licences/gone.txt", "only the old one has it"),
            ("data/settings.json", "the person's"),
            ("mine.txt", "the person's too"),
        ] {
            std::fs::write(p.join(name), content).unwrap();
        }
        Copy { dir }
    }

    fn at(&self) -> PathBuf {
        self.dir.path().join("program")
    }

    fn zip(&self) -> File {
        zip_of(
            &self.dir.path().join("new.zip"),
            &[
                (PROGRAM, "new program"),
                ("README.txt", "new words"),
                ("licences/a.txt", "new a"),
                ("licences/b.txt", "new b"),
                ("DATA/settings.json", "not to be brought"),
            ],
        )
    }

    fn tree(&self) -> Tree {
        let mut files = Vec::new();
        files_in(&self.at(), Path::new(""), &mut files).unwrap();
        let mut tree: Tree = files
            .iter()
            .map(|f| {
                let name = f.to_str().unwrap().replace('\\', "/");
                (name, std::fs::read_to_string(self.at().join(f)).unwrap())
            })
            .collect();
        tree.sort();
        tree
    }

    fn program(&self) -> Option<String> {
        std::fs::read_to_string(self.at().join(PROGRAM)).ok()
    }

    /// The tree before, and after a whole update.
    fn both() -> (Tree, Tree) {
        let copy = Copy::new();
        let old = copy.tree();
        prepare(&copy.zip(), &copy.at()).unwrap();
        assert_eq!(copy.tree(), old, "prepared, and nothing has changed");
        exchange(&copy.at()).unwrap();
        (old, copy.tree())
    }
}

/// Which step of the disk fails.
#[derive(Clone, Copy, Debug)]
enum Disk {
    Usual,
    /// One name to a file, as on FAT32.
    OneName,
    /// The same, and the program still runs: nothing can take its name while it is there.
    OneNameRunning,
}

/// From the `n`-th step on nothing works any more: the computer has stopped. What the disk is like
/// holds before. The counter says how many steps there were.
fn stop_at(n: usize, disk: Disk, program: PathBuf) -> Rc<Cell<usize>> {
    let steps = Rc::new(Cell::new(0));
    let count = steps.clone();
    super::disk::BEFORE.set(Some(Box::new(move |step, at| {
        count.set(count.get() + 1);
        if count.get() >= n {
            return Err(std::io::Error::other("stopped"));
        }
        match disk {
            Disk::OneName | Disk::OneNameRunning if step == "hard link" => {
                Err(ErrorKind::Unsupported.into())
            }
            Disk::OneNameRunning if step == "rename" && at == program && at.exists() => {
                Err(ErrorKind::PermissionDenied.into())
            }
            _ => Ok(()),
        }
    })));
    steps
}

fn works_again() {
    super::disk::BEFORE.set(None);
}

#[test]
fn an_update_replaces_its_files_and_keeps_the_persons() {
    let (old, new) = Copy::both();
    let has = |tree: &Tree, name: &str, content: &str| {
        assert!(tree.contains(&(name.into(), content.into())), "{tree:?}");
    };
    has(&old, "licences/a.txt", "old a");
    for (name, content) in [
        (PROGRAM, "new program"),
        ("README.txt", "new words"),
        ("licences/a.txt", "new a"),
        ("licences/b.txt", "new b"),
        ("licences/gone.txt", "only the old one has it"),
        ("mine.txt", "the person's too"),
    ] {
        has(&new, name, content);
    }
    let copy = Copy::new();
    prepare(&copy.zip(), &copy.at()).unwrap();
    exchange(&copy.at()).unwrap();
    let data = std::fs::read_to_string(copy.at().join("data/settings.json")).unwrap();
    assert_eq!(data, "the person's");
    // The old ones wait for the new version's word.
    assert_eq!(settle(&copy.at()), Settled::Confirm);
    let old = copy.at().join(WORK).join("old").join(PROGRAM);
    assert_eq!(std::fs::read_to_string(old).unwrap(), "old program");
    assert!(confirm(&copy.at()));
    assert!(!copy.at().join(WORK).exists());
    assert_eq!(copy.tree(), new);
    assert_eq!(settle(&copy.at()), Settled::Nothing);
    assert!(!roll_back(&copy.at()), "nothing to go back to");
    assert!(confirm(&copy.at()));
}

#[test]
fn a_new_version_that_ends_at_once_is_put_back() {
    let copy = Copy::new();
    let old = copy.tree();
    prepare(&copy.zip(), &copy.at()).unwrap();
    exchange(&copy.at()).unwrap();
    assert!(roll_back(&copy.at()));
    assert_eq!(copy.tree(), old);
    assert_eq!(settle(&copy.at()), Settled::Nothing);
}

/// The computer stops before any step of the exchange, or of the way back: the program is at its
/// name, and the next start makes the rest its version's, whole. Only a program that runs on a disk
/// with one name to a file has a moment without one, and its content is then kept in the folder.
#[test]
fn a_stop_at_any_step_leaves_one_whole_version() {
    let (old, new) = Copy::both();
    for disk in [Disk::Usual, Disk::OneName, Disk::OneNameRunning] {
        for back in [false, true] {
            let (mut n, mut gaps, mut ends) = (0, 0, [0, 0]);
            loop {
                n += 1;
                let what = format!("{disk:?}, back: {back}, step {n}");
                let copy = Copy::new();
                let at = copy.at();
                prepare(&copy.zip(), &at).unwrap();
                if back {
                    exchange(&at).unwrap();
                }
                let steps = stop_at(n, disk, at.join(PROGRAM));
                let done = if back {
                    roll_back(&at)
                } else {
                    exchange(&at).is_ok()
                };
                works_again();
                let stopped = steps.get() >= n;
                let Some(program) = copy.program() else {
                    assert!(matches!(disk, Disk::OneNameRunning), "{what}");
                    let kept = at.join(WORK).join("old").join(PROGRAM);
                    assert_eq!(std::fs::read_to_string(kept).unwrap(), "old program");
                    gaps += 1;
                    continue;
                };
                let settled = settle(&at);
                assert_ne!(settled, Settled::Later, "{what}");
                let tree = copy.tree();
                if program == "new program" {
                    assert_eq!((settled, &tree), (Settled::Confirm, &new), "{what}");
                    assert!(confirm(&at), "{what}");
                    ends[1] += 1;
                } else {
                    assert_eq!(tree, old, "{what}");
                    ends[0] += 1;
                }
                assert!(!at.join(WORK).exists(), "{what}: something is left");
                if !stopped {
                    assert!(done, "{what}");
                    break;
                }
            }
            assert!(n > 5, "{disk:?}, {back}: only {n} steps");
            assert!(ends[0] > 0 && ends[1] > 0, "{disk:?}, {back}: {ends:?}");
            let gap = usize::from(matches!(disk, Disk::OneNameRunning));
            assert_eq!(gaps, gap, "{disk:?}, {back}");
        }
    }
}

/// The computer stops while the zip is unpacked beside the program: that was all of it.
#[test]
fn a_stop_while_it_is_prepared_changes_nothing() {
    let old = Copy::new().tree();
    let mut n = 0;
    loop {
        n += 1;
        let copy = Copy::new();
        let zip = copy.zip();
        let steps = stop_at(n, Disk::Usual, copy.at().join(PROGRAM));
        let done = prepare(&zip, &copy.at());
        works_again();
        assert_eq!(copy.tree(), old, "step {n}");
        if steps.get() < n {
            done.unwrap();
            break;
        }
        settle(&copy.at());
        assert_eq!(copy.tree(), old, "step {n}");
        assert!(!copy.at().join(WORK).exists(), "step {n}");
    }
    assert!(n > 10, "only {n} steps");
}

/// One step fails (a file in use, a full disk) and the rest work: the old version is whole again at
/// once, without a next start.
#[test]
fn a_step_that_fails_undoes_the_others() {
    let old = Copy::new().tree();
    for name in [PROGRAM, "README.txt", "licences/a.txt", "licences/b.txt"] {
        let copy = Copy::new();
        prepare(&copy.zip(), &copy.at()).unwrap();
        let place = copy.at().join(name);
        let mut refused = 0;
        super::disk::BEFORE.set(Some(Box::new(move |step, at| {
            // Neither over the old file nor once that is out of the way; back again it goes.
            if step == "rename" && at == place && refused < 2 {
                refused += 1;
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(())
        })));
        let done = exchange(&copy.at());
        works_again();
        assert!(done.is_err(), "{name}");
        assert_eq!(copy.tree(), old, "{name}");
        assert_eq!(state(&copy.at()), State::None, "{name}");
        assert!(!copy.at().join(WORK).exists(), "{name}");
    }
}

/// The computer stopped just as the program had got its second name. The program that starts next
/// holds its file, so that name stays; the next update still goes through, and takes it away.
#[test]
fn a_second_name_of_the_program_left_behind_stops_no_later_update() {
    let copy = Copy::new();
    let at = copy.at();
    prepare(&copy.zip(), &at).unwrap();
    let old = at.join(WORK).join("old");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::hard_link(at.join(PROGRAM), old.join(PROGRAM)).unwrap();
    std::fs::write(at.join(WORK).join("began"), "").unwrap();
    super::disk::BEFORE.set(Some(Box::new(|step, _| {
        if step == "remove folder" {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok(())
    })));
    assert_eq!(settle(&at), Settled::Undone);
    // As the running program holds it.
    std::fs::create_dir_all(&old).unwrap();
    let _ = std::fs::hard_link(at.join(PROGRAM), old.join(PROGRAM));
    std::fs::remove_dir_all(at.join(WORK).join("new")).unwrap();
    std::fs::remove_dir_all(at.join(WORK).join("in")).unwrap();
    prepare(&copy.zip(), &at).unwrap();
    works_again();
    exchange(&at).unwrap();
    assert_eq!(copy.program().unwrap(), "new program");
    assert!(roll_back(&at));
    assert_eq!(copy.program().unwrap(), "old program");
}

/// Somebody else's file came to a new file's name meanwhile: it isn't overwritten or removed.
#[test]
fn a_file_that_came_meanwhile_stays() {
    let copy = Copy::new();
    prepare(&copy.zip(), &copy.at()).unwrap();
    let mine = copy.at().join("licences/b.txt");
    std::fs::write(&mine, "mine").unwrap();
    assert!(exchange(&copy.at()).is_err());
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
    assert_eq!(copy.program().unwrap(), "old program");
}

/// A file of the person's has the name of one the release brings: nothing is touched, now or when a
/// version confirms.
#[test]
fn a_persons_file_with_a_new_files_name_stops_it() {
    let copy = Copy::new();
    let old = copy.tree();
    let zip = zip_of(
        &copy.dir.path().join("n.zip"),
        &[(PROGRAM, "new program"), ("Mine.txt", "the release's")],
    );
    let got = prepare(&zip, &copy.at());
    assert!(
        matches!(&got, Err(Error::NameTaken(f)) if f == "Mine.txt"),
        "{got:?}"
    );
    assert_eq!(copy.tree(), old);
    assert!(!copy.at().join(WORK).exists());
}

/// An antivirus takes the waiting files away: that is no new version. Nothing is confirmed, the
/// helper's exchange fails, and the next start clears up without touching a file.
#[test]
fn waiting_files_that_are_gone_are_no_update() {
    for all in [true, false] {
        let copy = Copy::new();
        let (at, old) = (copy.at(), copy.tree());
        prepare(&copy.zip(), &at).unwrap();
        let new = at.join(WORK).join("new");
        if all {
            std::fs::remove_dir_all(&new).unwrap();
        } else {
            std::fs::remove_file(new.join(PROGRAM)).unwrap();
        }
        assert_eq!(state(&at), State::Waiting);
        assert!(!confirm(&at));
        // A file somebody made since, at a new file's name, stays.
        let mine = at.join("licences/b.txt");
        std::fs::write(&mine, "mine").unwrap();
        assert_eq!(settle(&at), Settled::NeverBegan);
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
        std::fs::remove_file(&mine).unwrap();
        assert_eq!(copy.tree(), old);

        prepare(&copy.zip(), &at).unwrap();
        std::fs::remove_file(new.join(PROGRAM)).unwrap();
        assert!(exchange(&at).is_err());
        assert_eq!(copy.tree(), old);
        assert_eq!(state(&at), State::None);
    }
}

/// An update that waits is replaced by the next one; one in place, not confirmed, isn't.
#[test]
fn a_new_update_takes_the_place_of_one_that_waits() {
    let copy = Copy::new();
    let old = copy.tree();
    prepare(&copy.zip(), &copy.at()).unwrap();
    prepare(&copy.zip(), &copy.at()).unwrap();
    assert_eq!(state(&copy.at()), State::Waiting);
    abandon(&copy.at());
    assert_eq!(state(&copy.at()), State::None);
    assert_eq!(copy.tree(), old);
    assert!(exchange(&copy.at()).is_err(), "nothing waits");

    prepare(&copy.zip(), &copy.at()).unwrap();
    exchange(&copy.at()).unwrap();
    assert!(prepare(&copy.zip(), &copy.at()).is_err());
    abandon(&copy.at());
    assert_eq!(state(&copy.at()), State::Placed);
}

#[test]
fn a_zip_or_a_folder_without_the_program_changes_nothing() {
    let copy = Copy::new();
    let old = copy.tree();
    let other = zip_of(&copy.dir.path().join("o.zip"), &[("README.txt", "x")]);
    let got = prepare(&other, &copy.at());
    assert!(matches!(got, Err(Error::BadRelease(_))), "{got:?}");
    assert_eq!(copy.tree(), old);
    let renamed = copy.at().join("cleaner.exe");
    std::fs::rename(copy.at().join(PROGRAM), renamed).unwrap();
    assert!(prepare(&copy.zip(), &copy.at()).is_err());
    assert!(!copy.at().join(WORK).exists());
}

/// A list nobody wrote so is no reason to touch any file.
#[test]
fn a_damaged_list_moves_nothing() {
    for list in [
        "?README.txt\n",
        "=../out.txt\n",
        "+C:/x\n",
        "=/x\n",
        "=\n",
        "\n",
    ] {
        let copy = Copy::new();
        let old = copy.tree();
        std::fs::create_dir(copy.at().join(WORK)).unwrap();
        std::fs::write(copy.at().join(WORK).join("list"), list).unwrap();
        assert_eq!(settle(&copy.at()), Settled::Later, "{list:?}");
        assert_eq!(state(&copy.at()), State::None);
        assert!(!roll_back(&copy.at()));
        assert_eq!(copy.tree(), old);
    }
}

/// Run as a program of its own by the test below: it waits for its input to close.
#[test]
fn waits_when_told_to() {
    if std::env::var_os("MCL_TEST_RUNS_AS_PROGRAM").is_some() {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    }
}

/// The program really runs (as the helper and the crash monitor do) while its file is exchanged and
/// put back.
#[cfg(windows)]
#[test]
fn a_program_that_runs_is_exchanged_and_put_back() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let copy = Copy::new();
    let program = copy.at().join(PROGRAM);
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let size = std::fs::metadata(&program).unwrap().len();
    let mut runs = std::process::Command::new(&program)
        .args(["--exact", "exchange::tests::waits_when_told_to"])
        .env("MCL_TEST_RUNS_AS_PROGRAM", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    // It runs: Windows won't have its file written.
    assert!(
        std::fs::OpenOptions::new()
            .write(true)
            .open(&program)
            .is_err()
    );
    prepare(&copy.zip(), &copy.at()).unwrap();
    exchange(&copy.at()).unwrap();
    assert_eq!(copy.program().unwrap(), "new program");
    assert!(runs.try_wait().unwrap().is_none(), "it ended");
    assert!(roll_back(&copy.at()));
    assert_eq!(std::fs::metadata(&program).unwrap().len(), size);
    drop(runs.stdin.take());
    assert!(runs.wait().unwrap().success());
}
