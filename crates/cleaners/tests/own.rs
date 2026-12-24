//! Mister Cleaner's own folders are never matched (#48), whatever an item says and whichever way
//! leads there. Everything is made up in a temporary folder.
#![cfg(windows)]

use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mcl_cleaners::{
    Analysis, Copies, Env, HardLinks, Item, Links, MemoryRegistry, NoRegistry, NotProtected,
    Options, OwnFolders, RegKey, RegistryView, Target, ValueText, winapp2,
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

/// `folder` denied to everyone, attributes included, for as long as this lives.
struct Denied {
    folder: PathBuf,
    /// Whether this process is refused. With the backup privilege on, Windows lets it read past any
    /// access rule: an elevated program has the privilege, and Git's bash turns it on for all it
    /// starts (CI's test step).
    refused: bool,
}

impl Denied {
    fn on(folder: &Path) -> Denied {
        cmd(&format!(
            "icacls \"{}\" /deny *S-1-1-0:(F)",
            folder.display()
        ));
        let opened = [
            fs::canonicalize(folder).map(drop),
            fs::read_dir(folder).map(drop),
        ];
        let refused = opened.iter().all(|o| {
            let kind = o.as_ref().err().map(std::io::Error::kind);
            kind == Some(std::io::ErrorKind::PermissionDenied)
        });
        // One or the other, for both ways to open it.
        assert!(refused || opened.iter().all(Result::is_ok), "{opened:?}");
        Denied {
            folder: folder.to_path_buf(),
            refused,
        }
    }
}

impl Drop for Denied {
    fn drop(&mut self) {
        cmd(&format!(
            "icacls \"{}\" /remove:d *S-1-1-0",
            self.folder.display()
        ));
    }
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

    // Nor one whose names can't be read, now that one of ours has another.
    f.names.unknown.lock().unwrap().push(theirs.clone());
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(listed(&a), [both.clone(), f.at(r"Local\App\two.log")]);
    f.names.unknown.lock().unwrap().clear();

    // One of ours can't be read: no file with several names can be told from it.
    let unread = f.at(DATA).join("settings.json.bak");
    f.names.unknown.lock().unwrap().push(unread);
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(listed(&a), [theirs]);
}

/// `%ProgramData%\Mister Cleaner-<random>` is open to administrators only, once the change engine has made
/// it: every other copy still analyzes, and still leaves it out. A process that no rule refuses
/// knows it by its real path instead, and can look at its files; it says so in the tests' output.
/// (Refused whatever the rights: `own.rs`' `a_folder_that_refuses_to_be_opened_is_still_ours`.)
#[test]
fn an_own_folder_this_account_cannot_open_is_known_by_its_name() {
    let f = Fixture::new();
    let theirs = f.file(r"Roaming\App\a.log", 1);
    let logs = item(r"FileKey1=%AppData%|*|RECURSE");
    let denied = Denied::on(&f.at(DATA));
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    assert_eq!(listed(&a), std::slice::from_ref(&theirs));
    if denied.refused {
        let later = [f.at(PROGRAM), f.at(DATA).join("later")];
        let a = analyze(&f, &[&logs], &NoRegistry, &later).unwrap();
        assert_eq!(listed(&a), std::slice::from_ref(&theirs));
    }

    // Its files can't be looked at: a file with several names may be one of them.
    let two = f.file(r"Roaming\App\two.log", 1);
    let again = f.hard_link(r"Roaming\App\two.log", r"Roaming\App\two-again.log");
    let a = analyze(&f, &[&logs], &NoRegistry, &f.own()).unwrap();
    if denied.refused {
        assert_eq!(listed(&a), [theirs]);
        assert_eq!(a.items[0].skipped.protected, 3);
    } else {
        assert_eq!(listed(&a), [theirs, again, two]);
        assert_eq!(a.items[0].skipped.protected, 1);
        // Straight to the error output: the test harness keeps what `eprintln!` writes.
        let _ = std::io::stderr().write_all(
            b"note: no access rule refuses this process (backup privilege): the denied own folder \
              was tested as one that opens\n",
        );
    }
}

/// Our files are looked at up to a number; beyond it, a file with several names may be one of the
/// rest. What the change engine holds is not ours but what it moved away, however much it is.
#[test]
fn beyond_five_thousand_own_entries_no_file_with_several_names_is_listed() {
    let f = Fixture::new();
    let one = f.file(r"Local\App\one.log", 1);
    let two = f.file(r"Local\App\two.log", 1);
    let again = f.hard_link(r"Local\App\two.log", r"Local\App\two-again.log");
    let held = f.file(&format!(r"{DATA}\changes\holding\1\0"), 1);
    let named = f.hard_link(
        &format!(r"{DATA}\changes\holding\1\0"),
        r"Local\App\held.log",
    );
    let holding = f.at(DATA).join(r"changes\holding");
    let logs = item("FileKey1=%LocalAppData%\\App|*.log\nFileKey2=%AppData%|*|RECURSE");
    let own = || OwnFolders::new(&f.at(PROGRAM), Some(&f.at(DATA)), [], f.names.clone()).unwrap();
    let seen = |own: &OwnFolders| {
        let o = Options::default();
        listed(&mcl_cleaners::analyze(&[&logs], &f.env, &NoRegistry, own, &o).unwrap())
    };
    let all = [named.clone(), one.clone(), again.clone(), two.clone()];
    // Without being told of the holding area, its files count as ours.
    assert_eq!(seen(&own()), [one.clone(), again.clone(), two.clone()]);
    let own = own().with_holding(holding.clone());
    assert_eq!(seen(&own), all);

    // The two folders have 12 entries, the holding area itself being one.
    for n in 0..4_988 {
        f.file(&format!(r"{DATA}\logs\{n}"), 0);
    }
    for n in 0..20 {
        f.file(&format!(r"{DATA}\changes\holding\2\{n}"), 0);
    }
    assert_eq!(seen(&own), all);
    f.file(&format!(r"{DATA}\logs\more"), 0);
    assert_eq!(seen(&own), [one]);
    assert!(held.exists());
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
    let why = format!(
        "{} passes through a link that leads nowhere",
        link.display()
    );
    for own in [link.clone(), link.join("")] {
        assert_eq!(refused(own).0, why);
    }
    assert!(refused(link.join("data")).0.ends_with("leads nowhere"));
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
    assert_eq!(paths(&plan.targets), std::slice::from_ref(&stays));
    assert_eq!(paths(&plan.left_out), std::slice::from_ref(&linked));
    // Its folder is a link now: what was listed isn't there, wherever the link leads.
    assert_eq!(paths(&plan.gone), std::slice::from_ref(&swapped));

    // A file that something else has deleted since is gone, not ours.
    fs::remove_file(&stays).unwrap();
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!(plan.targets, []);
    assert_eq!(paths(&plan.left_out), [linked]);
    assert_eq!(paths(&plan.gone), [stays, swapped]);
}

/// Our folder's way leads elsewhere since: what was listed there is ours now, and so is no longer
/// cleaned, nor a folder above it. And a folder that became a link isn't the folder listed.
#[test]
fn the_plan_goes_by_our_folders_and_the_folders_listed_as_they_are_then() {
    let f = Fixture::new();
    let file = f.file(r"Local\Now\deep\a.log", 1);
    let gone = f.file(r"Local\Swapped\b.log", 1);
    let stays = f.file(r"Local\Stays\c.log", 1);
    let (way, before) = (f.at("Way"), f.at("Before"));
    fs::create_dir_all(&before).unwrap();
    junction(&way, &before);
    let own = [f.at(PROGRAM), f.at(DATA), way.clone()];
    let folders = item(
        "FileKey1=%LocalAppData%\\Now|*|REMOVESELF\nFileKey2=%LocalAppData%\\Swapped|*|REMOVESELF\n\
         FileKey3=%LocalAppData%\\Stays|*|REMOVESELF",
    );
    let a = analyze(&f, &[&folders], &NoRegistry, &own).unwrap();
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!((plan.targets.len(), plan.left_out.len()), (7, 0));

    fs::remove_dir(&way).unwrap();
    junction(&way, file.parent().unwrap());
    fs::remove_file(&gone).unwrap();
    fs::remove_dir(gone.parent().unwrap()).unwrap();
    junction(gone.parent().unwrap(), &before);
    let plan = a.plan(&NoRegistry).unwrap();
    let paths = |t: &[Target]| -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = t
            .iter()
            .map(|t| match t {
                Target::File { path, .. } | Target::Folder { path } => path.clone(),
                t => panic!("{t:?}"),
            })
            .collect();
        paths.sort();
        paths
    };
    let with_folder = |p: &Path| [p.parent().unwrap().to_path_buf(), p.to_path_buf()];
    assert_eq!(paths(&plan.targets), with_folder(&stays));
    let mut left = vec![f.at(r"Local\Now")];
    left.extend(with_folder(&file));
    assert_eq!(paths(&plan.left_out), left);
    assert_eq!(paths(&plan.gone), with_folder(&gone));
}

/// A registry value, or a key's default value, that names our folder since.
#[test]
fn the_plan_reads_the_registry_again() {
    let f = Fixture::new();
    let key = |k: &str| RegKey::parse(k).unwrap();
    let (values, whole) = (
        key(r"HKCU\Software\Vendor\App"),
        key(r"HKCU\Software\Vendor\Paths\app.exe"),
    );
    let registry = |text: &str| {
        let mut reg = MemoryRegistry::default();
        reg.add_text(&values, "Exe", text);
        reg.add_text(&values, "Other", r"C:\Other\a.exe");
        reg.add_text(&whole, "", text);
        reg
    };
    let rules = item(
        "RegKey1=HKCU\\Software\\Vendor\\App|Exe\nRegKey2=HKCU\\Software\\Vendor\\App|Other\n\
         RegKey3=HKCU\\Software\\Vendor\\Paths\\app.exe",
    );
    let before = registry(r"C:\Other\b.exe");
    let a = analyze(&f, &[&rules], &before, &f.own()).unwrap();
    assert_eq!(a.plan(&before).unwrap().targets.len(), 3);
    let ours = f.at(PROGRAM).join("mistercleaner.exe");
    let plan = a.plan(&registry(&ours.display().to_string())).unwrap();
    let value = |name: &str| Target::RegistryValue {
        key: values.clone(),
        name: name.into(),
    };
    assert_eq!(plan.targets, [value("Other")]);
    assert_eq!(
        plan.left_out,
        [value("Exe"), Target::RegistryKey { key: whole.clone() }]
    );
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

/// How the tests' other copies are known.
const COPIES: Copies = Copies {
    marker: "ours.portable",
    others: &["ours.exe", "data", "README.txt"],
};

/// [`analyze`] with [`COPIES`], every file and folder of `root`'s `Temp` gone through.
fn analyze_temp(f: &Fixture, keys: &str) -> Analysis {
    let own = OwnFolders::new(&f.at(PROGRAM), Some(&f.at(DATA)), [], f.names.clone())
        .unwrap()
        .with_copies(COPIES);
    let options = Options::default();
    mcl_cleaners::analyze(&[&item(keys)], &f.env, &NoRegistry, &own, &options).unwrap()
}

const ALL_OF_TEMP: &str = r"FileKey1=%LocalAppData%\Temp|*|REMOVESELF";

/// A copy as it is unpacked in `at`, with what it saved there.
fn unpack(f: &Fixture, at: &str) -> Vec<PathBuf> {
    [
        "ours.portable",
        "ours.exe",
        "readme.TXT",
        r"data\settings.json",
        r"data\settings.json.1.bak",
        r"data\logs\mcl.log",
        r"data\unknown\deep\x.bin",
    ]
    .map(|name| f.file(&format!(r"{at}\{name}"), 10))
    .to_vec()
}

/// A second, portable copy nobody told of keeps what it brought and saved, `data` whole; the
/// person's own file beside it, and everything else in Temp, goes as before.
#[test]
fn the_files_of_another_copy_are_left_out_wherever_it_is() {
    let f = Fixture::new();
    unpack(&f, r"Local\Temp\tools\MC");
    let mine = f.file(r"Local\Temp\tools\MC\my notes.txt", 1);
    let other = f.file(r"Local\Temp\app\data\x.bin", 1);
    let readme = f.file(r"Local\Temp\app\README.txt", 1);
    let a = analyze_temp(&f, ALL_OF_TEMP);
    let mut goes = vec![
        f.at(r"Local\Temp\app"),
        f.at(r"Local\Temp\app\data"),
        other,
        readme,
        mine,
    ];
    goes.sort();
    assert_eq!(listed(&a), goes);
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!(plan.targets.len(), goes.len());
    for name in ["ours.portable", "ours.exe", "data", "README.txt"] {
        let kept = f.at(r"Local\Temp\tools\MC").join(name);
        assert!(plan.own.contains(&kept), "the engine isn't told of {name}");
    }
}

/// Unpacked straight into Temp, it keeps its own files and not all of Temp.
#[test]
fn a_copy_straight_in_temp_keeps_only_what_is_its_own() {
    let f = Fixture::new();
    unpack(&f, r"Local\Temp");
    let other = f.file(r"Local\Temp\a.tmp", 1);
    let below = f.file(r"Local\Temp\b\data\x.bin", 1);
    let a = analyze_temp(&f, ALL_OF_TEMP);
    let mut goes = vec![
        f.at(r"Local\Temp\b"),
        f.at(r"Local\Temp\b\data"),
        other,
        below,
    ];
    goes.sort();
    assert_eq!(listed(&a), goes);
}

/// The marker decides, not the program: half updated, or its program gone, a copy still has its
/// data. An item that goes straight into the `data` folder finds nothing either.
#[test]
fn a_copy_without_its_program_and_an_item_for_its_data_folder() {
    let f = Fixture::new();
    unpack(&f, r"Local\Temp\MC");
    fs::remove_file(f.at(r"Local\Temp\MC\ours.exe")).unwrap();
    for keys in [
        ALL_OF_TEMP,
        r"FileKey1=%LocalAppData%\Temp\MC\data|*|RECURSE",
        r"FileKey1=%LocalAppData%\Temp\*\data\logs|*.log",
    ] {
        assert_eq!(
            listed(&analyze_temp(&f, keys)),
            [] as [PathBuf; 0],
            "{keys}"
        );
    }
}

/// A false marker makes a clean smaller, never larger, and only by the names a copy brings. A
/// folder of that name is no marker.
#[test]
fn a_false_marker_keeps_only_the_names_of_a_copy() {
    let f = Fixture::new();
    for name in ["a.tmp", r"data\b.tmp", r"cache\c.tmp"] {
        f.file(&format!(r"Local\Temp\app\{name}"), 1);
    }
    let without = listed(&analyze_temp(&f, ALL_OF_TEMP));
    fs::create_dir(f.at(r"Local\Temp\app\ours.portable")).unwrap();
    let folder = listed(&analyze_temp(&f, ALL_OF_TEMP));
    assert!(without.iter().all(|p| folder.contains(p)), "{folder:?}");
    fs::remove_dir(f.at(r"Local\Temp\app\ours.portable")).unwrap();
    f.file(r"Local\Temp\app\ours.portable", 0);
    let with = listed(&analyze_temp(&f, ALL_OF_TEMP));
    assert!(with.iter().all(|p| without.contains(p)), "{with:?}");
    assert_eq!(
        with,
        ["a.tmp", "cache", r"cache\c.tmp"].map(|n| f.at(r"Local\Temp\app").join(n))
    );
}

/// A marker that is a link: the program follows it and runs as a portable copy, so it counts. (A
/// junction here, as a link to a file needs a right to be made; both are reparse points.)
#[test]
fn a_marker_that_is_a_link_counts() {
    let f = Fixture::new();
    unpack(&f, r"Local\Temp\MC");
    let marker = f.at(r"Local\Temp\MC\ours.portable");
    fs::remove_file(&marker).unwrap();
    let elsewhere = f.at("Elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    junction(&marker, &elsewhere);
    assert_eq!(listed(&analyze_temp(&f, ALL_OF_TEMP)), [] as [PathBuf; 0]);
}

/// Copies in one tree, one below the other and one in the other's `data`: each keeps its own.
#[test]
fn copies_inside_one_another_each_keep_their_own() {
    let f = Fixture::new();
    unpack(&f, r"Local\Temp\A");
    unpack(&f, r"Local\Temp\A\data\B");
    unpack(&f, r"Local\Temp\A\sub\C");
    f.file(r"Local\Temp\A\data\B\my notes.txt", 1);
    let beside_a = f.file(r"Local\Temp\A\my notes.txt", 1);
    let beside_c = f.file(r"Local\Temp\A\sub\C\my notes.txt", 1);
    let a = analyze_temp(&f, ALL_OF_TEMP);
    assert_eq!(listed(&a), [beside_a, beside_c]);
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!(plan.targets.len(), 2);
    for kept in [r"A\data", r"A\sub\C\data"] {
        assert!(plan.own.contains(&f.at(r"Local\Temp").join(kept)), "{kept}");
    }
}

/// A copy that came after the list was made: what was listed of it stays.
#[test]
fn the_plan_leaves_out_a_copy_that_came_since() {
    let f = Fixture::new();
    let listed_then = f.file(r"Local\Temp\MC\data\settings.json", 1);
    let a = analyze_temp(&f, ALL_OF_TEMP);
    assert!(listed(&a).contains(&listed_then));
    f.file(r"Local\Temp\MC\ours.portable", 0);
    let plan = a.plan(&NoRegistry).unwrap();
    assert!(plan.targets.is_empty(), "{:?}", plan.targets);
}
