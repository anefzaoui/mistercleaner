//! A browser's file that is no database goes as a set of one, with the browser's lock files
//! (`Kind::BrowserFile`, #19). `sets::group` looks only at its locks, so the engine has to refuse
//! for it what it refuses for a single file.

use std::path::{Path, PathBuf};

use mcl_changes::{Action, Change, Engine, Exclusions, Outcome, Refusal, SysError};
use mcl_cleaners::sets::{Group, Kind, group};

use super::super::super::tests::junction;
use super::engine::World;
use crate::cleaning::contents::RealFiles;

/// The changes that clean what `groups` lets go, in its order, each file inside `root`.
fn cleaning(groups: &[Group], root: &Path) -> Vec<Change> {
    let clean = |path: &PathBuf| Change::Clean {
        path: path.clone(),
        root: root.to_owned(),
    };
    groups
        .iter()
        .flat_map(|g| match g {
            Group::Set(set) => set.files.iter().map(clean).collect(),
            Group::Single(path) => vec![clean(path)],
            Group::Stays { .. } => Vec::new(),
        })
        .collect()
}

#[test]
fn a_browser_file_is_checked_like_a_single_file() {
    let w = World::new();
    let (work, outside) = (w.work(), w.root().join("outside"));
    std::fs::create_dir(&outside).unwrap();
    let (browser, program) = (work.join("User Data"), work.join("Program"));
    let mut listed = Vec::new();
    // The browser is closed: its `lockfile` isn't there.
    let homes = [browser.join("Default"), program.clone()];
    for home in &homes {
        std::fs::create_dir_all(home.join("link")).unwrap();
        for name in ["goes.tmp", "read-only.tmp", "excluded.tmp", r"link\far.tmp"] {
            let path = home.join(name);
            std::fs::write(&path, b"a file").unwrap();
            listed.push(path);
        }
        // Of a size no database has: not opened when it is sorted.
        let path = home.join("database.tmp");
        std::fs::write(&path, b"SQLite format 3\0 and more").unwrap();
        listed.push(path);
        let path = home.join("read-only.tmp");
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&path, rights).unwrap();
    }

    let groups = group(&listed, &|_| false, &RealFiles { stop: || false });
    for g in &groups {
        match g {
            Group::Set(set) => {
                assert_eq!((set.kind, set.files.len()), (Kind::BrowserFile, 1));
                assert!(set.files[0].starts_with(&browser), "{set:?}");
                assert_eq!(set.locks, [browser.join("lockfile")]);
            }
            Group::Single(path) => assert!(path.starts_with(&program), "{path:?}"),
            Group::Stays { .. } => panic!("{g:?}"),
        }
    }
    // After that look, a folder is moved away and a link to it put in its place. (Where one is there
    // before, a browser's file already stays: how it starts isn't read through a link.)
    for (n, home) in homes.iter().enumerate() {
        let far = outside.join(n.to_string());
        std::fs::rename(home.join("link"), &far).unwrap();
        junction(&home.join("link"), &far);
    }
    let changes = cleaning(&groups, &work);
    assert_eq!(changes.len(), 10);

    let exclusions = Exclusions {
        paths: homes.iter().map(|h| h.join("excluded.tmp")).collect(),
        keys: Vec::new(),
    };
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let mut preview = engine.preview_excluding("Test", changes, exclusions);
    // One change for each group: a browser's file is a set of its own.
    for (n, g) in (1..).zip(&groups) {
        if matches!(g, Group::Set(_)) {
            preview = preview.together(n, n);
        }
    }
    for item in preview.items() {
        let Change::Clean { path, .. } = &item.change else {
            panic!("{}", item.text())
        };
        let want = match path.file_name().unwrap().to_str().unwrap() {
            "goes.tmp" | "database.tmp" => Action::Apply,
            "read-only.tmp" => Action::Refused(Refusal::ReadOnly),
            "excluded.tmp" => Action::Refused(Refusal::Excluded),
            _ => Action::Refused(Refusal::Link),
        };
        assert_eq!(item.action, want, "{}", path.display());
    }
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    // One of each kind went; the others stay, the databases too, found as they were to be moved.
    let gone: Vec<_> = listed.iter().filter(|path| !path.exists()).collect();
    assert_eq!(gone, [&listed[0], &listed[5]]);
}
