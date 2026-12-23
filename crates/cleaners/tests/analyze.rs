//! Analyze on fixture folders in a temporary folder, with a fake environment map and an
//! in-memory registry. Nothing here reads a real user folder or the real registry.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mcl_cleaners::sources::Source;
use mcl_cleaners::{
    Analysis, Env, HardLinks, Item, Limits, Links, MemoryRegistry, NoRegistry, Options, OwnFolders,
    Progress, RegKey, RegistryView, Rule, Stopped, Target, ValueText, cleanerml, detect_all,
    detected, detected_paths, real_path, winapp2,
};

/// No file here has a second name (tests/own.rs has the ones that do).
struct OneName;

impl HardLinks for OneName {
    fn of(&self, _: &Path) -> Links {
        Links::One
    }
}

/// Analyze with `own` as Mister Cleaner's own folder.
fn analyze_beside(
    own: &Path,
    items: &[&Item],
    env: &Env,
    registry: &dyn RegistryView,
    options: &Options,
) -> Analysis {
    let own = OwnFolders::new(own, None, [], std::sync::Arc::new(OneName)).unwrap();
    mcl_cleaners::analyze(items, env, registry, &own, options).unwrap()
}

/// Analyze with Mister Cleaner's own folder somewhere no item here looks.
fn analyze(items: &[&Item], env: &Env, registry: &dyn RegistryView, options: &Options) -> Analysis {
    let elsewhere = std::env::temp_dir().join("Mister Cleaner tests, not made");
    analyze_beside(&elsewhere, items, env, registry, options)
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    env: Env,
}

impl Fixture {
    fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        // Analyze lists real paths (long names); the temporary folder may be given short.
        let root = real_path(dir.path()).unwrap();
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
    let plan = a.plan(&reg).unwrap().targets;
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
    // A drive in the middle of a path would start a new path when joined: refused too.
    let env = f.env.clone().with("SystemDrive", "C:");
    let item = winapp2_item(
        "[Drive *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\%SystemDrive%\\Windows|*.exe\n",
    );
    let a = analyze(&[&item], &env, &NoRegistry, &Options::default());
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

/// One link two keys of an item meet (Windows Temporary Files lists `%Temp%|*` and
/// `%Temp%\*|*|REMOVESELF`) is one place left out, not two; another item meeting it counts it
/// for itself.
#[cfg(windows)]
#[test]
fn a_place_two_keys_meet_is_left_out_once_per_item() {
    let f = Fixture::new();
    f.file(r"Local\Temp\setup.log", 5);
    let outside = f.dir(r"Outside");
    junction(&f.root.join(r"Local\Temp\linked"), &outside);
    let text = "[Temp *]\nLangSecRef=3025\nFileKey1=%LocalAppData%\\Temp|*\n\
                FileKey2=%LocalAppData%\\Temp\\*|*|REMOVESELF\n";
    let item = winapp2_item(text);
    let again = winapp2_item(&text.replace("[Temp *]", "[Temp again *]"));
    let a = analyze(&[&item, &again], &f.env, &NoRegistry, &Options::default());
    assert_eq!(
        files(&a.items[0].targets),
        [(f.root.join(r"Local\Temp\setup.log"), 5)]
    );
    assert_eq!(a.items[0].skipped.reparse_points, 1);
    assert_eq!(a.items[1].skipped.reparse_points, 1);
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
    let options = Options::default();
    let own = f.root.join(r"Local\App\Cache\sub");
    let a = analyze_beside(&own, &[&item], &f.env, &NoRegistry, &options);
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
    let own = f.root.join("Local");
    let a = analyze_beside(&own, &[&item], &f.env, &NoRegistry, &options);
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

/// The limit is on what there is to look at, not on how many rules look at it (#159): a folder's
/// entries count once in a run, however many rules list it, by whichever way they get there.
#[test]
fn a_folder_many_rules_list_counts_once() {
    let f = Fixture::new();
    for i in 0..100 {
        f.file(&format!(r"Local\Vendor\Cache\f{i}.tmp"), 1);
    }
    let one = winapp2_item(
        "[One *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Vendor\\Cache|*.tmp\n\
         FileKey2=%LocalAppData%\\Vendor|*.tmp|RECURSE\nFileKey3=%LocalAppData%\\Vend*\\C*|*\n",
    );
    let items = [&one; 10];
    let options = Options {
        limits: Limits {
            max_entries: 150,
            ..Limits::default()
        },
        ..Options::default()
    };
    let a = analyze(&items, &f.env, &NoRegistry, &options);
    assert_eq!(a.stopped, None, "{} entries", a.entries_seen);
    // Each rule still lists them all.
    assert!(a.items.iter().all(|i| i.files == 300), "{}", a.files());
    assert!((100..150).contains(&a.entries_seen), "{}", a.entries_seen);
    assert_eq!(a.bytes(), 100, "each file's bytes once");
}

/// What a limit cut short is said to be so, for each item and in the plan: nothing takes it for
/// all there is.
#[test]
fn an_analysis_cut_short_says_so_everywhere() {
    let f = Fixture::new();
    let item = |name: &str| {
        for i in 0..20 {
            f.file(&format!(r"Local\{name}\f{i}.tmp"), 1);
        }
        winapp2_item(&format!(
            "[{name} *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\{name}|*.tmp\n"
        ))
    };
    let (one, two, three) = (item("One"), item("Two"), item("Three"));
    let items = [&one, &two, &three];
    let with = |max_targets: usize| Options {
        limits: Limits {
            max_targets,
            ..Limits::default()
        },
        ..Options::default()
    };
    let cut = |a: &Analysis| a.items.iter().map(|i| i.cut_short).collect::<Vec<_>>();

    let a = analyze(&items, &f.env, &NoRegistry, &with(30));
    assert_eq!(a.stopped, Some(Stopped::Targets));
    assert_eq!(cut(&a), [false, true, true]);
    let plan = a.plan(&NoRegistry).unwrap();
    assert_eq!((plan.targets.len(), plan.cut_short), (30, a.stopped));

    let a = analyze(&items, &f.env, &NoRegistry, &with(100));
    assert_eq!((a.stopped, cut(&a)), (None, vec![false; 3]));
    assert_eq!(a.plan(&NoRegistry).unwrap().cut_short, None);
}

#[test]
fn reports_its_progress_and_stops_when_cancelled() {
    let f = Fixture::new();
    f.file(r"Local\One\a.tmp", 3);
    f.file(r"Local\Two\b.tmp", 4);
    let one = winapp2_item("[One *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\One|*.tmp\n");
    let two = winapp2_item("[Two *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Two|*.tmp\n");
    let with = |progress: &std::sync::Arc<Progress>| Options {
        progress: Some(progress.clone()),
        ..Options::default()
    };

    // Run through: every item started, the entries looked at counted, nothing stopped.
    let progress = Progress::new();
    let a = analyze(&[&one, &two], &f.env, &NoRegistry, &with(&progress));
    assert_eq!(a.stopped, None);
    assert_eq!(a.files(), 2);
    assert_eq!(progress.items_started(), 2);
    assert!(progress.entries_seen() >= 2, "{}", progress.entries_seen());
    assert!(!progress.is_cancelled());

    // Cancelled before it starts: it stops at once, says so, and lists nothing.
    let progress = Progress::new();
    progress.cancel();
    let a = analyze(&[&one, &two], &f.env, &NoRegistry, &with(&progress));
    assert_eq!(a.stopped, Some(Stopped::Cancelled));
    assert_eq!(a.files(), 0);
    // Every item still has its report, empty.
    assert_eq!(a.items.len(), 2);
}

#[test]
fn a_cancel_from_another_thread_stops_a_long_analyze() {
    let f = Fixture::new();
    for d in 0..40 {
        for i in 0..100 {
            f.file(&format!(r"Local\Big\d{d}\f{i}.tmp"), 1);
        }
    }
    let item =
        winapp2_item("[Big *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Big|*.tmp|RECURSE\n");
    let progress = Progress::new();
    let options = Options {
        progress: Some(progress.clone()),
        ..Options::default()
    };
    // Cancelled while it walks: the walk sees the flag at its next entry.
    std::thread::scope(|s| {
        let run = s.spawn(|| analyze(&[&item], &f.env, &NoRegistry, &options));
        while progress.entries_seen() == 0 && !run.is_finished() {
            std::thread::yield_now();
        }
        progress.cancel();
        let a = run.join().unwrap();
        if a.files() < 4000 {
            assert_eq!(a.stopped, Some(Stopped::Cancelled));
        }
        // What it found before the cancel is kept, each file at most once.
        assert!(a.files() <= 4000);
    });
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
    assert_eq!(a.plan(&NoRegistry).unwrap().targets.len(), 1);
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

/// The paths a detection found, wildcards resolved: where the application's icon is looked
/// for. A registry detection gives none; a link is never one.
#[test]
fn detected_paths_are_the_files_and_folders_found() {
    let f = Fixture::new();
    let item = winapp2_item(
        "[Det *]\nLangSecRef=3021\nDetectFile=%LocalAppData%\\Vendor*\\App\nDetectFile2=%AppData%\\Tool\\tool.exe\nDetect=HKCU\\Software\\Vendor\nFileKey1=%LocalAppData%\\X|*\n",
    );
    let limits = Limits::default();
    assert!(detected_paths(&item, &f.env, &limits, 4).is_empty());
    let app = f.dir(r"Local\Vendor Inc\App");
    assert_eq!(
        detected_paths(&item, &f.env, &limits, 4),
        std::slice::from_ref(&app)
    );
    let exe = f.file(r"Roaming\Tool\tool.exe", 10);
    assert_eq!(
        detected_paths(&item, &f.env, &limits, 4),
        [app.clone(), exe]
    );
    assert_eq!(detected_paths(&item, &f.env, &limits, 1), [app]);
    // A wildcard as the last name: the entry that matches.
    let item = winapp2_item(
        "[Wild *]\nLangSecRef=3021\nDetectFile=%AppData%\\Tool\\*.exe\nFileKey1=%LocalAppData%\\X|*\n",
    );
    assert_eq!(
        detected_paths(&item, &f.env, &limits, 4),
        [f.root.join(r"Roaming\Tool\tool.exe")]
    );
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
    // A user name is a name, not a folder (a `:` in it is refused as a reserved character).
    env.set("UserName", ["user".to_string()]);
    let defs = mcl_cleaners::definitions();
    let items: Vec<&Item> = defs.items.iter().collect();
    let a = analyze(&items, &env, &NoRegistry, &Options::default());
    assert_eq!(a.stopped, None);
    assert_eq!(a.plan(&NoRegistry).unwrap().targets.len(), 0);
    // What it costs, counted instead of timed. The definitions' thousands of file rules start from
    // the same few folders and mostly name a program that isn't there. Asking about each place
    // once is far less than one question for each rule; walking down from the drive again for
    // each rule is several.
    let rules = items
        .iter()
        .flat_map(|i| &i.rules)
        .filter(|r| matches!(r, Rule::Files(_)))
        .count() as u64;
    println!("{} questions, {rules} file rules", a.disk_questions);
    assert!(
        a.disk_questions < rules,
        "{} questions to the file system for {rules} file rules",
        a.disk_questions
    );
    let unresolved: usize = a.items.iter().map(|i| i.unresolved.len()).sum();
    assert_eq!(unresolved, 3, "the three upstream typos only");

    // With every registry key and value present, the whole-key deletes Analyze refuses.
    struct Everything;
    impl RegistryView for Everything {
        fn value_text(&self, _: &RegKey, _: &str) -> ValueText {
            ValueText::NoText
        }
        fn key_exists(&self, _: &RegKey) -> bool {
            true
        }
        fn value_exists(&self, _: &RegKey, _: &str) -> bool {
            true
        }
    }
    let a = analyze(&items, &env, &Everything, &Options::default());
    let refused: Vec<&String> = a
        .items
        .iter()
        .flat_map(|i| &i.unresolved)
        .filter(|u| u.contains("not deleted whole"))
        .collect();
    let inside = refused.iter().filter(|u| u.contains("exclusion")).count();
    println!(
        "whole registry keys refused: {} ({inside} with an exclusion inside, {} too broad)",
        refused.len(),
        refused.len() - inside
    );
    for r in &refused {
        println!("  {r}");
    }
    println!(
        "{} items analysed, {} folder entries looked at",
        a.items.len(),
        a.entries_seen
    );
}

/// The exact Winapp2 entry whose `Bags` key holds an excluded `AllFolders`: deleting `Bags` whole
/// would delete `AllFolders` too, so it is refused and said, while `BagMRU` is still listed.
#[test]
fn a_registry_exclusion_inside_a_key_keeps_the_key() {
    let f = Fixture::new();
    let item = mcl_cleaners::definitions()
        .get("winapp2/Windows Shell - Folder/Dialog Box View Settings")
        .expect("the vendored entry");
    let shell = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell";
    let mut reg = MemoryRegistry::default();
    for k in [r"Bags\AllFolders\Shell", r"Bags\1\Shell", r"BagMRU\0"] {
        reg.add_key(&RegKey::parse(&format!(r"{shell}\{k}")).unwrap());
    }
    let a = analyze(&[item], &f.env, &reg, &Options::default());
    let plan = a.plan(&reg).unwrap().targets;
    let keys: Vec<String> = plan
        .iter()
        .filter_map(|t| match t {
            Target::RegistryKey { key } => Some(key.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(keys, [format!(r"{shell}\BagMRU")], "never Bags whole");
    assert!(
        a.items[0].unresolved.iter().any(|u| u
            .starts_with(&format!(r"{shell}\Bags: not deleted whole"))
            && u.contains("AllFolders")),
        "{:?}",
        a.items[0].unresolved
    );
}

/// What an item excludes stays whichever of its rules reaches it, and so does every folder around
/// it: a folder removed whole isn't listed when something in it stays, even something the rule's
/// own names don't mean.
#[test]
fn a_folder_around_something_excluded_is_not_listed() {
    let f = Fixture::new();
    let item = winapp2_item(
        "[A *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\A|*.log;*.png|REMOVESELF\nFileKey2=%LocalAppData%\\A\\Saved|*|RECURSE\nExcludeKey1=PATH|%LocalAppData%\\A\\Saved\\Shots\\|*.png;*.save\n",
    );
    let log = f.file(r"Local\A\a.log", 1);
    let deep = f.file(r"Local\A\Saved\Shots\Day\b.log", 2);
    let other = f.file(r"Local\A\Other\c.log", 3);
    f.file(r"Local\A\Saved\Shots\Day\mine.png", 4);
    f.file(r"Local\A\Saved\Shots\More\mine.save", 5);
    let a = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    let plan = a.plan(&NoRegistry).unwrap().targets;
    let mut expected = vec![(log, 1), (deep, 2), (other, 3)];
    expected.sort();
    assert_eq!(files(&plan), expected);
    assert_eq!(folders(&plan), [f.root.join(r"Local\A\Other")]);
}

/// A place to leave alone that can't be found is no licence to list the rest.
#[test]
fn an_exclusion_that_cannot_be_placed_lists_nothing() {
    let f = Fixture::new();
    f.file(r"Local\A\a.log", 1);
    let text = "[A *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\A|*.log\n";
    let list = |text: &str| {
        let mut a = analyze(
            &[&winapp2_item(text)],
            &f.env,
            &NoRegistry,
            &Options::default(),
        );
        a.items.remove(0)
    };
    assert_eq!(list(text).files, 1);
    let r = list(&format!("{text}ExcludeKey1=PATH|%ProgramData%\\A\\|*.*\n"));
    assert!(r.targets.is_empty(), "{:?}", r.targets);
    assert_eq!(r.unresolved.len(), 1);
}

/// A value to leave alone: not deleted by its own name, nor with its key.
#[test]
fn a_registry_value_excluded_keeps_its_key() {
    let f = Fixture::new();
    let item = winapp2_item(
        "[A *]\nLangSecRef=3021\nRegKey1=HKCU\\Software\\A\\Lists\nRegKey2=HKCU\\Software\\A\\Lists|Best\nRegKey3=HKCU\\Software\\A\\Recent\nExcludeKey1=REG|HKCU\\Software\\A\\Lists|Best\n",
    );
    let mut reg = MemoryRegistry::default();
    reg.add_value(&RegKey::parse(r"HKCU\Software\A\Lists").unwrap(), "Best");
    reg.add_key(&RegKey::parse(r"HKCU\Software\A\Recent").unwrap());
    let a = analyze(&[&item], &f.env, &reg, &Options::default());
    assert_eq!(
        a.items[0].targets,
        [Target::RegistryKey {
            key: RegKey::parse(r"HKCU\Software\A\Recent").unwrap()
        }]
    );
}

#[test]
fn too_broad_registry_keys_are_never_deleted_whole() {
    let f = Fixture::new();
    let item = winapp2_item(
        "[Broad *]\nLangSecRef=3021\nRegKey1=HKCU\\Software\nRegKey2=HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\nRegKey3=HKCR\\.txt\nRegKey4=HKU\\.DEFAULT\\Software\nRegKey5=HKCU\\Software\\Vendor\nRegKey6=HKCU\\Software\\Microsoft|Value\n",
    );
    let mut reg = MemoryRegistry::default();
    for k in [
        r"HKCU\Software\Microsoft\Windows\CurrentVersion",
        r"HKCR\.txt",
        r"HKU\.DEFAULT\Software",
        r"HKCU\Software\Vendor",
    ] {
        reg.add_key(&RegKey::parse(k).unwrap());
    }
    reg.add_value(&RegKey::parse(r"HKCU\Software\Microsoft").unwrap(), "Value");
    let a = analyze(&[&item], &f.env, &reg, &Options::default());
    let r = &a.items[0];
    assert_eq!(
        r.targets,
        [
            Target::RegistryKey {
                key: RegKey::parse(r"HKCU\Software\Vendor").unwrap()
            },
            Target::RegistryValue {
                key: RegKey::parse(r"HKCU\Software\Microsoft").unwrap(),
                name: "Value".into()
            },
        ]
    );
    assert_eq!(r.unresolved.len(), 4, "{:?}", r.unresolved);
}

/// The short (8.3) name of an existing path, from `cmd`'s `%~s` (run without a window); the
/// long path when the volume has no short names.
#[cfg(windows)]
fn short_path(path: &Path) -> PathBuf {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("/C")
        .raw_arg(format!("for %I in (\"{}\") do @echo %~sI", path.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
}

/// Every other spelling of a protected folder still protects it: a short 8.3 name in the item's
/// path or in the protected list, a `\\?\` prefix, another case. A name with a trailing dot or
/// space (which Windows opens as the name without it) is refused outright.
#[cfg(windows)]
#[test]
fn protected_folders_hold_under_every_spelling() {
    let f = Fixture::new();
    let mcl = f.dir(r"Local\MisterCleaner");
    f.file(r"Local\MisterCleaner\settings.json", 10);
    f.file(r"Local\MisterCleaner\logs\mcl.log", 20);
    let short = short_path(&mcl);
    let short_name = short.file_name().unwrap().to_string_lossy().into_owned();
    let has_short = short_name != "MisterCleaner";
    if !has_short {
        eprintln!("this volume has no 8.3 names; the short-name spellings are not tested here");
    }

    let item = |folder: &str| {
        winapp2_item(&format!(
            "[Spelling *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\{folder}|*|REMOVESELF\n"
        ))
    };
    let listed = |item: &Item, protected: PathBuf| {
        let options = Options::default();
        let a = analyze_beside(&protected, &[item], &f.env, &NoRegistry, &options);
        (a.items[0].targets.len(), a.items[0].unresolved.clone())
    };

    // The item names it the plain way, protected given four ways.
    let plain = item("MisterCleaner");
    let verbatim = PathBuf::from(format!(r"\\?\{}", mcl.display()));
    let upper = PathBuf::from(mcl.display().to_string().to_uppercase());
    for protected in [mcl.clone(), verbatim, upper, short.clone()] {
        assert_eq!(listed(&plain, protected.clone()).0, 0, "{protected:?}");
    }
    // The item names it by its short name.
    if has_short {
        assert_eq!(listed(&item(&short_name), mcl.clone()).0, 0);
        assert_eq!(listed(&item(&short_name), short.clone()).0, 0);
    }
    // A trailing dot or space: refused, nothing listed. (A space at the very end of an INI
    // value is trimmed by the reader, so the space case is a name inside the path.)
    for loose in [
        "MisterCleaner.",
        "MisterCleaner \\logs",
        "MisterCleaner.\\logs",
    ] {
        let (n, unresolved) = listed(&item(loose), mcl.clone());
        assert_eq!(n, 0);
        assert_eq!(unresolved.len(), 1, "{unresolved:?}");
    }
    // Unprotected, the same item lists the files: the checks above are not vacuous.
    assert_eq!(listed(&plain, f.root.join("Elsewhere")).0, 4);
    if has_short {
        assert_eq!(listed(&item(&short_name), f.root.join("Elsewhere")).0, 4);
    }
}

/// An exclusion whose folder comes through a short environment value still applies to the
/// long paths the walk lists.
#[cfg(windows)]
#[test]
fn exclusions_hold_when_the_environment_uses_short_names() {
    let f = Fixture::new();
    f.file(r"Local\Vendor Folder\keep.log", 7);
    f.file(r"Local\Vendor Folder\drop.log", 5);
    let short_local = short_path(&f.root.join("Local"));
    let env = Env::new().with("LocalAppData", short_local.display().to_string());
    let item = winapp2_item(
        "[Short *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Vendor Folder|*.log\nExcludeKey1=FILE|%LocalAppData%\\Vendor Folder\\|keep.log\n",
    );
    let a = analyze(&[&item], &env, &NoRegistry, &Options::default());
    assert_eq!(
        files(&a.items[0].targets),
        [(f.root.join(r"Local\Vendor Folder\drop.log"), 5)]
    );
}

#[test]
fn a_variable_set_to_nothing_is_missing() {
    let f = Fixture::new();
    f.file(r"Local\App\x.log", 1);
    let mut env = f.env.clone();
    env.set("LocalAppData", Vec::<String>::new());
    let item = winapp2_item("[Empty *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\App|*\n");
    let a = analyze(&[&item], &env, &NoRegistry, &Options::default());
    assert!(a.items[0].targets.is_empty());
    assert_eq!(a.items[0].unresolved, ["unknown variable %LocalAppData%"]);
}

#[test]
fn detection_across_items_shares_one_budget() {
    let f = Fixture::new();
    f.dir(r"Local\Vendor\App");
    let item = winapp2_item(
        "[Det *]\nLangSecRef=3021\nDetectFile=%LocalAppData%\\Vendor\\App\nFileKey1=%LocalAppData%\\X|*\n",
    );
    let items = [&item, &item, &item];
    assert_eq!(
        detect_all(&items, &f.env, &NoRegistry, &Limits::default()),
        [Some(true); 3]
    );
    let none = Limits {
        max_time: Duration::ZERO,
        ..Limits::default()
    };
    assert_eq!(detect_all(&items, &f.env, &NoRegistry, &none), [None; 3]);
}

/// A folder many items name is asked about once: more items naming one that isn't there ask
/// nothing more, and each one naming a folder that is there asks only what reading it needs.
#[test]
fn a_folder_many_items_name_is_asked_about_once() {
    let f = Fixture::new();
    f.dir(r"Local\Vendor\There");
    let questions = |folder: &str, n: usize| {
        let item = winapp2_item(&format!(
            "[One *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Vendor\\{folder}|*\n"
        ));
        let items = vec![&item; n];
        analyze(&items, &f.env, &NoRegistry, &Options::default()).disk_questions
    };
    assert_eq!(questions("Missing", 50), questions("Missing", 1));
    // For each: is it still the same folder (what it is, its real path), and its listing.
    assert!(
        questions("There", 50) <= questions("There", 1) + 49 * 3,
        "one item: {}, fifty: {}",
        questions("There", 1),
        questions("There", 50)
    );
}

/// What Analyze remembers from one item to the next changes no item's findings: a list of items
/// finds for each what the item finds alone, links, protected folders and wildcards included.
#[cfg(windows)]
#[test]
fn items_together_find_what_each_finds_alone() {
    let f = Fixture::new();
    app_tree(&f);
    f.file(r"Local\Own\backup.bin", 7);
    f.file(r"Outside\secret.bin", 9);
    junction(&f.root.join(r"Local\Via"), &f.root.join("Outside"));
    junction(
        &f.root.join(r"Local\App\Logs\link"),
        &f.root.join("Outside"),
    );
    let keys = [
        r"%LocalAppData%\App\Cache|*|REMOVESELF",
        r"%LocalAppData%\app\logs|*|RECURSE",
        r"%LocalAppData%\A*\Logs|*.log",
        r"%LocalAppData%\*|*|RECURSE",
        r"%LocalAppData%\Via|*|RECURSE",
        r"%LocalAppData%\Via\Deeper|*",
        r"%LocalAppData%\Own|*",
        r"%LocalAppData%\Own\Deeper|*",
        r"%LocalAppData%\Missing\Deeper|*",
        r"%LocalAppData%\App|*",
    ];
    let one: Vec<Item> = keys
        .iter()
        .map(|k| winapp2_item(&format!("[Key *]\nLangSecRef=3021\nFileKey1={k}\n")))
        .collect();
    // Twice over, so every item also runs with everything remembered.
    let items: Vec<&Item> = one.iter().chain(&one).collect();
    let options = Options::default();
    let own = f.root.join(r"Local\Own");
    let together = analyze_beside(&own, &items, &f.env, &NoRegistry, &options);
    for (n, (item, report)) in items.iter().zip(&together.items).enumerate() {
        let alone = analyze_beside(&own, &[item], &f.env, &NoRegistry, &options);
        let key = keys[n % keys.len()];
        assert_eq!(report.targets, alone.items[0].targets, "{n}: {key}");
        assert_eq!(report.skipped, alone.items[0].skipped, "{n}: {key}");
    }
    assert!(together.files() > 0);
}

/// A registry that runs `change` once, when Analyze first asks it something: a change to the
/// folders at a known moment between two items.
#[cfg(windows)]
struct Meanwhile<F: Fn()> {
    change: F,
    done: std::cell::Cell<bool>,
}

#[cfg(windows)]
impl<F: Fn()> RegistryView for Meanwhile<F> {
    fn value_text(&self, _: &RegKey, _: &str) -> ValueText {
        ValueText::NoText
    }
    fn key_exists(&self, _: &RegKey) -> bool {
        if !self.done.replace(true) {
            (self.change)();
        }
        false
    }
    fn value_exists(&self, key: &RegKey, _: &str) -> bool {
        self.key_exists(key)
    }
}

/// Analyzes `key`, lets `change` happen, then analyzes `key` again in the same run.
#[cfg(windows)]
fn around(f: &Fixture, key: &str, change: impl Fn()) -> Analysis {
    let files = winapp2_item(&format!("[Key *]\nLangSecRef=3021\nFileKey1={key}\n"));
    let between = winapp2_item("[Reg *]\nLangSecRef=3021\nRegKey1=HKCU\\Software\\Vendor\\App\n");
    let registry = Meanwhile {
        change,
        done: std::cell::Cell::new(false),
    };
    let a = analyze(
        &[&files, &between, &files],
        &f.env,
        &registry,
        &Options::default(),
    );
    assert!(registry.done.get());
    a
}

/// A folder swapped for a junction after an earlier item went through it: nothing behind the
/// junction is listed, whether it is the item's folder or one above it.
#[cfg(windows)]
#[test]
fn a_folder_swapped_for_a_junction_between_two_items_is_not_followed() {
    for (key, swapped) in [
        (r"%LocalAppData%\Vendor\App|*|RECURSE", r"Local\Vendor\App"),
        (r"%LocalAppData%\Vendor\App|*|RECURSE", r"Local\Vendor"),
        (r"%LocalAppData%\Vendor\*|*|RECURSE", r"Local\Vendor"),
    ] {
        let f = Fixture::new();
        f.file(r"Local\Vendor\App\own.log", 5);
        f.file(r"Outside\secret.bin", 9);
        f.file(r"Outside\App\secret.bin", 9);
        let link = f.root.join(swapped);
        let a = around(&f, key, || {
            fs::rename(&link, f.root.join("Moved")).unwrap();
            junction(&link, &f.root.join("Outside"));
        });
        assert_eq!(a.items[0].files, 1, "{key}, {swapped}: before");
        assert_eq!(a.items[2].targets, [], "{key}, {swapped}: after");
        assert_eq!(a.items[2].skipped.reparse_points, 1, "{key}, {swapped}");
    }
}

/// Files that come and go between two items: a folder is listed afresh for each item, so the
/// later one sees them as they are; a folder that is gone gives nothing.
#[cfg(windows)]
#[test]
fn a_later_item_sees_the_files_as_they_are_then() {
    let f = Fixture::new();
    let old = f.file(r"Local\App\old.log", 5);
    let new = f.root.join(r"Local\App\new.log");
    let key = r"%LocalAppData%\App|*";
    let a = around(&f, key, || {
        fs::remove_file(&old).unwrap();
        fs::write(&new, b"xx").unwrap();
    });
    assert_eq!(files(&a.items[0].targets), [(old.clone(), 5)]);
    assert_eq!(files(&a.items[2].targets), [(new, 2)]);

    let a = around(&f, key, || {
        fs::remove_dir_all(old.parent().unwrap()).unwrap()
    });
    assert_eq!(a.items[0].files, 1);
    assert_eq!(a.items[2].targets, []);
}

/// The change engine is told in which folder a file has to be: one that a rule names, as it is on
/// this computer, each once, and none that nothing was listed in.
#[test]
fn a_report_names_the_folders_its_rules_found_something_in() {
    let f = Fixture::new();
    f.file(r"Local\One\deep\1.tmp", 1);
    f.file(r"Local\Two\2.tmp", 1);
    f.file(r"Local\Two\2.old", 1);
    f.file(r"Local\Three\3.txt", 1);
    let item = winapp2_item(
        "[Demo *]\nLangSecRef=3021\nFileKey1=%localappdata%\\*|*.tmp|RECURSE\nFileKey2=%LocalAppData%\\Two|*.old\n",
    );
    let found = analyze(&[&item], &f.env, &NoRegistry, &Options::default());
    let local = f.root.join("Local");
    assert_eq!(found.items[0].files, 3);
    assert_eq!(found.items[0].roots, [local.join("One"), local.join("Two")]);
}

/// Asked of one file, the age limit says what Analyze says; without a limit nothing is too recent.
#[test]
fn one_file_is_too_recent_as_analyze_has_it() {
    let f = Fixture::new();
    let path = f.file(r"Local\1.tmp", 1);
    let mut item = winapp2_item("[Demo *]\nLangSecRef=3021\nFileKey1=%LocalAppData%|*.tmp\n");
    let now = std::time::SystemTime::now();
    let day = Duration::from_secs(24 * 3600);
    for (limit, now, recent) in [
        (None, now, false),
        (Some(day), now, true),
        (Some(day), now + 2 * day, false),
        (Some(Duration::MAX), now, true),
    ] {
        item.min_age = limit;
        let options = Options {
            now: Some(now),
            ..Options::default()
        };
        let found = analyze(&[&item], &f.env, &NoRegistry, &options);
        assert_eq!(found.items[0].files == 0, recent, "{limit:?}");
        assert_eq!(item.is_too_recent(&path, now), recent, "{limit:?}");
    }
    item.min_age = Some(day);
    let gone = f.root.join("gone");
    assert!(
        item.is_too_recent(&gone, now + 2 * day),
        "its dates can't be read"
    );
}
