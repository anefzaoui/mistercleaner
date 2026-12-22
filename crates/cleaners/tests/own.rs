//! Mister Cleaner's own folders are never matched (#48), whatever an item says and however the
//! place is spelled. Everything is made up in a temporary folder.
#![cfg(windows)]

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mcl_cleaners::{
    Analysis, Env, HardLinks, Item, Links, MemoryRegistry, NoRegistry, NotProtected, Options,
    OwnFolders, RegKey, RegistryView, Target, ValueText, winapp2,
};

/// Analyze with `own` as Mister Cleaner's folders, the first of them its program's.
fn analyze(
    f: &Fixture,
    items: &[&Item],
    registry: &dyn RegistryView,
    own: &[PathBuf],
) -> Result<Analysis, NotProtected> {
    let own = OwnFolders::new(&own[0], None, own[1..].to_vec(), f.names.clone())?;
    mcl_cleaners::analyze(items, &f.env, registry, &own, &Options::default())
}

/// The files with several names, as the app would read them from the disk: each set is one file.
#[derive(Default)]
struct Names {
    sets: Mutex<Vec<Vec<PathBuf>>>,
    unknown: Mutex<Vec<PathBuf>>,
}

impl HardLinks for Names {
    fn of(&self, path: &Path) -> Links {
        if self.unknown.lock().unwrap().iter().any(|p| p == path) {
            return Links::Unknown;
        }
        let sets = self.sets.lock().unwrap();
        match sets.iter().position(|s| s.iter().any(|p| p == path)) {
            Some(n) => Links::Several {
                volume: 1,
                id: n as u128,
            },
            None => Links::One,
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Env,
    names: Arc<Names>,
}

const DATA: &str = r"Roaming\MisterCleaner";
const PROGRAM: &str = r"Local\Programs\Mister Cleaner";

impl Fixture {
    /// Mister Cleaner's two folders, with a file of each kind in them.
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(dir.path()).unwrap();
        let at = |rel: &str| root.join(rel).display().to_string();
        let env = Env::new()
            .with("LocalAppData", at("Local"))
            .with("AppData", at("Roaming"));
        let f = Fixture {
            _dir: dir,
            root,
            env,
            names: Arc::default(),
        };
        for name in [
            "settings.json",
            "settings.json.bak",
            r"logs\mcl.log",
            r"crashes\one.dmp",
            r"updates\setup.tmp",
        ] {
            f.file(&format!(r"{DATA}\{name}"), 100);
        }
        f.file(&format!(r"{PROGRAM}\mistercleaner.exe"), 100);
        f.file(&format!(r"{PROGRAM}\old.log"), 100);
        f
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn own(&self) -> [PathBuf; 2] {
        [self.at(PROGRAM), self.at(DATA)]
    }

    fn file(&self, rel: &str, size: usize) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![b'x'; size]).unwrap();
        p
    }

    /// `to` as another name of the file `from`, on the disk and for [`Names`].
    fn hard_link(&self, from: &str, to: &str) -> PathBuf {
        let (from, to) = (self.at(from), self.at(to));
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::hard_link(&from, &to).unwrap();
        let mut sets = self.names.sets.lock().unwrap();
        sets.push(vec![from, to.clone()]);
        to
    }
}

fn item(keys: &str) -> Item {
    let mut p = winapp2::parse("t.ini", &format!("[Broad *]\nLangSecRef=3021\n{keys}\n"));
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    p.items.remove(0)
}

/// Every file and folder listed.
fn listed(a: &Analysis) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = a.items[0]
        .targets
        .iter()
        .filter_map(|t| match t {
            Target::File { path, .. } | Target::Folder { path } => Some(path.clone()),
            _ => None,
        })
        .collect();
    all.sort();
    all
}

fn cmd(args: &str) -> String {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("/C")
        .raw_arg(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn junction(link: &Path, target: &Path) {
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    cmd(&format!(
        "mklink /J \"{}\" \"{}\"",
        link.display(),
        target.display()
    ));
}

/// The 8.3 form of a path; the path itself where the volume keeps none.
fn short(path: &Path) -> PathBuf {
    cmd(&format!("for %I in (\"{}\") do @echo %~sI", path.display())).into()
}

#[test]
fn broad_rules_list_and_count_only_what_is_not_ours() {
    let f = Fixture::new();
    let theirs = [
        f.file(r"Roaming\App\notes.bak", 1),
        f.file(r"Roaming\App\logs\app.log", 2),
        f.file(r"Local\App\x.tmp", 4),
    ];
    for (keys, expected) in [
        (r"FileKey1=%AppData%|*.bak|RECURSE", vec![0]),
        (r"FileKey1=%AppData%|*.log;*.tmp|RECURSE", vec![1]),
        (r"FileKey1=%LocalAppData%|*.*|RECURSE", vec![2]),
        (r"FileKey1=%AppData%\*|*.*|RECURSE", vec![0, 1]),
        (r"FileKey1=%AppData%\Mister*|*|REMOVESELF", vec![]),
        (r"FileKey1=%AppData%\MisterCleaner\logs|*", vec![]),
        (r"FileKey1=%LocalAppData%\Programs\*|*.exe;*.log", vec![]),
    ] {
        let a = analyze(&f, &[&item(keys)], &NoRegistry, &f.own()).unwrap();
        let mut paths: Vec<PathBuf> = expected.iter().map(|n| theirs[*n].clone()).collect();
        paths.sort();
        assert_eq!(listed(&a), paths, "{keys}");
        let bytes: u64 = expected.iter().map(|n| 1u64 << n).sum();
        assert_eq!(
            (a.files(), a.bytes()),
            (paths.len() as u64, bytes),
            "{keys}"
        );
        assert!(a.items[0].skipped.protected > 0, "{keys}");
    }
}

/// A rule that removes a folder with all in it: no folder above ours is ever handed on.
#[test]
fn a_folder_that_holds_ours_is_never_a_target() {
    let f = Fixture::new();
    let gone = f.file(r"Local\Programs\Other\a.bin", 1);
    let a = analyze(
        &f,
        &[&item("FileKey1=%LocalAppData%|*|REMOVESELF")],
        &NoRegistry,
        &f.own(),
    )
    .unwrap();
    assert_eq!(listed(&a), [gone.parent().unwrap().to_path_buf(), gone]);
}

#[test]
fn every_spelling_of_our_folder_protects_it() {
    let f = Fixture::new();
    let data = f.at(DATA);
    let text = data.display().to_string();
    let link = f.at(r"Elsewhere\link");
    junction(&link, &data);
    let all = item(r"FileKey1=%AppData%|*|RECURSE");
    let program = f.at(PROGRAM);
    for spelled in [
        text.to_uppercase(),
        text.to_lowercase(),
        text.replace('\\', "/"),
        format!("{text}\\"),
        format!("{text}."),
        format!("{text} "),
        format!(r"\\?\{text}"),
        format!(r"{text}\logs\.."),
        short(&data).display().to_string(),
        link.display().to_string(),
    ] {
        let own = [program.clone(), spelled.clone().into()];
        let a = analyze(&f, &[&all], &NoRegistry, &own).unwrap();
        assert_eq!(listed(&a), [] as [PathBuf; 0], "{spelled}");
    }
    // Not vacuous: without it, the five files are there.
    let a = analyze(&f, &[&all], &NoRegistry, &[program]).unwrap();
    assert_eq!(a.files(), 5);
}

#[test]
fn a_link_that_leads_into_our_folder_lists_nothing() {
    let f = Fixture::new();
    junction(&f.at(r"Local\App\in"), &f.at(DATA));
    junction(&f.at(r"Local\App\logs"), &f.at(DATA).join("logs"));
    for keys in [
        r"FileKey1=%LocalAppData%\App|*|RECURSE",
        r"FileKey1=%LocalAppData%\App\in|*|RECURSE",
        r"FileKey1=%LocalAppData%\App\*|*",
        r"FileKey1=%LocalAppData%\App\in\logs|*",
    ] {
        let a = analyze(&f, &[&item(keys)], &NoRegistry, &f.own()).unwrap();
        assert_eq!(listed(&a), [] as [PathBuf; 0], "{keys}");
    }
}

/// `MisterCleaner.` can be made through `\\?\`; Windows then reads what is asked of it as asked of
/// `MisterCleaner`. The walk doesn't go by such a name.
#[test]
fn a_folder_whose_name_windows_reads_as_ours_is_left_out() {
    let f = Fixture::new();
    for end in [".", " "] {
        let odd = format!(r"\\?\{}{end}", f.at(DATA).display());
        fs::create_dir(&odd).unwrap();
        for keys in [
            r"FileKey1=%AppData%|*|RECURSE",
            r"FileKey1=%AppData%\*|*",
            r"FileKey1=%AppData%|*|REMOVESELF",
        ] {
            let a = analyze(&f, &[&item(keys)], &NoRegistry, &f.own()).unwrap();
            assert_eq!(listed(&a), [] as [PathBuf; 0], "{end:?} {keys}");
        }
        fs::remove_dir(&odd).unwrap();
    }
}

/// Emptying another name of our settings would empty them.
#[test]
fn a_hard_link_to_one_of_our_files_is_left_out() {
    let f = Fixture::new();
    let theirs = f.file(r"Local\App\a.log", 7);
    f.file(r"Local\App\two.log", 9);
    let both = f.hard_link(r"Local\App\two.log", r"Local\App\two-again.log");
    f.hard_link(&format!(r"{DATA}\settings.json"), r"Local\App\ours.log");
    let logs = item(r"FileKey1=%LocalAppData%\App|*.log");
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(
        listed(&a),
        [theirs.clone(), both.clone(), f.at(r"Local\App\two.log")]
    );
    assert_eq!(a.bytes(), 25);
    assert_eq!(a.items[0].skipped.protected, 1);

    // One of ours can't be read: no file with several names can be told from it.
    let unread = f.at(DATA).join("settings.json.bak");
    f.names.unknown.lock().unwrap().push(unread);
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(listed(&a), [theirs]);
}

/// A data folder that isn't there yet, on a way that passes through a link: known by its real
/// place when it is made while Analyze runs.
#[test]
fn a_folder_made_later_is_ours_by_its_real_place() {
    let f = Fixture::new();
    fs::create_dir_all(f.at(r"Local\Moved")).unwrap();
    junction(&f.at("Way"), &f.at(r"Local\Moved"));
    let own = [f.at(PROGRAM), f.at(r"Way\MisterCleaner\data")];
    struct Then<'a>(&'a Fixture);
    impl RegistryView for Then<'_> {
        fn value_text(&self, _: &RegKey, _: &str) -> ValueText {
            ValueText::NoText
        }
        fn key_exists(&self, _: &RegKey) -> bool {
            self.0.file(r"Local\Moved\MisterCleaner\data\a.log", 1);
            false
        }
        fn value_exists(&self, _: &RegKey, _: &str) -> bool {
            false
        }
    }
    let make = item(r"RegKey1=HKCU\Software\Vendor\App");
    let logs = item(r"FileKey1=%LocalAppData%\Moved|*.log|RECURSE");
    let a = analyze(&f, &[&make, &logs], &Then(&f), &own).unwrap();
    assert!(f.at(r"Local\Moved\MisterCleaner\data\a.log").exists());
    assert_eq!(a.items[1].targets, []);
}

#[test]
fn a_registry_item_that_points_at_our_folder_is_left_out() {
    let f = Fixture::new();
    let program = f.at(PROGRAM).display().to_string();
    junction(&f.at("Link"), &f.at(DATA));
    let key = |k: &str| RegKey::parse(k).unwrap();
    let mut reg = MemoryRegistry::default();
    let values = key(r"HKCU\Software\Vendor");
    for (name, text) in [
        ("Exe", format!("\"{program}\\mistercleaner.exe\" --x")),
        ("Upper", program.to_uppercase()),
        ("Slashes", format!("file:///{}", program.replace('\\', "/"))),
        ("Variable", r"%APPDATA%\MisterCleaner\logs".to_string()),
        ("Short", short(&f.at(DATA)).display().to_string()),
        ("Linked", format!("{}\\logs", f.at("Link").display())),
        (
            "Second",
            format!("C:\\run.exe \"{}\"", short(&f.at(DATA)).display()),
        ),
        ("Odd", "é:\\x C:\\a?b\\c".to_string()),
        ("Theirs", f.at(r"Local\App").display().to_string()),
        ("Neighbour", format!("{program}2\\a.exe")),
        ("Share", r"\\server\share\MisterCleaner".to_string()),
    ] {
        reg.add_text(&values, name, &text);
    }
    let named = format!("{program}\\mistercleaner.exe");
    reg.add_value(&values, &named);
    let (ours, other) = (
        key(r"HKCU\Software\Vendor\Paths\mistercleaner.exe"),
        key(r"HKCU\Software\Vendor\Paths\other.exe"),
    );
    reg.add_text(&ours, "", &named);
    reg.add_text(&other, "", r"C:\Other\other.exe");
    let mut keys = String::new();
    let names = [
        "Exe",
        "Upper",
        "Slashes",
        "Variable",
        "Short",
        "Linked",
        "Second",
        "Odd",
        "Theirs",
        "Neighbour",
        "Share",
        &named,
    ];
    for (n, name) in names.iter().enumerate() {
        keys += &format!("RegKey{}=HKCU\\Software\\Vendor|{name}\n", n + 1);
    }
    keys += "RegKey13=HKCU\\Software\\Vendor\\Paths\\mistercleaner.exe\n";
    keys += "RegKey14=HKCU\\Software\\Vendor\\Paths\\other.exe\n";
    let a = analyze(&f, &[&item(&keys)], &reg, &f.own()).unwrap();
    let left: Vec<String> = a.items[0]
        .targets
        .iter()
        .map(|t| match t {
            Target::RegistryValue { name, .. } => name.clone(),
            Target::RegistryKey { key } => key.to_string(),
            t => panic!("{t:?}"),
        })
        .collect();
    assert_eq!(
        left,
        ["Odd", "Theirs", "Neighbour", "Share", &other.to_string()]
    );
    assert_eq!(a.items[0].skipped.protected, 9);
}

/// Without folders it can be sure of, Analyze refuses: it never runs unprotected.
#[test]
fn own_folders_that_cannot_be_told_refuse_the_analysis() {
    let f = Fixture::new();
    let all = item(r"FileKey1=%AppData%|*|RECURSE");
    let refused =
        |own: PathBuf| analyze(&f, &[&all], &NoRegistry, &[f.at(PROGRAM), own]).unwrap_err();
    refused(PathBuf::new());
    refused(PathBuf::from("MisterCleaner"));
    refused(PathBuf::from(r"C:MisterCleaner"));
    // A link that leads nowhere now may lead anywhere later.
    let (target, link) = (f.at(r"Roaming\Away"), f.at("Broken"));
    fs::create_dir_all(&target).unwrap();
    junction(&link, &target);
    fs::remove_dir(&target).unwrap();
    refused(link.join("data"));
}

/// What was listed is checked again when it is about to be cleaned.
#[test]
fn the_plan_leaves_out_what_became_ours_since() {
    let f = Fixture::new();
    let stays = f.file(r"Local\App\a.log", 1);
    let linked = f.file(r"Local\App\b.log", 1);
    let swapped = f.file(r"Local\App\logs\mcl.log", 1);
    let logs = item(r"FileKey1=%LocalAppData%\App|*.log|RECURSE");
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(a.files(), 3);
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!((plan.targets.len(), plan.left_out.len()), (3, 0));
    assert_eq!(plan.own, f.own());

    fs::remove_file(&linked).unwrap();
    f.hard_link(&format!(r"{DATA}\logs\mcl.log"), r"Local\App\b.log");
    fs::rename(swapped.parent().unwrap(), f.at("Aside")).unwrap();
    junction(swapped.parent().unwrap(), &f.at(DATA).join("logs"));
    let plan = a.plan(&NoRegistry).unwrap();
    let paths = |t: &[Target]| -> Vec<PathBuf> {
        t.iter()
            .map(|t| match t {
                Target::File { path, .. } => path.clone(),
                t => panic!("{t:?}"),
            })
            .collect()
    };
    assert_eq!(paths(&plan.targets), [stays]);
    assert_eq!(paths(&plan.left_out), [linked, swapped]);
}

/// The protection costs a look at our own few files, nothing for each file listed.
#[test]
fn the_files_listed_cost_no_question_each() {
    let questions = |files: usize| {
        let f = Fixture::new();
        for n in 0..files {
            f.file(&format!(r"Local\App\{n}.log"), 1);
        }
        let logs = item(r"FileKey1=%LocalAppData%\App|*.log");
        let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
        assert_eq!(a.files(), files as u64);
        a.disk_questions
    };
    assert_eq!(questions(200), questions(2));
}
