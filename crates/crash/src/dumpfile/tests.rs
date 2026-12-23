use super::*;

/// Windows' calls that all fail (the real ones are the app's, tested there).
const NONE: ByHandle = ByHandle {
    going: |_, _| Err(io::Error::other("not marked, by the test")),
    rename: |_, _| Err(io::Error::other("not renamed, by the test")),
};

const NAME: &str = "2026-11-01_04-12-09-freeze";

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Only our own staging names are ours: a dump, a report, and anything else in the folder aren't.
#[test]
fn only_our_own_staging_names_are_removed() {
    for ours in [
        "2026-11-01_04-12-09-crash.dmp.part",
        "2026-11-01_04-12-09-panic.txt.part",
        "2026-11-01_04-12-09-freeze.dmp-2.part",
        "2026-11-01_04-12-09-exit.txt-100.part",
    ] {
        assert!(is_staged(ours), "{ours}");
    }
    for other in [
        "2026-11-01_04-12-09-crash.dmp",
        "2026-11-01_04-12-09-crash.txt",
        "2026-11-01_04-12-09-crash.part",
        "2026-11-01_04-12-09-crash-2.dmp.part",
        "2026-11-01_04-12-09-crash.dmp-1.part",
        "2026-11-01_04-12-09-crash.dmp-02.part",
        "2026-11-01_04-12-09-crash.dmp-101.part",
        "2026-11-01_04-12-09-crash.dmp.part.txt",
        "2026-11-01_04-12-09-mine.dmp.part",
        "2026-11-01-04-12-09-crash.dmp.part",
        "x2026-11-01_04-12-09-crash.dmp.part",
        "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}crash.dmp.part",
        "crash.dmp.part",
        "offered.txt",
        ".part",
        "",
    ] {
        assert!(!is_staged(other), "{other}");
    }
    let dir = tempfile::tempdir().unwrap();
    let put = |name: &str| std::fs::write(dir.path().join(name), "x").unwrap();
    put(&format!("{NAME}.dmp.part"));
    put(&format!("{NAME}.txt.part"));
    put(&format!("{NAME}.dmp"));
    put("notes.part");
    // Not a file, for all its name.
    let folder = format!("{NAME}.dmp-2.part");
    std::fs::create_dir(dir.path().join(&folder)).unwrap();
    sweep(dir.path());
    assert_eq!(
        names(dir.path()),
        [format!("{NAME}.dmp"), folder, "notes.part".into()]
    );
}

/// The sweep leaves a file another monitor still writes: an app that crashed and was started again at
/// once has two monitors for a moment.
#[cfg(windows)]
#[test]
fn a_file_still_written_is_not_swept() {
    let dir = tempfile::tempdir().unwrap();
    let (file, staged) = stage(dir.path(), NAME, NONE).unwrap();
    assert_eq!(staged, dir.path().join(format!("{NAME}.dmp.part")));
    sweep(dir.path());
    assert!(staged.is_file(), "removed under its writer");
    drop(file);
    sweep(dir.path());
    assert!(names(dir.path()).is_empty(), "{:?}", names(dir.path()));
}

/// A dump that can't get its name is no dump: said, and nothing is left of it.
#[test]
fn a_dump_that_cant_be_placed_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    for (by, why) in [
        (NONE, "not marked, by the test"),
        (
            ByHandle {
                going: |file, going| {
                    if going {
                        (NONE.going)(file, true)
                    } else {
                        Ok(())
                    }
                },
                ..NONE
            },
            "not renamed, by the test",
        ),
    ] {
        let (file, staged) = stage(dir.path(), NAME, by).unwrap();
        let e = place(file, &staged, by).unwrap_err();
        assert_eq!(e.to_string(), why);
        assert!(names(dir.path()).is_empty(), "{:?}", names(dir.path()));
    }
}
