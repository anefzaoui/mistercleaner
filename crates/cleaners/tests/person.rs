//! What the person excluded, and the files they keep for what is in them, on fixture folders in a
//! temporary folder: no item lists them, and the plan of a clean asks again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mcl_cleaners::{
    Analysis, Env, Exclude, HardLinks, Hive, Item, KeepsFile, Links, MemoryRegistry, NotProtected,
    Options, OwnFolders, Person, RegKey, Target, analyze, real_path, winapp2,
};

struct OneName;

impl HardLinks for OneName {
    fn of(&self, _: &Path) -> Links {
        Links::One
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Env,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = real_path(dir.path()).unwrap();
        let env = Env::new().with("LocalAppData", root.join("Local").display().to_string());
        Fixture {
            _dir: dir,
            root,
            env,
        }
    }

    fn file(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, b"x").unwrap();
        p
    }

    /// Analyze of the demo entry, for a person who keeps `person`.
    fn analyze(&self, person: Person, reg: &MemoryRegistry) -> Result<Analysis, NotProtected> {
        let elsewhere = std::env::temp_dir().join("Mister Cleaner tests, not made");
        let own = OwnFolders::new(&elsewhere, None, [], Arc::new(OneName)).unwrap();
        let options = Options {
            person,
            ..Options::default()
        };
        analyze(&[&item()], &self.env, reg, &own, &options)
    }
}

fn item() -> Item {
    let text = "[Demo *]\nLangSecRef=3021\n\
                FileKey1=%LocalAppData%\\App|*|REMOVESELF\n\
                RegKey1=HKCU\\Software\\Demo\\Recent\n\
                RegKey2=HKCU\\Software\\Demo|Last\n";
    let mut p = winapp2::parse("test.ini", text);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    p.items.remove(0)
}

fn registry() -> MemoryRegistry {
    let key = |k: &str| RegKey::parse(k).unwrap();
    let mut r = MemoryRegistry::default();
    r.add_key(&key(r"HKCU\Software\Demo\Recent"));
    r.add_value(&key(r"HKCU\Software\Demo"), "Last");
    r
}

fn paths(targets: &[Target]) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = targets
        .iter()
        .filter_map(|t| match t {
            Target::File { path, .. } | Target::Folder { path } => Some(path.clone()),
            _ => None,
        })
        .collect();
    all.sort();
    all
}

fn keys(targets: &[Target]) -> usize {
    targets.len() - paths(targets).len()
}

fn excludes(excludes: Vec<Exclude>) -> Person {
    Person {
        excludes,
        files: None,
    }
}

fn whole(hive: Hive) -> RegKey {
    RegKey {
        hive,
        path: String::new(),
    }
}

fn tree(folder: &Path, names: &[&str]) -> Exclude {
    Exclude::Tree {
        folder: folder.display().to_string(),
        names: names.iter().map(|n| n.to_string()).collect(),
    }
}

#[test]
fn what_the_person_excluded_is_listed_by_no_item() {
    let f = Fixture::new();
    let (a, b) = (f.file(r"Local\App\a.log"), f.file(r"Local\App\sub\b.txt"));
    let app = f.root.join(r"Local\App");
    let all = f.analyze(Person::default(), &registry()).unwrap();
    let all = &all.items[0].targets;
    assert_eq!(
        paths(all),
        [app.clone(), a.clone(), app.join("sub"), b.clone()]
    );
    assert_eq!(keys(all), 2);

    // A folder: nothing in it, and the folders around it stay too.
    let got = f
        .analyze(excludes(vec![tree(&app.join("sub"), &[])]), &registry())
        .unwrap();
    assert_eq!(paths(&got.items[0].targets), [a]);
    assert_eq!(got.items[0].skipped.excluded, 1);
    // A kind of file, on the whole drive.
    let drive = PathBuf::from(&app.display().to_string()[..3]);
    let got = f
        .analyze(excludes(vec![tree(&drive, &["*.LOG"])]), &registry())
        .unwrap();
    assert_eq!(paths(&got.items[0].targets), [app.join("sub"), b]);
}

#[test]
fn an_excluded_key_stays_and_a_whole_root_can_be_excluded() {
    let f = Fixture::new();
    f.file(r"Local\App\a.log");
    for (key, value, left) in [
        (r"HKCU\Software\Demo\Recent", None, 1),
        // Inside the key that would go whole.
        (r"HKCU\software\DEMO\Recent\Deep", None, 1),
        (r"HKCU\Software\Demo", Some("last"), 1),
        (r"HKCU\Software\Demo", None, 0),
        ("HKCU", None, 0),
        ("HKLM", None, 2),
    ] {
        let keep = Exclude::Registry {
            key: match key {
                "HKCU" => whole(Hive::CurrentUser),
                "HKLM" => whole(Hive::LocalMachine),
                key => RegKey::parse(key).unwrap(),
            },
            value: value.map(str::to_string),
        };
        let got = f.analyze(excludes(vec![keep]), &registry()).unwrap();
        assert_eq!(keys(&got.items[0].targets), left, "{key} {value:?}");
    }
}

/// Without the exclusion that can't be placed, what it keeps would be listed: nothing is.
#[test]
fn an_exclusion_that_cannot_be_placed_refuses_everything() {
    let f = Fixture::new();
    f.file(r"Local\App\a.log");
    for folder in [r"%NoSuchVariable%\x", r"relative\x", r"\\server\share\x"] {
        let why = f
            .analyze(excludes(vec![tree(Path::new(folder), &[])]), &registry())
            .unwrap_err();
        assert!(why.0.contains("your exclusions"), "{why}");
    }
}

/// Keeps every `Cookies` while it is told to, and counts how often it is asked.
struct Jar {
    keep: AtomicBool,
}

impl KeepsFile for Jar {
    fn asks_about(&self, path: &Path) -> bool {
        path.file_name().is_some_and(|n| n == "Cookies")
    }

    fn keeps(&self, _: &Path) -> bool {
        self.keep.load(Ordering::SeqCst)
    }
}

/// The browser got a cookie the person keeps after Analyze: the plan leaves its file out.
#[test]
fn the_plan_asks_again_what_the_person_keeps() {
    let f = Fixture::new();
    let (cookies, log) = (f.file(r"Local\App\Cookies"), f.file(r"Local\App\a.log"));
    let app = f.root.join(r"Local\App");
    let jar = Arc::new(Jar {
        keep: AtomicBool::new(false),
    });
    let person = Person {
        excludes: Vec::new(),
        files: Some(jar.clone()),
    };
    let listed = f.analyze(person.clone(), &registry()).unwrap();
    let all = [app, cookies.clone(), log.clone()];
    assert_eq!(paths(&listed.items[0].targets), all);
    assert_eq!(paths(&listed.plan(&registry()).unwrap().targets), all);

    jar.keep.store(true, Ordering::SeqCst);
    let plan = listed.plan(&registry()).unwrap();
    assert!(!paths(&plan.targets).contains(&cookies));
    assert_eq!(paths(&plan.left_out), [cookies.clone()]);
    // Kept from the start: neither it nor its folder is listed.
    let listed = f.analyze(person, &registry()).unwrap();
    assert_eq!(paths(&listed.items[0].targets), [log]);
}
