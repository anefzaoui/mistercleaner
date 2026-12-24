//! The helper without a helper: made-up programs in a folder of the test's own, and a lock that is
//! only a word.

use std::cell::{Cell, RefCell};
use std::io::Write;

use super::*;

const LIMITS: Limits = Limits {
    end: Duration::from_millis(300),
    window: Duration::from_millis(300),
};

/// A program that runs, or has ended.
struct Fake(bool);

impl Started for Fake {
    fn ended(&mut self) -> bool {
        self.0
    }
}

/// An old copy with an update that waits beside it.
fn waiting() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().join("program");
    std::fs::create_dir(&at).unwrap();
    std::fs::write(at.join(PROGRAM), "old").unwrap();
    std::fs::write(at.join("README.txt"), "old").unwrap();
    let zip = dir.path().join("new.zip");
    let mut w = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    for name in [PROGRAM, "README.txt"] {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"new").unwrap();
    }
    w.finish().unwrap();
    exchange::prepare(&std::fs::File::open(&zip).unwrap(), &at).unwrap();
    (dir, at)
}

fn both(at: &Path) -> [String; 2] {
    [PROGRAM, "README.txt"].map(|f| std::fs::read_to_string(at.join(f)).unwrap())
}

#[test]
fn it_waits_for_the_app_then_starts_the_new_version_which_confirms() {
    let (_dir, at) = waiting();
    let tries = Cell::new(0);
    let lock = || {
        tries.set(tries.get() + 1);
        assert_eq!(both(&at), ["old", "old"], "changed while the app runs");
        if tries.get() < 3 {
            return Err(LockError::Held);
        }
        Ok(())
    };
    let mut started = Vec::new();
    let start = |program: &Path, args: &[String]| {
        started.push((program.to_owned(), args.to_vec()));
        assert_eq!(both(&at), ["new", "new"]);
        assert!(exchange::confirm(&at));
        Ok(Fake(false))
    };
    assert_eq!(finish(&at, lock, start, LIMITS), End::Updated);
    assert_eq!(started, [(at.join(PROGRAM), vec![])]);
    assert_eq!(both(&at), ["new", "new"]);
}

#[test]
fn an_app_that_doesnt_end_is_left_as_it_is() {
    let (_dir, at) = waiting();
    let held = || Err::<(), _>(LockError::Held);
    let never = |_: &Path, _: &[String]| -> std::io::Result<Fake> { panic!("started") };
    assert_eq!(finish(&at, held, never, LIMITS), End::NothingChanged);
    let denied = || Err::<(), _>(LockError::Denied("not yours".into()));
    assert_eq!(finish(&at, denied, never, LIMITS), End::NothingChanged);
    assert_eq!(both(&at), ["old", "old"]);
    assert_eq!(exchange::state(&at), State::Waiting);
}

/// The new version ends before its window is there, or isn't started at all: the old one is back,
/// and starts with the reason.
#[test]
fn a_new_version_that_doesnt_start_gives_way_to_the_old_one() {
    for starts in [true, false] {
        let (_dir, at) = waiting();
        let args = RefCell::new(Vec::new());
        let start = |_: &Path, with: &[String]| {
            args.borrow_mut().push((both(&at), with.to_vec()));
            if with.is_empty() && !starts {
                return Err(std::io::Error::other("it isn't a program"));
            }
            Ok(Fake(true))
        };
        let end = finish(&at, || Ok(()), start, LIMITS);
        assert_eq!(end, End::Undone(Why::DidNotStart));
        let args = args.into_inner();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], (["new", "new"].map(String::from), vec![]));
        assert_eq!(args[1].0, ["old", "old"]);
        assert_eq!(told(&args[1].1), Some(Why::DidNotStart));
        assert_eq!(exchange::state(&at), State::None);
    }
}

/// Its window takes long, or another copy of it runs by now: nothing is undone under it.
#[test]
fn a_new_version_that_runs_is_never_undone() {
    let (_dir, at) = waiting();
    let start = |_: &Path, _: &[String]| Ok(Fake(false));
    assert_eq!(finish(&at, || Ok(()), start, LIMITS), End::LeftAlone);
    assert_eq!(both(&at), ["new", "new"]);

    let (_dir, at) = waiting();
    let tries = Cell::new(0);
    let lock = || {
        tries.set(tries.get() + 1);
        match tries.get() {
            1 => Ok(()),
            _ => Err(LockError::Held),
        }
    };
    let ended = |_: &Path, _: &[String]| Ok(Fake(true));
    assert_eq!(finish(&at, lock, ended, LIMITS), End::LeftAlone);
    assert_eq!(both(&at), ["new", "new"]);
    assert_eq!(exchange::state(&at), State::Placed);
}

/// A file can't be put in its place: the old version is whole, and starts with the reason.
#[cfg(windows)]
#[test]
fn a_file_in_use_undoes_it() {
    use std::os::windows::fs::OpenOptionsExt;
    let (_dir, at) = waiting();
    // Held as another copy holds its program: nobody may take its name.
    let mut how = std::fs::OpenOptions::new();
    let held = how
        .read(true)
        .share_mode(1)
        .open(at.join(PROGRAM))
        .unwrap();
    let mut started = Vec::new();
    let start = |_: &Path, args: &[String]| {
        started.push(args.to_vec());
        Ok(Fake(false))
    };
    let end = finish(&at, || Ok(()), start, LIMITS);
    assert!(matches!(end, End::Undone(_)), "{end:?}");
    assert_eq!(started.len(), 1);
    assert!(told(&started[0]).is_some());
    drop(held);
    assert_eq!(both(&at), ["old", "old"]);
}

#[test]
fn a_reason_comes_through_the_command_line() {
    for why in Why::ALL {
        let args = [
            "--theme".to_owned(),
            "dark".to_owned(),
            format!("{UNDONE}{}", why.word()),
        ];
        assert_eq!(told(&args), Some(why));
        assert!(!why.words().is_empty());
    }
    assert_eq!(told(&["/update-undone=<b>".to_owned()]), None);
    assert_eq!(told(&[]), None);
    let of = |e: std::io::Error| Why::of(&mcl_update::Error::Io(e));
    assert_eq!(of(std::io::ErrorKind::StorageFull.into()), Why::Full);
    assert_eq!(of(std::io::ErrorKind::PermissionDenied.into()), Why::Rights);
    #[cfg(windows)]
    assert_eq!(of(std::io::Error::from_raw_os_error(32)), Why::InUse);
}
