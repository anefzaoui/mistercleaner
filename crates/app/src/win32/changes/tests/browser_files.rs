//! A browser's file that is no database goes as a set of one, with the browser's lock files
//! (`Kind::BrowserFile`, #19). The plan looks only at its locks, so the engine has to refuse for it
//! what it refuses for a single file.

use std::collections::HashSet;
use std::time::SystemTime;

use mcl_changes::{Action, Change, Engine, Exclusions, Outcome, Refusal, SysError};
use mcl_cleaners::{Env, Item, MemoryRegistry, Options};

use super::super::super::tests::junction;
use super::engine::World;
use crate::cleaning::account::protect;
use crate::cleaning::contents::RealFiles;
use crate::cleaning::plan::{self, plan};

#[test]
fn a_browser_file_is_checked_like_a_single_file() {
    let w = World::new();
    // As Analyze lists it: a temporary folder can be named by its short name.
    let work = mcl_cleaners::real_path(&w.work()).unwrap();
    let outside = w.root().join("outside");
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
        let path = home.join("read-only.tmp");
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&path, rights).unwrap();
    }

    let parsed = mcl_cleaners::winapp2::parse(
        "test",
        "[Demo *]\nLangSecRef=3021\nFileKey1=%AppData%|*.tmp|RECURSE\n",
    );
    let mut item = parsed.items[0].clone();
    item.unread = false;
    let items: [&Item; 1] = [&item];
    let env = Env::new().with("AppData", work.to_str().unwrap());
    let registry = MemoryRegistry::default();
    let own = protect(&w.root().join("own")).unwrap();
    let analysis =
        mcl_cleaners::analyze(&items, &env, &registry, &own, &Options::default()).unwrap();
    let made = plan(&plan::Ask {
        items: &items,
        analysis: &analysis,
        env: &env,
        registry: &registry,
        open: &HashSet::new(),
        excluded: &Exclusions::default(),
        contents: &RealFiles { stop: || false },
        stop: &|| false,
        now: SystemTime::now(),
    })
    .unwrap();
    assert_eq!(made.stays, []);
    // The browser's are sets of one, each with the browser's lock file.
    assert_eq!(made.sets.len(), 4);
    for set in &made.sets {
        assert_eq!(
            (set.first, &set.locks[..]),
            (set.last, &[browser.join("lockfile")][..])
        );
        let (change, _) = &made.changes[set.first as usize - 1];
        assert!(change.path().unwrap().0.starts_with(&browser), "{change:?}");
    }
    // After that look, a folder is moved away and a link to it put in its place. (Files of this size
    // aren't opened for the plan, so the engine has to refuse the link.)
    for (n, home) in homes.iter().enumerate() {
        let far = outside.join(n.to_string());
        std::fs::rename(home.join("link"), &far).unwrap();
        junction(&home.join("link"), &far);
    }
    let changes: Vec<Change> = made.changes.into_iter().map(|(change, _)| change).collect();
    assert_eq!(changes.len(), 8);

    let exclusions = Exclusions {
        paths: homes.iter().map(|h| h.join("excluded.tmp")).collect(),
        keys: Vec::new(),
    };
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let preview = engine.preview_excluding("Test", changes, exclusions);
    for item in preview.items() {
        let Change::Clean { path, .. } = &item.change else {
            panic!("{}", item.text())
        };
        let want = match path.file_name().unwrap().to_str().unwrap() {
            "goes.tmp" => Action::Apply,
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
    // One of each kind went, the six stay.
    let gone: Vec<_> = listed.iter().filter(|path| !path.exists()).collect();
    assert_eq!(gone, [&listed[0], &listed[4]]);
}
