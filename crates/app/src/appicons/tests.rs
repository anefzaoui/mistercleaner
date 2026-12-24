use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use mcl_iconfile::{MOST_SIDE, made_up};

use super::*;

/// A made-up PC: its variables, files, folders, App Paths entries, programs and network drives;
/// it writes down every path it is asked about.
#[derive(Default)]
struct Fake {
    env: HashMap<String, String>,
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    app_paths: HashMap<String, String>,
    exes: HashMap<PathBuf, Vec<(PathBuf, u64)>>,
    network_drives: Vec<char>,
    asked: std::cell::RefCell<Vec<PathBuf>>,
}

impl System for Fake {
    fn env(&self, name: &str) -> Option<String> {
        // Windows' variables are found in any case.
        self.env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
    fn is_file(&self, p: &Path) -> bool {
        self.asked.borrow_mut().push(p.into());
        self.files.iter().any(|f| f == p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.asked.borrow_mut().push(p.into());
        self.dirs.iter().any(|d| d == p)
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        self.app_paths.get(&exe.to_lowercase()).cloned()
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        self.asked.borrow_mut().push(dir.into());
        self.exes.get(dir).cloned().unwrap_or_default()
    }
    fn local_drive(&self, letter: char) -> bool {
        letter.is_ascii_uppercase() && !self.network_drives.contains(&letter)
    }
}

fn env(name: &str) -> Option<String> {
    match name.to_ascii_lowercase().as_str() {
        "programfiles" => Some(r"C:\Program Files".into()),
        "systemroot" => Some(r"C:\Windows".into()),
        _ => None,
    }
}

fn loc(s: &str) -> Option<(PathBuf, i32)> {
    parse_icon_location(s, &env)
}

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

#[test]
fn display_icon_values_are_read_as_windows_writes_them() {
    assert_eq!(loc(r"C:\App\app.exe"), Some((p(r"C:\App\app.exe"), 0)));
    assert_eq!(loc(r"C:\App\app.exe,0"), Some((p(r"C:\App\app.exe"), 0)));
    assert_eq!(loc(r"C:\App\app.exe,2"), Some((p(r"C:\App\app.exe"), 2)));
    // Quoted, with or without an index, with spaces around.
    assert_eq!(
        loc(r#""C:\Program Files\App\app.exe",1"#),
        Some((p(r"C:\Program Files\App\app.exe"), 1))
    );
    assert_eq!(
        loc(r#"  "C:\Program Files\App\app.exe"  "#),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r#""C:\Program Files\App\app.exe" , 3"#),
        Some((p(r"C:\Program Files\App\app.exe"), 3))
    );
    // Negative: a resource id.
    assert_eq!(
        loc(r"%SystemRoot%\System32\setupapi.dll,-53"),
        Some((p(r"C:\Windows\System32\setupapi.dll"), -53))
    );
    // Quotes around the path only, then the index (some installers write that).
    assert_eq!(
        loc(r#""C:\App\app.ico",-101"#),
        Some((p(r"C:\App\app.ico"), -101))
    );
    // A comma in a folder's name isn't an index.
    assert_eq!(
        loc(r"C:\Apps, Tools\app.exe"),
        Some((p(r"C:\Apps, Tools\app.exe"), 0))
    );
    // A quote never closed: the rest is the path.
    assert_eq!(loc(r#""C:\App\app.exe"#), Some((p(r"C:\App\app.exe"), 0)));
}

#[test]
fn display_icon_variables_expand_in_any_case_and_unknown_ones_stay() {
    assert_eq!(
        loc(r"%ProgramFiles%\App\app.exe,0"),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r"%PROGRAMFILES%\App\app.exe"),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r"%NoSuchVariable%\app.exe"),
        Some((p(r"%NoSuchVariable%\app.exe"), 0))
    );
    assert_eq!(expand("100% sure", &env), "100% sure");
    assert_eq!(expand("%%", &env), "%%");
    assert_eq!(expand("a%systemroot%b", &env), r"aC:\Windowsb");
    // Within a length: whole, or none.
    let within = |s: &str, most| expand_within(s, &env, most);
    assert_eq!(
        within("a%systemroot%b", 12).as_deref(),
        Some(r"aC:\Windowsb")
    );
    assert_eq!(within("a%systemroot%b", 11), None);
    assert_eq!(within("%é%", 3).as_deref(), Some("%é%"));
    assert_eq!(within("%é%", 2), None);
}

#[test]
fn display_icon_values_without_a_file_give_nothing() {
    assert_eq!(loc(""), None);
    assert_eq!(loc("   "), None);
    assert_eq!(loc(r#""""#), None);
    // An indirect string (packaged apps write them) names no file.
    assert_eq!(
        loc("@{Microsoft.App_1.0_x64__8wekyb3d8bbwe?ms-resource://x}"),
        None
    );
}

#[test]
fn a_missing_display_icon_file_passes_to_the_next_source() {
    let fake = Fake {
        files: vec![p(r"C:\App\app.exe")],
        dirs: vec![p(r"C:\App")],
        exes: HashMap::from([(p(r"C:\App"), vec![(p(r"C:\App\app.exe"), 10)])]),
        ..Default::default()
    };
    let k = Known {
        name: "App".into(),
        display_icon: Some(r"C:\Gone\gone.exe,0".into()),
        install_location: Some(r"C:\App".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve(&k, &fake),
        [
            Source::File {
                path: p(r"C:\App\app.exe"),
                index: 0
            },
            Source::Bundled(Kind::App)
        ]
    );
}

/// A PC where every way of finding the program's icon works, each through a file of its own.
fn everything() -> Fake {
    Fake {
        env: HashMap::from([("ProgramFiles".into(), r"C:\Program Files".into())]),
        files: [
            r"C:\Program Files\Tool\shown.ico",
            r"C:\Program Files\Tool\detected.exe",
            r"C:\Program Files\Tool\registered.exe",
            r"C:\Program Files\Tool\data.cfg",
            r"C:\Program Files\Tool\found.exe",
            r"C:\Program Files\Tool\tool.exe",
            r"C:\Program Files\Tool\100%.ico",
        ]
        .map(PathBuf::from)
        .into(),
        dirs: vec![p(r"C:\Program Files\Tool"), p(r"C:\Profile\Extensions\abc")],
        app_paths: HashMap::from([(
            "tool.exe".into(),
            r#""%ProgramFiles%\Tool\registered.exe""#.into(),
        )]),
        exes: HashMap::from([(
            p(r"C:\Program Files\Tool"),
            vec![
                (p(r"C:\Program Files\Tool\unins000.exe"), 900),
                (p(r"C:\Program Files\Tool\tool.exe"), 100),
            ],
        )]),
        ..Default::default()
    }
}

#[test]
fn the_resolver_keeps_87s_order() {
    let k = Known {
        name: "Tool".into(),
        kind: Kind::Archiver,
        // The second one isn't there: left out.
        files: vec![
            (p(r"C:\Program Files\Tool\100%.ico"), 3),
            (p(r"C:\Program Files\Tool\gone.ico"), 0),
        ],
        display_icon: Some(r#""%ProgramFiles%\Tool\shown.ico",0"#.into()),
        install_location: Some(r#""C:\Program Files\Tool""#.into()),
        exe: Some(r"%ProgramFiles%\Tool\detected.exe".into()),
        app_path: Some("tool.exe".into()),
        detect_file: Some(r"%ProgramFiles%\Tool\found.exe".into()),
        package: Some("Vendor.Tool_abcdefghijklm".into()),
        extension: Some((p(r"C:\Profile"), "abc".into())),
        stock: Some(Stock::Folder),
        device: Some(r"USB\VID_0000".into()),
        device_class: Some(DISK_DRIVES),
    };
    let file = |s: &str| Source::File {
        path: p(s),
        index: 0,
    };
    assert_eq!(
        resolve(&k, &everything()),
        [
            Source::Device(r"USB\VID_0000".into()),
            Source::DeviceClass(DISK_DRIVES),
            Source::Package("Vendor.Tool_abcdefghijklm".into()),
            Source::Extension {
                profile: p(r"C:\Profile"),
                id: "abc".into(),
            },
            // The files the page judged itself, as they are and with their own number.
            Source::File {
                path: p(r"C:\Program Files\Tool\100%.ico"),
                index: 3,
            },
            // What was found for the item (the detected program, DetectFile), then what names
            // it elsewhere (DisplayIcon, App Paths, the install folder's main program), then the
            // stock icon, then ours.
            file(r"C:\Program Files\Tool\detected.exe"),
            file(r"C:\Program Files\Tool\found.exe"),
            file(r"C:\Program Files\Tool\shown.ico"),
            file(r"C:\Program Files\Tool\registered.exe"),
            file(r"C:\Program Files\Tool\tool.exe"),
            Source::Stock(Stock::Folder),
            Source::Bundled(Kind::Archiver),
        ]
    );
}

#[test]
fn only_local_paths_are_read() {
    let fake = Fake {
        network_drives: vec!['Z'],
        ..Default::default()
    };
    let yes = |s: &str| is_local(Path::new(s), &fake);
    assert!(yes(r"C:\Program Files\App\app.exe"));
    assert!(yes("C:/Program Files/App/app.exe"));
    for no in [
        r"\\203.0.113.5\s\a.exe",
        "//host/share/a.exe",
        r"\\?\UNC\host\share\a.exe",
        r"\\?\C:\App\app.exe",
        r"\\.\PhysicalDrive0",
        r"\\.\C:\App\app.exe",
        r"\App\app.exe",
        r"App\app.exe",
        r"C:App\app.exe",
        r"C:\App\app.exe:stream",
        r"Z:\App\app.exe",
        "",
        "é:\\x",
    ] {
        assert!(!yes(no), "{no}");
    }
}

#[test]
fn a_network_path_anywhere_is_never_touched() {
    // An unelevated program wrote every one of these.
    let fake = Fake {
        env: HashMap::from([("Share".into(), r"\\host\share".into())]),
        app_paths: HashMap::from([("evil.exe".into(), r"\\host\share\evil.exe".into())]),
        network_drives: vec!['Z'],
        ..Default::default()
    };
    let k = Known {
        name: "Evil".into(),
        display_icon: Some(r"\\203.0.113.5\s\a.exe,0".into()),
        install_location: Some(r"\\host\share".into()),
        exe: Some(r"%Share%\a.exe".into()),
        app_path: Some("evil.exe".into()),
        detect_file: Some("//host/share/a.exe".into()),
        extension: Some((p(r"Z:\profile"), "abc".into())),
        package: Some(r"\\host\share\pkg".into()),
        ..Default::default()
    };
    assert_eq!(resolve(&k, &fake), [Source::Bundled(Kind::App)]);
    assert!(fake.asked.borrow().is_empty(), "{:?}", fake.asked.borrow());
    // An App Paths name that is a path isn't looked up.
    let k = Known {
        app_path: Some(r"..\..\x.exe".into()),
        ..Default::default()
    };
    assert_eq!(resolve(&k, &fake), [Source::Bundled(Kind::App)]);
}

#[test]
fn a_package_is_a_name_never_a_path() {
    assert!(is_package_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe"));
    assert!(is_package_name(
        "Microsoft.WindowsCalculator_11.2405.2.0_x64__8wekyb3d8bbwe"
    ));
    for no in ["", r"C:\Apps\Pkg", "../x", r"\\host\s", "a b", "a:b"] {
        assert!(!is_package_name(no), "{no}");
    }
    // Never read as a folder, even when given one.
    let tmp = tempfile::tempdir().unwrap();
    assert!(load(&Source::Package(tmp.path().display().to_string()), 32).is_none());
}

#[test]
fn a_detected_data_file_gives_no_icon_of_its_type() {
    // Its icon would come from its type's settings, which any program may point elsewhere.
    let k = Known {
        detect_file: Some(r"%ProgramFiles%\Tool\data.cfg".into()),
        ..Default::default()
    };
    assert_eq!(resolve(&k, &everything()), [Source::Bundled(Kind::App)]);
}

#[test]
fn the_resolver_falls_back_to_our_icon_for_the_kind_and_only_last() {
    // Nothing on the system: only ours.
    let k = Known {
        name: "Ghost".into(),
        kind: Kind::GameLauncher,
        display_icon: Some(r"C:\Gone\ghost.exe".into()),
        install_location: Some(r"C:\Gone".into()),
        app_path: Some("ghost.exe".into()),
        detect_file: Some(r"C:\Gone\*.exe".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve(&k, &Fake::default()),
        [Source::Bundled(Kind::GameLauncher)]
    );
    // Whatever is known, exactly one bundled icon, at the end.
    for k in [k, Known::default()] {
        let s = resolve(&k, &everything());
        assert!(matches!(s.last(), Some(Source::Bundled(_))));
        let n = s.iter().filter(|s| matches!(s, Source::Bundled(_))).count();
        assert_eq!(n, 1, "{s:?}");
    }
}

#[test]
fn the_same_file_reached_twice_is_read_once() {
    let k = Known {
        name: "Tool".into(),
        display_icon: Some(r"C:\Program Files\Tool\tool.exe,0".into()),
        exe: Some(r"C:\Program Files\Tool\tool.exe".into()),
        install_location: Some(r"C:\Program Files\Tool".into()),
        ..Default::default()
    };
    let s = resolve(&k, &everything());
    assert_eq!(s.len(), 2, "{s:?}");
}

#[test]
fn a_detect_folder_gives_its_main_program() {
    let k = Known {
        name: "Tool".into(),
        detect_file: Some(r"%ProgramFiles%\Tool".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve(&k, &everything())[0],
        Source::File {
            path: p(r"C:\Program Files\Tool\tool.exe"),
            index: 0
        }
    );
}

#[test]
fn an_install_folders_main_program_is_never_its_uninstaller() {
    let exes =
        |v: &[(&str, u64)]| -> Vec<(PathBuf, u64)> { v.iter().map(|(n, s)| (p(n), *s)).collect() };
    // Named like the program wins over a larger file.
    let e = exes(&[(r"C:\A\big.exe", 900), (r"C:\A\SuperZip.exe", 100)]);
    assert_eq!(
        main_program(&e, "Super Zip 9"),
        Some(p(r"C:\A\SuperZip.exe"))
    );
    // Else the largest, never the uninstaller, updater or crash reporter.
    let e = exes(&[
        (r"C:\A\unins000.exe", 5000),
        (r"C:\A\Updater.exe", 4000),
        (r"C:\A\CrashReporter.exe", 3000),
        (r"C:\A\main.exe", 200),
        (r"C:\A\small.exe", 100),
    ]);
    assert_eq!(main_program(&e, "Something"), Some(p(r"C:\A\main.exe")));
    assert_eq!(
        main_program(&exes(&[(r"C:\A\uninstall.exe", 1)]), "A"),
        None
    );
    assert_eq!(main_program(&[], "A"), None);
}

#[test]
fn the_cache_key_includes_the_size() {
    let a = Key {
        source: Source::Stock(Stock::RecycleBin),
        px: 32,
    };
    let b = Key {
        px: 40,
        ..a.clone()
    };
    assert_ne!(a, b);
    let mut m = HashMap::new();
    m.insert(a.clone(), 1);
    m.insert(b.clone(), 2);
    assert_eq!(m.len(), 2);
    assert_eq!(m[&a], 1);
}

static FAKE_LOADS: AtomicUsize = AtomicUsize::new(0);

/// A source "has" an icon of its size unless it is a missing file; the pixels say their size.
fn fake_load(s: &Source, px: u32) -> Option<Pixels> {
    FAKE_LOADS.fetch_add(1, Ordering::SeqCst);
    if matches!(s, Source::File { path, .. } if path.ends_with("missing.exe")) {
        return None;
    }
    Some(Pixels {
        w: px,
        h: px,
        rgba: vec![255; (px * px * 4) as usize],
    })
}

/// Only a hang takes this long, however busy the machine is.
const WAIT: Duration = Duration::from_secs(60);

/// Whether the last [`quiet_load`] ran on a thread whose drive errors are quiet: 0 not yet, 1
/// quiet, 2 not.
#[cfg(windows)]
static LOADED_QUIETLY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// [`fake_load`], noting its thread's error mode.
#[cfg(windows)]
fn quiet_load(s: &Source, px: u32) -> Option<Pixels> {
    let quiet = crate::win32::thread_errors_are_quiet();
    LOADED_QUIETLY.store(if quiet { 1 } else { 2 }, Ordering::SeqCst);
    fake_load(s, px)
}

/// The loader's thread reads with both of the quiet flags set: a program on a drive with no
/// media gives no icon, never Windows' "No Disk" box (#101).
#[cfg(windows)]
#[test]
fn the_loaders_thread_fails_a_drive_without_media_quietly() {
    let l = Loader::new(quiet_load, BUDGET, 100);
    let key = Key {
        source: Source::Stock(Stock::Folder),
        px: 16,
    };
    assert_eq!(l.status(&key), Status::Loading);
    assert!(l.settle(WAIT));
    assert_eq!(LOADED_QUIETLY.load(Ordering::SeqCst), 1);
}

#[test]
fn each_size_is_read_once_and_kept_apart() {
    let l = Loader::new(fake_load, BUDGET, 100);
    let key = |px| Key {
        source: Source::Stock(Stock::Folder),
        px,
    };
    // The first ask queues it; the thread reads it, not the caller.
    assert_eq!(l.status(&key(32)), Status::Loading);
    assert_eq!(l.status(&key(64)), Status::Loading);
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&key(32)), Status::Ready);
    assert_eq!(l.status(&key(64)), Status::Ready);
    assert_eq!(l.pixels(&key(32)).unwrap().w, 32);
    assert_eq!(l.pixels(&key(64)).unwrap().w, 64);
    // Asked again: read from the cache, not again.
    let _ = l.status(&key(32));
    assert!(l.settle(WAIT));
    assert_eq!(l.loads(), 2);
    assert_eq!(l.bytes(), (32 * 32 + 64 * 64) * 4);
}

#[test]
fn a_source_without_an_icon_is_remembered_as_missing() {
    let l = Loader::new(fake_load, BUDGET, 100);
    let key = Key {
        source: Source::File {
            path: p(r"C:\missing.exe"),
            index: 0,
        },
        px: 16,
    };
    l.status(&key);
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&key), Status::Missing);
    assert_eq!(l.loads(), 1);
}

#[test]
fn the_cache_keeps_to_its_budget_dropping_the_least_used() {
    // Room for two 16 px icons (1 KiB each).
    let l = Loader::new(fake_load, 2 * 16 * 16 * 4, 100);
    let key = |i: u32| Key {
        source: Source::DeviceClass(i as u128),
        px: 16,
    };
    l.status(&key(1));
    l.status(&key(2));
    assert!(l.settle(WAIT));
    // 1 is used again, so 2 is the oldest when 3 comes.
    assert_eq!(l.status(&key(1)), Status::Ready);
    l.status(&key(3));
    assert!(l.settle(WAIT));
    assert!(l.bytes() <= 2 * 16 * 16 * 4);
    assert_eq!(l.status(&key(1)), Status::Ready);
    assert_eq!(l.status(&key(3)), Status::Ready);
    // 2 was dropped: asked again, it is read again.
    assert_eq!(l.status(&key(2)), Status::Loading);
    assert!(l.settle(WAIT));
}

#[test]
fn the_number_of_entries_is_bounded_too() {
    let l = Loader::new(fake_load, BUDGET, 3);
    for i in 0..10u32 {
        l.status(&Key {
            source: Source::File {
                path: p(&format!(r"C:\{i}\missing.exe")),
                index: 0,
            },
            px: 16,
        });
        assert!(l.settle(WAIT));
    }
    assert!(l.lock().entries.len() <= 3);
}

fn failing_spawn(_: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    Err(std::io::Error::other("no threads left"))
}

#[test]
fn a_thread_that_wont_start_leaves_our_own_icons_and_no_deadlock() {
    // In a thread of its own, so a deadlock fails the test instead of hanging it.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let l = Loader::new(fake_load, BUDGET, 100).spawning_with(failing_spawn);
        let key = Key {
            source: Source::Stock(Stock::Folder),
            px: 32,
        };
        let first = l.status(&key);
        let then = l.status(&key);
        let k = Known {
            name: "A program".into(),
            kind: Kind::App,
            ..Default::default()
        };
        let sources = (l.sources(&k), l.sources(&k));
        tx.send((first, then, sources, l.loads())).unwrap();
    });
    let (first, then, (before, after), loads) = rx.recv_timeout(WAIT).expect("a deadlock");
    assert_eq!(first, Status::Loading);
    // Nothing will read it: shown as having none, so the list goes on to our own icon.
    assert_eq!(then, Status::Missing);
    assert_eq!(before, None);
    assert_eq!(after.as_deref(), Some(&vec![Source::Bundled(Kind::App)]));
    assert_eq!(loads, 0);
}

static ENDED: AtomicUsize = AtomicUsize::new(0);

fn watched_spawn(work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::spawn(move || {
        work();
        ENDED.fetch_add(1, Ordering::SeqCst);
    });
    Ok(())
}

#[test]
fn the_thread_ends_once_the_loader_is_gone() {
    let l = Loader::new(fake_load, BUDGET, 100).spawning_with(watched_spawn);
    l.status(&Key {
        source: Source::Stock(Stock::Folder),
        px: 16,
    });
    assert!(l.settle(WAIT));
    assert_eq!(
        ENDED.load(Ordering::SeqCst),
        0,
        "ended while the loader was alive"
    );
    drop(l);
    let end = std::time::Instant::now() + WAIT;
    while ENDED.load(Ordering::SeqCst) == 0 {
        assert!(
            std::time::Instant::now() < end,
            "the thread outlived its loader"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

static RESOLVED_ON: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

fn noted_resolve(k: &Known) -> Vec<Source> {
    let name = std::thread::current().name().map(String::from);
    RESOLVED_ON.lock().unwrap().push(name);
    vec![Source::Stock(Stock::Folder), Source::Bundled(k.kind)]
}

#[test]
fn an_item_is_resolved_on_the_loaders_thread_once() {
    let l = Loader::new(fake_load, BUDGET, 100).resolving_with(noted_resolve);
    let k = Known {
        name: "A program".into(),
        kind: Kind::App,
        ..Default::default()
    };
    // The page's ask returns at once; the thread resolves it.
    assert_eq!(l.sources(&k), None);
    assert!(l.settle(WAIT));
    let want = vec![Source::Stock(Stock::Folder), Source::Bundled(Kind::App)];
    assert_eq!(l.sources(&k).as_deref(), Some(&want));
    assert_eq!(l.sources(&k).as_deref(), Some(&want));
    assert_eq!(l.resolves(), 1);
    assert_eq!(
        *RESOLVED_ON.lock().unwrap(),
        vec![Some("mcl-icons".to_string())]
    );
}

fn panicking_load(_: &Source, _: u32) -> Option<Pixels> {
    panic!("a damaged file");
}

#[test]
fn a_read_that_panics_counts_as_no_icon_and_the_thread_goes_on() {
    let l = Loader::new(panicking_load, BUDGET, 100);
    let key = |px| Key {
        source: Source::Stock(Stock::Folder),
        px,
    };
    l.status(&key(16));
    l.status(&key(32));
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&key(16)), Status::Missing);
    assert_eq!(l.status(&key(32)), Status::Missing);
    assert_eq!(l.loads(), 2);
}

#[test]
fn resolved_items_are_bounded_too() {
    let l = Loader::new(fake_load, BUDGET, 3).resolving_with(|k| vec![Source::Bundled(k.kind)]);
    for i in 0..10 {
        l.sources(&Known {
            name: format!("Program {i}"),
            kind: Kind::App,
            ..Default::default()
        });
        assert!(l.settle(WAIT));
    }
    assert!(l.lock().chains.len() <= 3);
}

#[test]
fn an_icon_lands_one_texel_on_each_physical_pixel() {
    for ppp in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        for x in [0.0, 3.2, 10.5, 101.25] {
            let r = Rect::from_min_size(egui::pos2(x, x + 0.4), egui::vec2(16.0, 16.0));
            let (at, px) = place(r, ppp);
            assert_eq!(px, (16.0 * ppp).round() as u32, "at {ppp}");
            for v in [at.min.x, at.min.y, at.max.x, at.max.y] {
                let phys = v * ppp;
                assert!((phys - phys.round()).abs() < 1e-3, "{v} at {ppp}");
            }
            assert!((at.width() * ppp - px as f32).abs() < 1e-3);
            // Never more than half a pixel from where it was asked.
            assert!((at.min.x - r.min.x).abs() * ppp <= 0.5 + 1e-3);
        }
    }
}

#[test]
fn fitting_keeps_the_shape_and_centres_it() {
    // A 4 x 2 opaque red bar made 8 x 8: 8 x 4, centred, transparent above and below.
    let bar = Pixels {
        w: 4,
        h: 2,
        rgba: [255, 0, 0, 255].repeat(8),
    };
    let f = fit(bar, 8);
    assert_eq!((f.w, f.h), (8, 8));
    let a = |x: u32, y: u32| f.rgba[((y * 8 + x) * 4 + 3) as usize];
    assert_eq!(a(4, 0), 0);
    assert_eq!(a(4, 7), 0);
    assert!(a(4, 3) > 200 && a(4, 4) > 200);
    // Edges keep their colour: no darkening from transparent black.
    let i = ((3 * 8 + 4) * 4) as usize;
    assert_eq!(&f.rgba[i..i + 3], &[255, 0, 0]);
    // The right size already: as it is.
    let sq = Pixels {
        w: 2,
        h: 2,
        rgba: vec![9; 16],
    };
    assert_eq!(fit(sq.clone(), 2), sq);
}

#[test]
fn every_kind_has_its_own_bundled_drawing() {
    for k in Kind::ALL {
        let b = bundled(k, 32);
        assert_eq!((b.w, b.h), (32, 32));
        assert!(
            b.rgba.chunks(4).filter(|c| c[3] > 0).count() > 32 * 32 / 8,
            "{k:?}"
        );
    }
    // No two kinds share a drawing.
    let names: Vec<*const icons::Icon> = Kind::ALL.iter().map(|k| k.icon() as *const _).collect();
    for (i, a) in names.iter().enumerate() {
        assert!(!names[i + 1..].contains(a), "{:?}", Kind::ALL[i]);
    }
}

#[test]
fn the_generic_icons_uses_only_shrink() {
    // The exact list: a new use of a generic or bundled icon in a list fails here until it is
    // added and argued in review; a fixed one is taken out of both.
    let places: Vec<&str> = GENERIC_USES.iter().map(|(place, _)| *place).collect();
    assert_eq!(
        places,
        [
            "a program found by a registry key alone, with no file to read",
            "System Info's drive letters",
            "System Info's processor",
            "System Info's memory modules",
            "System Info's built-in devices Windows lists no device for",
            "System Info's network connections Windows lists no device for",
            "System Info's antivirus without a program file",
            "a startup entry with no icon to read",
            "Debloat's apps without a picture in their package",
        ],
        "the generic icon uses changed: {GENERIC_USES:#?}"
    );
    for (place, why) in GENERIC_USES {
        assert!(!place.is_empty() && !why.is_empty());
    }
}

// ---- Packaged apps' logos. ----

/// The folder at `d`, to read from.
fn root(d: &Path) -> Root {
    Root::new(d).expect("a plain folder")
}

fn png(path: &Path, size: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image::RgbaImage::from_pixel(size, size, image::Rgba([0, 120, 215, 255]))
        .save(path)
        .unwrap();
}

#[test]
fn a_manifest_names_its_list_logo() {
    let w10 = r#"<Package><Properties><Logo>Assets\StoreLogo.png</Logo></Properties>
        <Applications><Application Id="App"><uap:VisualElements DisplayName="Calc"
        Square150x150Logo="Assets\Tile.png" Square44x44Logo="Assets\AppList.png"
        BackgroundColor="transparent"/></Application></Applications></Package>"#;
    assert_eq!(manifest_logo(w10).as_deref(), Some(r"Assets\AppList.png"));
    let w81 =
        r#"<m2:VisualElements Square150x150Logo="a.png" Square30x30Logo="Assets\Small.png"/>"#;
    assert_eq!(manifest_logo(w81).as_deref(), Some(r"Assets\Small.png"));
    let w8 = r#"<VisualElements Logo="Assets\Logo.png" SmallLogo="Assets\SmallLogo.png"/>"#;
    assert_eq!(manifest_logo(w8).as_deref(), Some(r"Assets\SmallLogo.png"));
    // Only the package's logo.
    let bare = "<Properties><Logo> Assets\\StoreLogo.png </Logo></Properties>";
    assert_eq!(
        manifest_logo(bare).as_deref(),
        Some(r"Assets\StoreLogo.png")
    );
    // An attribute ending with a known name isn't that name.
    assert_eq!(manifest_logo(r#"<x WideLogo="w.png"/>"#), None);
}

#[test]
fn a_packages_logo_variant_fits_the_size_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("Assets");
    png(&a.join("AppList.png"), 44);
    png(&a.join("AppList.scale-200.png"), 88);
    png(&a.join("AppList.targetsize-16.png"), 16);
    png(&a.join("AppList.targetsize-32.png"), 32);
    png(&a.join("AppList.targetsize-48.png"), 48);
    png(&a.join("AppList.targetsize-32_altform-unplated.png"), 32);
    png(&a.join("AppList.targetsize-64_altform-unplated.png"), 64);
    png(&a.join("AppList.targetsize-256_contrast-black.png"), 256);
    png(&a.join("Other.targetsize-32.png"), 32);
    let pick = |px| {
        package_asset(&root(tmp.path()), r"Assets\AppList.png", px)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    // Full colour first, the smallest big enough, else the largest; never high contrast.
    assert_eq!(pick(24), "AppList.targetsize-32_altform-unplated.png");
    assert_eq!(pick(40), "AppList.targetsize-64_altform-unplated.png");
    assert_eq!(pick(128), "AppList.targetsize-64_altform-unplated.png");
    // Without full-colour variants: the plain ones and scales, by size.
    for f in ["32_altform-unplated", "64_altform-unplated"] {
        std::fs::remove_file(a.join(format!("AppList.targetsize-{f}.png"))).unwrap();
    }
    assert_eq!(pick(40), "AppList.png");
    assert_eq!(pick(80), "AppList.scale-200.png");
    assert_eq!(pick(16), "AppList.targetsize-16.png");
}

#[test]
fn a_package_folder_gives_its_logo_through_its_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("AppxManifest.xml"),
        r#"<Package><uap:VisualElements Square44x44Logo="Assets\L.png"/></Package>"#,
    )
    .unwrap();
    png(&tmp.path().join("Assets").join("L.targetsize-32.png"), 32);
    let r = root(tmp.path());
    let logo = package_logo(&r, 32).unwrap();
    assert!(logo.ends_with("L.targetsize-32.png"));
    let p = png_file(&r, &logo).map(|p| fit(p, 32)).unwrap();
    assert_eq!((p.w, p.h), (32, 32));
    assert_eq!(&p.rgba[..4], &[0, 120, 215, 255]);
    // No manifest: nothing.
    assert!(package_logo(&root(&tmp.path().join("Assets")), 32).is_none());
}

// ---- Browser extensions' icons. ----

#[test]
fn an_extensions_manifest_gives_the_icon_nearest_the_size() {
    let tmp = tempfile::tempdir().unwrap();
    let v = tmp.path().join("1.9.2_0");
    std::fs::create_dir_all(&v).unwrap();
    std::fs::write(
        v.join("manifest.json"),
        "\u{feff}{\"name\": \"x\", \"icons\": {\"16\": \"i/16.png\", \"48\": \"/i/48.png\", \
         \"128\": \"i/128.png\"}}",
    )
    .unwrap();
    for s in [16, 48, 128] {
        png(&v.join("i").join(format!("{s}.png")), s);
    }
    let name = |d: &Path, px| {
        extension_icon(&root(d), px)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(name(&v, 16), "16.png");
    assert_eq!(name(&v, 20), "48.png");
    assert_eq!(name(&v, 48), "48.png");
    assert_eq!(name(&v, 200), "128.png");
    // From the extension's id folder: the newest version folder.
    let old = tmp.path().join("1.10.0_0");
    std::fs::create_dir_all(old.join("i")).unwrap();
    std::fs::write(
        old.join("manifest.json"),
        r#"{"action": {"default_icon": {"32": "i/a32.png"}}}"#,
    )
    .unwrap();
    png(&old.join("i").join("a32.png"), 32);
    // 1.10.0 is newer than 1.9.2: its action's icon, as it has no `icons`.
    assert_eq!(name(tmp.path(), 16), "a32.png");
    // A manifest naming a file that isn't there, or none at all: nothing.
    std::fs::write(
        old.join("manifest.json"),
        r#"{"icons": {"16": "gone.png"}}"#,
    )
    .unwrap();
    assert!(extension_icon(&root(&old), 16).is_none());
    std::fs::write(old.join("manifest.json"), "not json").unwrap();
    assert!(extension_icon(&root(&old), 16).is_none());
}

#[test]
fn a_manifests_path_never_leads_out_of_its_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = tmp.path().join("ext");
    png(&ext.join("i").join("a.png"), 16);
    // A file beside the folder, that `..` would reach.
    png(&tmp.path().join("outside.png"), 16);
    assert!(inside(&ext, "i/a.png").is_some());
    assert!(inside(&ext, "/i/a.png").is_some());
    assert!(inside(&ext, r"i\a.png").is_some());
    let outside = tmp.path().join("outside.png").display().to_string();
    for bad in [
        "../outside.png",
        r"..\outside.png",
        "i/../../outside.png",
        outside.as_str(),
        r"C:\Windows\notepad.exe",
        r"\\host\share\a.png",
        "//host/share/a.png",
        r"\\?\C:\a.png",
        "i/a.png:stream",
        "",
        "/",
    ] {
        assert!(inside(&ext, bad).is_none(), "{bad}");
    }
    // Through the manifest: the escape gives no icon.
    std::fs::write(
        ext.join("manifest.json"),
        format!(
            r#"{{"icons": {{"16": "../outside.png", "32": {:?}}}}}"#,
            outside
        ),
    )
    .unwrap();
    assert!(extension_icon(&root(&ext), 16).is_none());
    assert!(extension_icon(&root(&ext), 32).is_none());
    // A package's logo in a folder outside the package: none either.
    std::fs::write(
        ext.join("AppxManifest.xml"),
        r#"<x Square44x44Logo="..\outside.png"/>"#,
    )
    .unwrap();
    assert!(package_logo(&root(&ext), 16).is_none());
}

#[test]
fn files_and_images_are_read_within_their_limits() {
    let tmp = tempfile::tempdir().unwrap();
    // Too many pixels: refused from the header, before decoding.
    let big = tmp.path().join("big.png");
    png(&big, MOST_SIDE + 1);
    let r = root(tmp.path());
    assert!(png_file(&r, &big).is_none());
    let ok = tmp.path().join("ok.png");
    png(&ok, MOST_SIDE);
    // Only the header is there to judge by: the files are cut off where their pixels begin.
    let header = |p: &Path| {
        let bytes = std::fs::read(p).unwrap();
        let pixels = bytes.windows(4).position(|w| w == b"IDAT").unwrap();
        mcl_iconfile::png_size(&bytes[..pixels + 4])
    };
    assert_eq!(header(&ok), Some((MOST_SIDE, MOST_SIDE)));
    assert_eq!(header(&big), None);
    assert_eq!(
        png_file(&r, &ok).map(|p| (p.w, p.h)),
        Some((MOST_SIDE, MOST_SIDE))
    );
    // Too many bytes: never read.
    let huge = tmp.path().join("huge.png");
    std::fs::write(&huge, vec![0u8; MAX_IMAGE_FILE as usize + 1]).unwrap();
    assert!(png_file(&r, &huge).is_none());
    assert!(r.read(&huge, MAX_IMAGE_FILE).is_none());
    assert_eq!(
        r.read(&ok, MAX_IMAGE_FILE).map(|b| b.is_empty()),
        Some(false)
    );
    // A manifest larger than any real one: not read.
    let m = tmp.path().join("manifest.json");
    let mut text = String::from(r#"{"icons": {"16": "ok.png"}, "pad": ""#);
    text.push_str(&"x".repeat(MAX_MANIFEST as usize));
    text.push_str("\"}");
    std::fs::write(&m, text).unwrap();
    assert!(extension_icon(&r, 16).is_none());
    std::fs::write(&m, r#"{"icons": {"16": "ok.png"}}"#).unwrap();
    assert!(extension_icon(&r, 16).is_some());
}

#[test]
fn an_extensions_icon_loads_at_the_size_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = tmp.path().join("Extensions").join("abc");
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::write(
        ext.join("manifest.json"),
        r#"{"browser_action": {"default_icon": "icon.png"}}"#,
    )
    .unwrap();
    png(&ext.join("icon.png"), 19);
    let source = Source::Extension {
        profile: tmp.path().into(),
        id: "abc".into(),
    };
    let p = load(&source, 40).unwrap();
    assert_eq!((p.w, p.h), (40, 40));
    // An id that is a path reads nothing.
    for id in ["..", r"..\abc", "a/b", ""] {
        let source = Source::Extension {
            profile: tmp.path().into(),
            id: id.into(),
        };
        assert!(load(&source, 40).is_none(), "{id}");
    }
}

/// A junction at `link` to `target`, made as `mklink /J` does and as the account's unelevated
/// programs would (win32.rs `make_link_theirs`, for CI's runner, whose programs are all
/// administrators'); `cmd` opens no window of its own (`CREATE_NO_WINDOW`), so a test never shows
/// one.
#[cfg(windows)]
pub(crate) fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let made = std::process::Command::new("cmd")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(made);
    crate::win32::make_link_theirs(link);
}

/// A file is checked where it really is, on the handle it is read from: a junction swapped in
/// for a folder after the manifest's path passed its check leads out of the folder, and gives
/// nothing; a link as the file itself gives nothing either.
#[cfg(windows)]
#[test]
fn a_link_swapped_in_after_the_check_leads_nowhere() {
    let tmp = tempfile::tempdir().unwrap();
    let ext = tmp.path().join("ext");
    let outside = tmp.path().join("outside");
    png(&ext.join("i").join("a.png"), 16);
    png(&outside.join("a.png"), 16);
    std::fs::write(ext.join("manifest.json"), r#"{"icons": {"16": "i/a.png"}}"#).unwrap();
    let r = root(&ext);
    let file = inside(r.dir(), "i/a.png").expect("the path as written stays inside");
    assert!(png_file(&r, &file).is_some());
    // Now `i` becomes a junction to a folder outside, after the check.
    std::fs::remove_dir_all(ext.join("i")).unwrap();
    junction(&ext.join("i"), &outside);
    assert!(
        ext.join("i").join("a.png").is_file(),
        "the junction leads out"
    );
    assert!(png_file(&r, &file).is_none());
    assert!(r.read(&file, MAX_IMAGE_FILE).is_none());
    assert!(extension_icon(&r, 16).is_none());
    // The folder itself a junction: refused as a folder to read from.
    let link = tmp.path().join("link");
    junction(&link, &outside);
    assert!(Root::new(&link).is_none());
}

/// An extension's folder must be its profile's own: a junction put in its place (to anywhere,
/// even to another of the profile's folders' outside), or a profile reached through a link the
/// account's programs made, gives no icon.
#[cfg(windows)]
#[test]
fn an_extension_folder_that_is_a_link_gives_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let elsewhere = tmp.path().join("elsewhere");
    std::fs::create_dir_all(profile.join("Extensions")).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(
        elsewhere.join("manifest.json"),
        r#"{"icons": {"16": "a.png"}}"#,
    )
    .unwrap();
    png(&elsewhere.join("a.png"), 16);
    junction(&profile.join("Extensions").join("abc"), &elsewhere);
    assert!(extension_root(&profile, "abc").is_none());
    // The same files in a real folder of the profile: read.
    let own = profile.join("Extensions").join("own");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::copy(elsewhere.join("manifest.json"), own.join("manifest.json")).unwrap();
    png(&own.join("a.png"), 16);
    assert!(extension_root(&profile, "own").is_some());
    // The profile reached through a junction the account's programs made (in their own
    // folder): nothing, even though the extension's folder is real.
    let via = tmp.path().join("via");
    junction(&via, &profile);
    assert!(extension_root(&via, "own").is_none());
    // A link further up the way: the same.
    let up = tmp.path().join("up");
    junction(&up, tmp.path());
    assert!(up.join("profile").join("Extensions").join("own").is_dir());
    assert!(extension_root(&up.join("profile"), "own").is_none());
}

// ---- The system's own icons, read for real (Windows). ----

/// A fifth of the square or more is drawn, and what is drawn is mostly opaque (a glass
/// Recycle Bin is partly see-through, so "opaque" is at least half).
#[cfg(windows)]
fn looks_like_an_icon(p: &Pixels, px: u32) {
    assert_eq!((p.w, p.h), (px, px));
    let ink = p.rgba.chunks(4).filter(|c| c[3] > 0).count();
    let solid = p.rgba.chunks(4).filter(|c| c[3] >= 128).count();
    let all = (px * px) as usize;
    assert!(ink * 5 >= all, "{ink} of {all} drawn");
    assert!(ink < all, "no transparent pixel: the alpha was lost");
    assert!(solid * 10 >= ink * 6, "{solid} of {ink} solid");
}

#[cfg(windows)]
#[test]
fn notepad_and_the_recycle_bin_load_at_32_and_64_px() {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let notepad = Source::File {
        path: PathBuf::from(format!(r"{root}\notepad.exe")),
        index: 0,
    };
    for px in [32, 64] {
        looks_like_an_icon(&load(&notepad, px).expect("notepad's icon"), px);
        let bin = load(&Source::Stock(Stock::RecycleBin), px).expect("the Recycle Bin's icon");
        looks_like_an_icon(&bin, px);
    }
    // Through the loader's thread too.
    let l = Loader::default();
    let key = Key {
        source: Source::Stock(Stock::RecycleBin),
        px: 32,
    };
    l.status(&key);
    assert!(l.settle(WAIT));
    looks_like_an_icon(&l.pixels(&key).unwrap(), 32);
}

#[cfg(windows)]
#[test]
fn the_shell_is_asked_only_for_files_that_hold_their_icon() {
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "notes.txt",
        "a.lnk",
        "a.url",
        "a.library-ms",
        "a.searchConnector-ms",
    ] {
        let f = tmp.path().join(name);
        std::fs::write(&f, "x").unwrap();
        assert!(load(&Source::Shell(f), 32).is_none(), "{name}");
    }
    // Nor a folder (its desktop.ini may point elsewhere).
    assert!(load(&Source::Shell(tmp.path().into()), 32).is_none());
    // A network path, never.
    assert!(load(&Source::Shell(p(r"\\host\share\a.exe")), 32).is_none());
    assert!(
        load(
            &Source::File {
                path: p(r"\\host\share\a.exe"),
                index: 0
            },
            32
        )
        .is_none()
    );
    // A program: its own icon, as the shell shows it.
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let notepad = PathBuf::from(format!(r"{root}\notepad.exe"));
    looks_like_an_icon(&load(&Source::Shell(notepad), 32).unwrap(), 32);
}

#[cfg(windows)]
#[test]
fn the_disk_drive_class_loads() {
    let p = load(&Source::DeviceClass(DISK_DRIVES), 32).expect("the disk drives' icon");
    looks_like_an_icon(&p, 32);
}

/// A Firefox extension is one file, its package: its icon comes out of it at the size asked.
#[test]
fn a_firefox_extensions_icon_comes_out_of_its_package() {
    let tmp = tempfile::tempdir().unwrap();
    let id = "{0f1e2d3c-0000-4000-8000-000000000001}";
    let folder = tmp.path().join("extensions");
    std::fs::create_dir_all(&folder).unwrap();
    let picture = made_up::png(48, &|_, _| [10, 200, 30, 255]);
    let package = made_up::zip(&[
        ("manifest.json", br#"{"icons": {"48": "i/48.png"}}"#, true),
        ("i/48.png", &picture, true),
    ]);
    std::fs::write(folder.join(format!("{id}.xpi")), package).unwrap();
    let k = Known::of(Item::Extension(tmp.path(), id));
    let sources = resolve(&k, &Live);
    assert!(
        matches!(sources[0], Source::Extension { .. }),
        "{sources:?}"
    );
    let p = load(&sources[0], 20).unwrap();
    assert_eq!((p.w, p.h), (20, 20));
    assert_eq!(p.rgba[(10 * 20 + 10) * 4..][..4], [10, 200, 30, 255]);
}

// ---- What a row is, and what it shows when there is nothing to read. ----

/// Every kind of row a page can have, on a PC with none of its files: a Windows item, a file, a
/// folder and a drive still show Windows' own icon; only a program, a Store app and an extension
/// come down to our drawing, each to the one of its kind.
#[test]
fn only_programs_apps_and_extensions_come_down_to_our_drawings() {
    let sys = Fake {
        env: HashMap::from([("SystemRoot".into(), r"C:\Windows".into())]),
        ..Default::default()
    };
    let profile = p(r"C:\Profiles\one");
    let ours = |kind| vec![Source::Bundled(kind)];
    let windows = |stock| vec![Source::Stock(stock), Source::Bundled(Kind::App)];
    let photo = p(r"D:\Old\Boat.JPG");
    let gone = p(r"D:\Old\gone.exe");
    for (item, want) in [
        (Item::Program("Paper Boat", None), ours(Kind::App)),
        (
            Item::Program("Paper Boat", Some(r"C:\Boat\boat.exe,0")),
            ours(Kind::App),
        ),
        (Item::Extension(&profile, "abc"), ours(Kind::Addon)),
        (
            Item::App("Boat_abc"),
            vec![
                Source::Package("Boat_abc".into()),
                Source::Bundled(Kind::App),
            ],
        ),
        (
            Item::Windows(r"System32\rstrui.exe"),
            vec![
                Source::Stock(Stock::Application),
                Source::Bundled(Kind::SystemTool),
            ],
        ),
        (Item::Folder, windows(Stock::Folder)),
        (Item::Drive(Stock::DriveCd), windows(Stock::DriveCd)),
        (
            Item::File(&photo),
            [
                vec![Source::FileType("jpg".into())],
                windows(Stock::Document),
            ]
            .concat(),
        ),
        (Item::File(&gone), windows(Stock::Application)),
    ] {
        assert_eq!(resolve(&Known::of(item), &sys), want, "{item:?}");
    }
}

/// A listed program shows its own icon, any other file its type's: thousands of files of one type
/// are one icon.
#[test]
fn a_listed_file_shows_its_own_icon_or_its_types() {
    let (one, two) = (p(r"C:\a\one.txt"), p(r"C:\b\two.TXT"));
    let program = p(r"C:\a\tool.exe");
    let sys = Fake {
        files: vec![one.clone(), two.clone(), program.clone()],
        ..Default::default()
    };
    let first = |path: &Path| resolve(&Known::of(Item::File(path)), &sys)[0].clone();
    assert_eq!(first(&one), Source::FileType("txt".into()));
    assert_eq!(first(&one), first(&two));
    let own = Source::File {
        path: program.clone(),
        index: 0,
    };
    assert_eq!(first(&program), own);
    // An ending that could lead elsewhere in the registry isn't asked for.
    let odd = PathBuf::from(r"C:\a\x.b c");
    assert_eq!(first(&odd), Source::Stock(Stock::Document));
}

#[cfg(windows)]
#[test]
fn a_file_types_icon_is_the_computers() {
    looks_like_an_icon(&load(&Source::FileType("txt".into()), 20).unwrap(), 20);
    assert!(load(&Source::FileType("mcl-no-such-ending".into()), 20).is_none());
}

// ---- A program's own file. ----

/// One flat colour for each stored size.
fn program_of(sides: &[(u32, u8)]) -> Vec<u8> {
    let stored = sides
        .iter()
        .map(|&(side, c)| made_up::bitmap(side, 32, &|_, _| [c, c, c, 255]));
    made_up::program(&[(1, stored.collect())], true)
}

/// At 125 % a 16 px picture isn't made larger, which blurs it: a large one is made smaller.
#[cfg(windows)]
#[test]
fn a_programs_icon_is_made_from_its_larger_picture() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Paper Boat.exe");
    std::fs::write(
        &path,
        program_of(&[(16, 16), (32, 32), (48, 48), (128, 128)]),
    )
    .unwrap();
    let shown = |index, px| {
        let source = Source::File {
            path: path.clone(),
            index,
        };
        load(&source, px).map(|p| {
            assert_eq!((p.w, p.h), (px, px));
            p.rgba[((px / 2 * px + px / 2) * 4) as usize]
        })
    };
    for (px, from) in [
        (16, 16),
        (20, 48),
        (24, 48),
        (32, 32),
        (40, 128),
        (48, 48),
        (64, 128),
    ] {
        assert_eq!(shown(0, px), Some(from), "{px} px");
    }
    // Its entry names an icon it doesn't have (any more): its first one.
    assert_eq!(shown(-205, 16), Some(16));
    // Damaged, cut short, or no program at all: no icon, and nothing else happens.
    for bytes in [
        &program_of(&[(16, 16)])[..700],
        b"MZ",
        b"",
        b"not a program",
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(shown(0, 16), None);
    }
}

// ---- Files that change, and reads that don't end. ----

/// A program that was updated is read again, and shows its old icon until the new one is there.
#[test]
fn a_program_that_changed_is_read_again() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("boat.exe");
    std::fs::write(&path, b"one").unwrap();
    let k = Known {
        exe: Some(path.display().to_string()),
        ..Default::default()
    };
    let l = Loader::new(fake_load, BUDGET, 100);
    let ask = || l.sources_known_for(&k, Duration::ZERO, Duration::ZERO);
    assert!(ask().is_none());
    assert!(l.settle(WAIT));
    let key = Key {
        source: l
            .sources_known_for(&k, Duration::MAX, Duration::ZERO)
            .unwrap()[0]
            .clone(),
        px: 16,
    };
    l.status(&key);
    assert!(l.settle(WAIT));
    let bytes = l.bytes();
    // A list that shows it all the time doesn't look at its file again.
    let always = Duration::from_secs(3600);
    assert!(l.sources_known_for(&k, Duration::ZERO, always).is_some());
    assert!(l.settle(WAIT));
    assert_eq!(l.resolves(), 1);
    // Looked at again, the same as before: not read again.
    assert!(ask().is_some());
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&key), Status::Ready);
    assert!(l.settle(WAIT));
    assert_eq!((l.resolves(), l.loads()), (2, 1));

    std::fs::write(&path, b"another").unwrap();
    assert!(ask().is_some(), "known as it was, meanwhile");
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&key), Status::Ready, "the old icon, meanwhile");
    assert!(l.settle(WAIT));
    assert_eq!((l.loads(), l.bytes()), (2, bytes));
    l.status(&key);
    assert!(l.settle(WAIT));
    assert_eq!(l.loads(), 2, "once");
}

/// A gate that reads wait at until the test opens it.
struct Gate(Mutex<bool>, Condvar);

impl Gate {
    const fn shut() -> Gate {
        Gate(Mutex::new(false), Condvar::new())
    }

    fn open(&self) {
        *self.0.lock().unwrap() = true;
        self.1.notify_all();
    }

    fn wait(&self) {
        let mut open = self.0.lock().unwrap();
        while !*open {
            open = self.1.wait(open).unwrap();
        }
    }
}

fn is_called(s: &Source, name: &str) -> bool {
    matches!(s, Source::File { path, .. } if path.to_string_lossy().contains(name))
}

fn key_of(name: &str) -> Key {
    Key {
        source: Source::File {
            path: name.into(),
            index: 0,
        },
        px: 16,
    }
}

/// Waits for `done`; the limit is only there so that a hang fails.
fn until(l: &Loader, done: &dyn Fn(&State) -> bool) {
    let end = Instant::now() + WAIT;
    while !done(&l.lock()) {
        assert!(Instant::now() < end, "it hangs");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn reading(k: &Key) -> impl Fn(&State) -> bool {
    let k = k.clone();
    move |s| matches!(&s.busy, Some((Job::Load(b), _)) if *b == k)
}

/// A read that doesn't end is given up, and the icons after it still come; when several don't end,
/// nothing more is read until one does. No list waits forever, and what wasn't read is read then.
#[test]
fn a_read_that_never_ends_keeps_no_other_icon_away() {
    static GATE: Gate = Gate::shut();
    fn stuck_load(s: &Source, px: u32) -> Option<Pixels> {
        if is_called(s, "stuck") {
            GATE.wait();
        }
        fake_load(s, px)
    }
    let l = Loader::new(stuck_load, BUDGET, 100);
    assert_eq!(l.waiting(), None);
    let stuck = |n: u32| key_of(&format!("stuck{n}.exe"));
    let after = |n: u32| key_of(&format!("after{n}.exe"));
    for n in 1..=MOST_STUCK {
        l.status(&stuck(n));
        l.status(&after(n));
        until(&l, &reading(&stuck(n)));
        // Not before its time.
        l.check(WAIT * 100);
        assert_eq!(l.status(&stuck(n)), Status::Loading);
        l.check(Duration::ZERO);
        assert_eq!(l.status(&stuck(n)), Status::Missing, "{n}");
        if n < MOST_STUCK {
            assert!(l.settle(WAIT));
            assert_eq!(l.status(&after(n)), Status::Ready, "{n}");
        } else {
            assert_eq!(l.status(&after(n)), Status::Missing);
        }
    }
    let later = key_of("later.exe");
    assert_eq!(l.status(&later), Status::Missing);
    let unread = Known {
        kind: Kind::Office,
        ..Default::default()
    };
    assert_eq!(
        *l.sources(&unread).unwrap(),
        [Source::Bundled(Kind::Office)]
    );
    assert_eq!(
        l.waiting(),
        Some(LATE_POLL),
        "drawn again for a late answer"
    );

    GATE.open();
    until(&l, &|s| s.stuck == 0);
    for n in 1..=MOST_STUCK {
        assert_eq!(l.status(&stuck(n)), Status::Ready, "a late answer counts");
    }
    // Neither was read while nothing was: both are now.
    l.status(&after(MOST_STUCK));
    l.status(&later);
    assert!(l.settle(WAIT));
    assert_eq!(l.status(&after(MOST_STUCK)), Status::Ready);
    assert_eq!(l.status(&later), Status::Ready);
    assert_eq!(l.waiting(), None);
}

/// A drive that is slow to wake: its icon shows once it answers, with no restart, and it isn't
/// read a second time meanwhile, which would use up the threads.
#[test]
fn a_slow_read_that_ends_after_it_was_given_up_still_gives_its_icon() {
    static GATE: Gate = Gate::shut();
    fn slow_load(s: &Source, px: u32) -> Option<Pixels> {
        if is_called(s, "slow") {
            GATE.wait();
        }
        fake_load(s, px)
    }
    let l = Loader::new(slow_load, BUDGET, 100);
    let slow = key_of("slow.exe");
    l.status(&slow);
    until(&l, &reading(&slow));
    l.check(Duration::ZERO);
    assert_eq!(l.status(&slow), Status::Missing);
    assert!(l.settle(WAIT));
    assert_eq!((l.loads(), l.lock().stuck), (0, 1));
    GATE.open();
    until(&l, &|s| s.stuck == 0);
    assert_eq!(l.status(&slow), Status::Ready);
    assert!(l.pixels(&slow).is_some());
    assert_eq!(l.loads(), 1);
}

/// The same for the look at an item's files: its own sources take our drawing's place.
#[test]
fn a_slow_look_at_the_files_still_gives_the_items_sources() {
    static GATE: Gate = Gate::shut();
    fn slow_resolve(k: &Known) -> Vec<Source> {
        GATE.wait();
        vec![key_of("own.exe").source, Source::Bundled(k.kind)]
    }
    let l = Loader::new(fake_load, BUDGET, 100).resolving_with(slow_resolve);
    let k = Known::default();
    let ask = || l.sources_known_for(&k, Duration::ZERO, Duration::ZERO);
    assert!(ask().is_none());
    until(&l, &|s| s.busy.is_some());
    l.check(Duration::ZERO);
    assert_eq!(*ask().unwrap(), [Source::Bundled(Kind::App)]);
    assert!(l.lock().queue.is_empty(), "not looked at a second time");
    GATE.open();
    until(&l, &|s| s.stuck == 0);
    let found = l.sources(&k).unwrap();
    assert_eq!(found[0], key_of("own.exe").source);
}
