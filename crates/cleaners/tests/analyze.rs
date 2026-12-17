//! Analyze on fixture folders in a temporary folder, with a fake environment map and an
//! in-memory registry. Nothing here reads a real user folder or the real registry.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mcl_cleaners::sources::Source;
use mcl_cleaners::{
    Env, Item, Limits, MemoryRegistry, NoRegistry, Options, RegKey, Stopped, Target, analyze,
    cleanerml, detected, winapp2,
};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Env,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let env = Env::new()
            .with("UserProfile", root.display().to_string())
            .with("LocalAppData", root.join("Local").display().to_string())
            .with("AppData", root.join("Roaming").display().to_string());
        Fixture {
            _dir: dir,
            root,
            env,
        }
    }

    fn file(&self, rel: &str, size: usize) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, vec![b'x'; size]).unwrap();
        p
    }

    fn dir(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }
}

fn winapp2_item(text: &str) -> Item {
    let mut p = winapp2::parse("test.ini", text);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(p.items.len(), 1);
    p.items.remove(0)
}

fn files(targets: &[Target]) -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64)> = targets
        .iter()
        .filter_map(|t| match t {
            Target::File { path, size, .. } => Some((path.clone(), *size)),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

fn folders(targets: &[Target]) -> Vec<PathBuf> {
    targets
        .iter()
        .filter_map(|t| match t {
            Target::Folder { path } => Some(path.clone()),
            _ => None,
        })
        .collect()
}

const APP: &str = "[Demo App *]\n\
LangSecRef=3021\n\
FileKey1=%LocalAppData%\\App\\Cache|*.*|REMOVESELF\n\
FileKey2=%LocalAppData%\\App|*.log\n\
FileKey3=%LocalAppData%\\App\\Logs|*.txt|RECURSE\n\
RegKey1=HKCU\\Software\\Demo\\Recent\n\
RegKey2=HKCU\\Software\\Demo|LastFolder\n\
RegKey3=HKCU\\Software\\Demo|NotThere\n\
ExcludeKey1=FILE|%LocalAppData%\\App\\|keep.log\n";

/// The fixture tree: what the item covers, what it must leave, and what lies outside it.
fn app_tree(f: &Fixture) -> Vec<(PathBuf, u64)> {
    let mut expected = vec![
        (f.file(r"Local\App\Cache\a.bin", 10), 10),
        (f.file(r"Local\App\Cache\sub\b.bin", 20), 20),
        (f.file(r"Local\App\x.log", 5), 5),
        (f.file(r"Local\App\Logs\1.txt", 4), 4),
        (f.file(r"Local\App\Logs\deep\2.txt", 6), 6),
    ];
    // Excluded, unmatched, and outside the item's folders.
    f.file(r"Local\App\keep.log", 7);
    f.file(r"Local\App\y.dat", 3);
    f.file(r"Local\App\Logs\deep\3.bin", 8);
    f.file(r"Local\App\sub\not-recursed.log", 9);
    f.file(r"Local\Other\z.log", 11);
    f.file(r"Roaming\App\Cache\elsewhere.bin", 12);
    expected.sort();
    expected
}

#[test]
fn finds_exactly_the_fixture_files_and_sizes() {
    let f = Fixture::new();
    let expected = app_tree(&f);
    let item = winapp2_item(APP);
    let mut reg = MemoryRegistry::default();
    reg.add_key(&RegKey::parse(r"HKCU\Software\Demo\Recent\Sub").unwrap());
    reg.add_value(&RegKey::parse(r"HKCU\Software\Demo").unwrap(), "LastFolder");

    let a = analyze(&[&item], &f.env, &reg, &Options::default());
    let report = &a.items[0];
    assert_eq!(a.stopped, None);
    assert!(report.unresolved.is_empty(), "{:?}", report.unresolved);
    assert_eq!(files(&report.targets), expected);
    assert_eq!(report.bytes, 45);
    assert_eq!(report.files, 5);
    assert_eq!(report.skipped.excluded, 1);
    // REMOVESELF: the emptied sub-folder, then the folder itself.
    assert_eq!(
        folders(&report.targets),
        [
            f.root.join(r"Local\App\Cache\sub"),
            f.root.join(r"Local\App\Cache")
        ]
    );
    let registry: Vec<String> = report
        .targets
        .iter()
        .filter_map(|t| match t {
            Target::RegistryKey { key } => Some(format!("key {key}")),
            Target::RegistryValue { key, name } => Some(format!("value {key}|{name}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        registry,
        [
            r"key HKCU\Software\Demo\Recent",
            r"value HKCU\Software\Demo|LastFolder"
        ]
    );
    // The hand-over: files first, folders deepest first, then the registry.
    let plan = a.plan();
    assert_eq!(plan.len(), 9);
    assert!(matches!(plan[4], Target::File { .. }));
    assert_eq!(
        plan[5],
        Target::Folder {
            path: f.root.join(r"Local\App\Cache\sub")
        }
    );
    assert!(matches!(plan[7], Target::RegistryValue { .. }));
    assert!(matches!(plan[8], Target::RegistryKey { .. }));
}

#[test]
fn changes_nothing() {
    let f = Fixture::new();
    app_tree(&f);
    let before = snapshot(&f.root);
    let item = winapp2_item(APP);
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    assert_eq!(a.files(), 5);
    assert_eq!(snapshot(&f.root), before);
}

fn snapshot(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let m = fs::symlink_metadata(e.path()).unwrap();
            if m.is_dir() {
                stack.push(e.path());
            }
            out.push((e.path(), m.len()));
        }
    }
    out.sort();
    out
}

#[test]
fn never_leaves_the_declared_folders() {
    let f = Fixture::new();
    app_tree(&f);
    // A `..` in a definition is refused, not resolved.
    let item = winapp2_item(
        "[Climb *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\App\\..\\Other|*|RECURSE\n",
    );
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    assert!(a.items[0].targets.is_empty());
    assert_eq!(a.items[0].unresolved.len(), 1);
    // An unknown variable lists nothing either.
    let item = winapp2_item("[Unknown *]\nLangSecRef=3021\nFileKey1=%Nope%\\App|*|RECURSE\n");
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    assert!(a.items[0].targets.is_empty());
    assert_eq!(a.items[0].unresolved, ["unknown variable %Nope%"]);
    // Every target of the full item lies under one of its declared folders.
    let item = winapp2_item(APP);
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    let roots = [
        f.root.join(r"Local\App\Cache"),
        f.root.join(r"Local\App"),
        f.root.join(r"Local\App\Logs"),
    ];
    for t in &a.items[0].targets {
        if let Target::File { path, .. } | Target::Folder { path } = t {
            assert!(roots.iter().any(|r| path.starts_with(r)), "{path:?}");
        }
    }
}

/// Plants a junction (`mklink /J`, which needs no privilege). `cmd` runs without a console
/// window of its own (`CREATE_NO_WINDOW`), so a test never shows one.
#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .unwrap();
    assert!(out.status.success(), "mklink /J: {out:?}");
    assert!(fs::symlink_metadata(link).is_ok());
}

#[cfg(windows)]
#[test]
fn never_follows_a_junction_planted_inside_a_root() {
    let f = Fixture::new();
    let expected = app_tree(&f);
    let secret = f.file(r"Secret\secret.bin", 1000);
    let secret_dir = secret.parent().unwrap().to_path_buf();
    // Inside a REMOVESELF folder, inside a RECURSE folder, and as a folder name the item's path
    // itself goes through.
    junction(&f.root.join(r"Local\App\Cache\link"), &secret_dir);
    junction(&f.root.join(r"Local\App\Logs\link"), &secret_dir);
    junction(&f.root.join(r"Local\Via"), &f.root.join(r"Local\App"));
    let item = winapp2_item(APP);
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    let report = &a.items[0];
    assert_eq!(
        files(&report.targets),
        expected,
        "nothing through the junctions"
    );
    assert_eq!(report.skipped.reparse_points, 2);
    assert!(!report.targets.iter().any(|t| matches!(t,
        Target::Folder { path } if path.ends_with("link"))));

    let via = winapp2_item("[Via *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Via|*|RECURSE\n");
    let a = analyze(&[&via], &f.env, &NoRegistry, &Options::default());
    assert!(a.items[0].targets.is_empty());
    assert_eq!(a.items[0].skipped.reparse_points, 1);
    // Through a wildcard too.
    let via = winapp2_item("[Via *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\V*|*|RECURSE\n");
    let a = analyze(&[&via], &f.env, &NoRegistry, &Options::default());
    assert!(a.items[0].targets.is_empty());
    assert_eq!(a.items[0].skipped.reparse_points, 1);
    assert!(secret.exists());
}

/// A symbolic link needs a privilege (or Developer Mode) to create; where it can't be made, the
/// test says so and checks the junction case only.
#[cfg(windows)]
#[test]
fn never_follows_a_symbolic_link() {
    let f = Fixture::new();
    let secret = f.file(r"Secret\secret.bin", 1000);
    f.file(r"Local\App\Logs\1.txt", 4);
    let dir_link = f.root.join(r"Local\App\Logs\dirlink");
    let file_link = f.root.join(r"Local\App\Logs\filelink.txt");
    if let Err(e) = std::os::windows::fs::symlink_dir(secret.parent().unwrap(), &dir_link)
        .and_then(|_| std::os::windows::fs::symlink_file(&secret, &file_link))
    {
        eprintln!("symbolic links can't be created here ({e}); the junction test covers links");
        return;
    }
    let item = winapp2_item(
        "[Links *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\App\\Logs|*|REMOVESELF\n",
    );
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    assert_eq!(
        files(&a.items[0].targets),
        [(f.root.join(r"Local\App\Logs\1.txt"), 4)]
    );
    assert_eq!(a.items[0].skipped.reparse_points, 2);
}

#[test]
fn never_touches_protected_folders() {
    let f = Fixture::new();
    app_tree(&f);
    let item = winapp2_item(APP);
    let options = Options {
        protected: vec![f.root.join(r"Local\App\Cache\sub")],
        ..Options::default()
    };
    let a = analyze(&[&item], &f.env, &NoRegistry, &options);
    let report = &a.items[0];
    assert!(
        !report.targets.iter().any(|t| matches!(t,
            Target::File { path, .. } | Target::Folder { path } if path.starts_with(f.root.join(r"Local\App\Cache\sub")))),
        "nothing in the protected folder"
    );
    // Its parent would only go once empty, which it never will be: it isn't listed either.
    assert!(folders(&report.targets).is_empty());
    assert_eq!(report.skipped.protected, 2);
    assert_eq!(report.bytes, 25);
    // A protected folder that is the item's own folder: nothing in it.
    let options = Options {
        protected: vec![f.root.join("Local")],
        ..Options::default()
    };
    let a = analyze(&[&item], &f.env, &NoRegistry, &options);
    assert!(a.items[0].targets.is_empty());
}

#[test]
fn stays_bounded_on_a_big_tree() {
    let f = Fixture::new();
    for d in 0..30 {
        for i in 0..100 {
            f.file(&format!(r"Local\Big\d{d}\f{i}.tmp"), 1);
        }
    }
    let item =
        winapp2_item("[Big *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Big|*.tmp|RECURSE\n");
    let all = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    assert_eq!(all.stopped, None);
    assert_eq!(all.files(), 3000);

    let limited = |limits: Limits| {
        analyze(
            &[&item],
            &f.env,
            &NoRegistry,
            &Options {
                limits,
                ..Options::default()
            },
        )
    };
    let a = limited(Limits {
        max_entries: 500,
        ..Limits::default()
    });
    assert_eq!(a.stopped, Some(Stopped::Entries));
    assert!(a.entries_seen <= 500, "{}", a.entries_seen);
    assert!(a.files() < 500);

    let a = limited(Limits {
        max_targets: 10,
        ..Limits::default()
    });
    assert_eq!(a.stopped, Some(Stopped::Targets));
    assert_eq!(a.files(), 10);

    let a = limited(Limits {
        max_time: Duration::ZERO,
        ..Limits::default()
    });
    assert_eq!(a.stopped, Some(Stopped::Time));
    assert_eq!(a.files(), 0);
}

#[test]
fn stays_bounded_in_depth() {
    let f = Fixture::new();
    let mut rel = String::from(r"Local\Deep");
    for i in 0..10 {
        rel.push_str(&format!(r"\l{i}"));
        f.file(&format!(r"{rel}\f.tmp"), 1);
    }
    let item = winapp2_item("[Deep *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Deep|*|RECURSE\n");
    let a = analyze(
        &[&item],
        &f.env,
        &NoRegistry,
        &Options {
            limits: Limits {
                max_depth: 3,
                ..Limits::default()
            },
            ..Options::default()
        },
    );
    // l0 (depth 1) to l2 (depth 3); l3 is one too deep.
    assert_eq!(a.files(), 3);
    assert_eq!(a.items[0].skipped.too_deep, 1);
}

const BROWSER: &str = r#"<cleaner id="demo">
  <label>Demo Browser</label>
  <var name="profile">
    <value os="windows">%LocalAppData%\Demo\User Data\Default</value>
    <value search="glob" os="windows">%LocalAppData%\Demo\User Data\Profile *</value>
  </var>
  <option id="cache">
    <label>Cache</label>
    <description>Cache</description>
    <action command="delete" search="walk.all" path="$$profile$$\Cache\"/>
    <action command="delete" search="glob" path="$$profile$$\*.tmp"/>
    <action command="delete" search="walk.files" path="$$profile$$\Logs" regex="\.log$" nregex="^keep"/>
    <action command="delete" search="walk.top" path="$$profile$$\Top"/>
    <action command="truncate" search="file" path="$$profile$$\big.journal"/>
    <action command="chrome.history" search="file" path="$$profile$$\History"/>
  </option>
</cleaner>"#;

#[test]
fn cleanerml_searches() {
    let f = Fixture::new();
    let u = r"Local\Demo\User Data";
    for p in ["Default", "Profile 1"] {
        f.file(&format!(r"{u}\{p}\Cache\c1"), 1);
        f.file(&format!(r"{u}\{p}\Cache\sub\c2"), 2);
        f.file(&format!(r"{u}\{p}\a.tmp"), 3);
        f.file(&format!(r"{u}\{p}\Logs\x\debug.log"), 4);
        f.file(&format!(r"{u}\{p}\Logs\keep.log"), 5);
        f.file(&format!(r"{u}\{p}\Logs\other.txt"), 6);
        f.file(&format!(r"{u}\{p}\Top\t"), 7);
        f.file(&format!(r"{u}\{p}\big.journal"), 8);
        f.file(&format!(r"{u}\{p}\History"), 9);
        f.dir(&format!(r"{u}\{p}\Cache\empty"));
    }
    f.file(&format!(r"{u}\Guest\a.tmp"), 3);
    let parsed = cleanerml::parse(Source::BleachBit, "demo.xml", BROWSER).unwrap();
    let item = &parsed.items[0];
    let a = analyze(&[item], &f.env, &NoRegistry, &Options::default());
    let report = &a.items[0];
    assert!(report.unresolved.is_empty(), "{:?}", report.unresolved);
    let mut expected = Vec::new();
    for p in ["Default", "Profile 1"] {
        for (rel, size) in [
            (r"Cache\c1", 1),
            (r"Cache\sub\c2", 2),
            ("a.tmp", 3),
            (r"Logs\x\debug.log", 4),
            (r"Top\t", 7),
            ("big.journal", 8),
        ] {
            expected.push((f.root.join(format!(r"{u}\{p}\{rel}")), size));
        }
    }
    expected.sort();
    assert_eq!(files(&report.targets), expected);
    assert_eq!(report.bytes, 2 * (1 + 2 + 3 + 4 + 7 + 8));
    // walk.all: the sub-folders, never the Cache folder itself; walk.top: the folder itself.
    let mut dirs = folders(&report.targets);
    dirs.sort();
    let mut want = Vec::new();
    for p in ["Default", "Profile 1"] {
        for rel in [r"Cache\empty", r"Cache\sub", "Top"] {
            want.push(f.root.join(format!(r"{u}\{p}\{rel}")));
        }
    }
    want.sort();
    assert_eq!(dirs, want);
    assert!(
        report
            .targets
            .iter()
            .any(|t| matches!(t, Target::File { truncate: true, .. }))
    );
    assert_eq!(report.in_file.len(), 2);
}

#[test]
fn each_file_counts_once_across_items() {
    let f = Fixture::new();
    f.file(r"Local\Shared\a.log", 10);
    let one = winapp2_item("[One *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Shared|*.log\n");
    let two = winapp2_item("[Two *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Shared|*\n");
    let a = analyze(&[&one, &two], &f.env, &NoRegistry, &Options::default());
    assert_eq!(a.items[0].bytes, 10);
    assert_eq!(a.items[1].bytes, 0);
    assert_eq!(a.items[1].files, 1);
    assert_eq!(a.bytes(), 10);
    assert_eq!(a.plan().len(), 1);
}

#[test]
fn detection() {
    let f = Fixture::new();
    let item = winapp2_item(
        "[Det *]\nLangSecRef=3021\nDetectFile=%LocalAppData%\\Vendor*\\App\nDetect=HKCU\\Software\\Vendor\nFileKey1=%LocalAppData%\\X|*\n",
    );
    assert!(!detected(&item, &f.env, &NoRegistry));
    let mut reg = MemoryRegistry::default();
    reg.add_key(&RegKey::parse(r"HKCU\Software\Vendor").unwrap());
    assert!(detected(&item, &f.env, &reg));
    f.dir(r"Local\Vendor Inc\App");
    assert!(detected(&item, &f.env, &NoRegistry));
}

/// Analyze over every vendored item, on an empty fake profile: nothing found, nothing unusable
/// beyond the paths upstream got wrong, and quick.
#[test]
fn every_vendored_item_on_an_empty_profile() {
    let f = Fixture::new();
    let mut env = Env::new();
    for (name, _) in mcl_cleaners::env::VARIABLES {
        env.set(
            name,
            [f.dir(&format!("v\\{}", name.replace(['(', ')'], "")))
                .display()
                .to_string()],
        );
    }
    let defs = mcl_cleaners::definitions();
    let items: Vec<&Item> = defs.items.iter().collect();
    let a = analyze(&items, &env, &NoRegistry, &Options::default());
    assert_eq!(a.stopped, None);
    assert_eq!(a.plan().len(), 0);
    let unresolved: usize = a.items.iter().map(|i| i.unresolved.len()).sum();
    assert_eq!(unresolved, 3, "the three upstream typos only");
    println!(
        "{} items analysed, {} folder entries looked at",
        a.items.len(),
        a.entries_seen
    );
}
