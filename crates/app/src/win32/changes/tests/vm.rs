//! What only the test machines may run: changes an administrator makes (HKLM, owners given back,
//! the real `%ProgramData%`, System32, restore points, disks of other file systems), and what
//! reaches outside a test's own folder and key (the account's own CLSID key, a hive's own key).
//! Each test is `#[ignore]`d and named `vm_*`. In a test machine, elevated, the whole module runs (its other
//! tests then run elevated too: held items get their real security, owners are given back):
//!
//! ```text
//! <test binary> win32::changes --include-ignored --test-threads=1   (MCL_VM_SR=off, then on)
//! ```
//!
//! first with System Restore off (`MCL_VM_SR=off`), then on (`MCL_VM_SR=on`); then the machine
//! is reverted to its clean checkpoint.
//!
//! Windows itself may drop older restore points while it makes another, and then the tests that
//! need them to stay rightly fail. Its System log (Volsnap) says why:
//!
//! - event 33, the oldest: the storage's limit is reached. Raise it for those tests (`vssadmin
//!   resize shadowstorage`). `vm_a_cancel_never_costs_the_way_back` is for a machine at its limit;
//! - event 25, all of them, on a slow disk: the storage "could not grow in time"
//!   (`Checkpoint-Computer` in a row shows it too). Set its least size
//!   (`HKLM\SYSTEM\CurrentControlSet\Services\VolSnap`, `MinDiffAreaFileSize`, in MB), then delete
//!   the shadow copies there are. One point may take that much, so the limit has to be well above
//!   it; the points together took less than that each (ten stayed within 9 GB with 1000 set).

mod cancel;
mod folder;
mod full;
mod owner;
mod power;
mod take;

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_changes::{
    Action, BatchKind, Change, Config, Engine, ErrorKind, HELD_SECURITY, NamedValue, Outcome,
    RegKey, RegRoot, RegTree, RegView, RestorePointRecord, RestorePointResult, RunProgress, Side,
    System, UndoOptions,
};

use super::super::Win32System;
use super::{
    Probe, TestKey, as_windows_writes, id_of, kind, sample_folder, sample_tree, sddl, sid,
    snapshot, sz, unique, value,
};

/// TrustedInstaller's SID.
const TI: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// These tests change the system: only elevated, in a test machine.
fn elevated() {
    assert_eq!(
        super::super::super::is_elevated(),
        Some(true),
        "the vm_* tests run elevated, in a test machine only"
    );
}

/// The system's drive (`C:`).
fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned())
}

/// A key of this run, `HKLM\SOFTWARE\MisterCleanerTest-<unique>`, in `view`.
fn hklm_key(view: RegView) -> RegKey {
    RegKey::new(
        RegRoot::LocalMachine,
        &format!(r"SOFTWARE\MisterCleanerTest-{}", unique()),
    )
    .in_view(view)
}

/// `tree` with its values and subkeys in name order, all the way down.
fn sorted(mut tree: RegTree) -> RegTree {
    tree.values.sort_by_key(|v| v.name.to_lowercase());
    tree.subkeys = tree.subkeys.into_iter().map(sorted).collect();
    tree.subkeys.sort_by_key(|k| k.name.to_lowercase());
    tree
}

/// A tree whose keys are owned by the system and by TrustedInstaller, as Windows' own are:
/// written back only with the right to restore.
fn owned_tree() -> RegTree {
    let key = |name: &str, security: String| RegTree {
        name: name.to_owned(),
        values: vec![NamedValue {
            name: "v".to_owned(),
            value: value(2, &sz(r"%SystemRoot%\system32")),
        }],
        subkeys: Vec::new(),
        security: Some(security),
        class: None,
        volatile: false,
    };
    RegTree {
        name: "owned".to_owned(),
        values: Vec::new(),
        subkeys: vec![
            key(
                "ByInstaller",
                format!("O:{TI}G:SYD:P(A;CI;KA;;;{TI})(A;CI;KA;;;BA)(A;CI;KR;;;SY)"),
            ),
            key(
                "BySystem",
                "O:SYG:SYD:P(A;CI;KA;;;SY)(A;CI;KA;;;BA)".to_owned(),
            ),
        ],
        security: None,
        class: None,
        volatile: false,
    }
}

/// A link key at `link` to `target`, both under HKLM in `link`'s view.
fn hklm_link(link: &RegKey, target: &RegKey) {
    use windows_sys::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_ALL_ACCESS, KEY_CREATE_LINK, REG_LINK, REG_OPTION_CREATE_LINK,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    let path: Vec<u16> = link.path.encode_utf16().chain(Some(0)).collect();
    let mut h = std::ptr::null_mut();
    // SAFETY: a predefined key and a NUL-terminated path; `h` receives a key, closed below.
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            path.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_CREATE_LINK,
            KEY_ALL_ACCESS | KEY_CREATE_LINK | super::super::view_flag(link.view),
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(r, 0, "no link key: Windows said {r}");
    // The target as the kernel names it: the 32-bit view's keys are under WOW6432Node.
    let real = match (link.view, target.path.split_once('\\')) {
        (RegView::Bits32, Some((first, rest))) if cfg!(target_pointer_width = "64") => {
            format!(r"{first}\WOW6432Node\{rest}")
        }
        _ => target.path.clone(),
    };
    let to = format!(r"\REGISTRY\MACHINE\{real}");
    let data: Vec<u8> = to.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let name: Vec<u16> = "SymbolicLinkValue".encode_utf16().chain(Some(0)).collect();
    // SAFETY: the key just made; a NUL-terminated name; `data` is its length in bytes.
    let r = unsafe {
        let r = RegSetValueExW(
            h,
            name.as_ptr(),
            0,
            REG_LINK,
            data.as_ptr(),
            data.len() as u32,
        );
        RegCloseKey(h);
        r
    };
    assert_eq!(r, 0, "the link's target couldn't be written");
}

#[test]
#[ignore = "test machines only: changes HKLM"]
fn vm_hklm_keys_round_trip_in_both_views_owners_included() {
    elevated();
    let mut sys = Win32System::new();
    for view in [RegView::Native, RegView::Bits32] {
        let key = hklm_key(view);
        let tree = key.child("tree");
        sample_tree(&mut sys, &tree);
        sys.reg_import_key(&tree.child("owned"), &owned_tree(), false)
            .unwrap();
        let before = sys.reg_export_key(&tree).unwrap().expect("exported");
        let owned = &before
            .subkeys
            .iter()
            .find(|k| k.name == "owned")
            .unwrap()
            .subkeys;
        assert!(
            owned[0]
                .security
                .as_deref()
                .unwrap()
                .starts_with(&format!("O:{TI}"))
        );
        assert!(owned[1].security.as_deref().unwrap().starts_with("O:SY"));
        sys.reg_delete_key(&tree).unwrap();
        assert_eq!(sys.reg_key(&tree).unwrap(), None);
        sys.reg_import_key(&tree, &before, false).unwrap();
        assert_eq!(
            sys.reg_export_key(&tree).unwrap().map(sorted),
            Some(sorted(before))
        );
        // A link key: refused on the way, removed as a link, its target kept.
        let target = key.child("target");
        sys.reg_set_value(&target, "kept", &value(4, &[1, 0, 0, 0]))
            .unwrap();
        let holder = key.child("holder");
        sys.reg_set_value(&holder, "v", &value(4, &[0; 4])).unwrap();
        hklm_link(&holder.child("link"), &target);
        assert!(sys.reg_link_on_path(&holder.child("link")).unwrap());
        assert_eq!(
            kind(sys.reg_value(&holder.child("link"), "kept")),
            ErrorKind::Changed
        );
        assert_eq!(kind(sys.reg_export_key(&holder)), ErrorKind::AccessDenied);
        sys.reg_delete_key(&holder).unwrap();
        assert_eq!(
            sys.reg_value(&target, "kept").unwrap(),
            Some(value(4, &[1, 0, 0, 0]))
        );
        sys.reg_delete_key(&key).unwrap();
    }
    // The two views are two keys on 64-bit Windows.
    let key = hklm_key(RegView::Bits32);
    sys.reg_set_value(&key, "v", &value(4, &[5, 0, 0, 0]))
        .unwrap();
    let native = RegKey::new(RegRoot::LocalMachine, &key.path);
    let seen = sys.reg_value(&native, "v").unwrap();
    sys.reg_delete_key(&key).unwrap();
    if cfg!(target_pointer_width = "64") {
        assert_eq!(seen, None);
    }
}

#[test]
#[ignore = "test machines only: makes the engine's folder in %ProgramData%"]
fn vm_the_engine_folder_in_program_data_is_made_for_administrators_only() {
    elevated();
    let top = super::super::program_data().unwrap();
    let home = super::super::super::admin_home::take().unwrap();
    let dir = home.changes();
    let mut sys = Win32System::new();
    sys.secure_dir(&dir).unwrap();
    assert_eq!(home.dir().parent(), Some(top.as_path()));
    for made in [home.dir().to_owned(), dir.clone()] {
        let rule = sddl(&sys, &made);
        eprintln!("{}: {rule}", made.display());
        assert!(rule.starts_with("O:BA"), "{}: {rule}", made.display());
        let dacl = &rule[rule.find("D:").unwrap()..];
        assert!(
            dacl.starts_with("D:P")
                && dacl.ends_with("(A;OICI;RC;;;OW)(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"),
            "{}: {rule}",
            made.display()
        );
    }
    // Held: not even an administrator renames it meanwhile.
    let moved = top.join("Mister Cleaner moved");
    assert!(std::fs::rename(home.dir(), &moved).is_err());
    // The next copy finds the same one, and any copy knows it.
    let again = super::super::super::admin_home::take().unwrap();
    assert_eq!(again.dir(), home.dir());
    let found = super::super::super::admin_home::find().unwrap();
    assert_eq!(found.now.as_deref(), Some(home.dir()));
    drop(sys);
    // A folder the Users may write, and one a standard account owns, are refused.
    let weak = top.join(format!("MisterCleanerTest-{}", unique()));
    std::fs::create_dir(&weak).unwrap();
    let mut sys = Win32System::new();
    let id = id_of(&sys, &weak);
    sys.set_file_security(
        &weak,
        id,
        "O:BAG:SYD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1301bf;;;BU)",
    )
    .unwrap();
    assert_eq!(
        kind(sys.secure_dir(&weak.join("changes"))),
        ErrorKind::AccessDenied
    );
    sys.set_file_security(&weak, id, "O:BUG:SYD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
        .unwrap();
    assert_eq!(
        kind(sys.secure_dir(&weak.join("changes"))),
        ErrorKind::AccessDenied
    );
    assert!(!weak.join("changes").exists());
    sys.delete_tree(&weak, id).unwrap();
}

/// What a test of the engine in the real places acts on: a folder at the drive's root with
/// items owned by the system, a file of its own in System32 owned by TrustedInstaller, keys in
/// HKLM in both views and in the account's hive.
struct RealWorld {
    work: PathBuf,
    system32: PathBuf,
    keys: Vec<RegKey>,
    user: TestKey,
}

impl RealWorld {
    fn new() -> RealWorld {
        let root = PathBuf::from(format!(
            r"{}\MisterCleanerTest-{}",
            system_drive(),
            unique()
        ));
        let mut dir = [0u16; 260];
        // SAFETY: `dir` holds its length in characters.
        let n = unsafe {
            windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(
                dir.as_mut_ptr(),
                dir.len() as u32,
            )
        } as usize;
        let system32 = PathBuf::from(String::from_utf16_lossy(&dir[..n]))
            .join(format!("MisterCleanerTest-{}.dat", unique()));
        std::fs::create_dir_all(root.join("work")).unwrap();
        RealWorld {
            work: root.join("work"),
            system32,
            keys: vec![hklm_key(RegView::Native), hklm_key(RegView::Bits32)],
            user: TestKey::new(),
        }
    }

    fn fill(&self) {
        let mut sys = Win32System::new();
        let root = self.work.parent().unwrap();
        sample_folder(&self.work.join("item"), &root.join("outside"));
        let by_system = self.work.join("item").join("by-system.txt");
        std::fs::write(&by_system, b"the system's").unwrap();
        sys.set_file_security(
            &by_system,
            id_of(&sys, &by_system),
            "O:SYG:SYD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;0x1200a9;;;BU)",
        )
        .unwrap();
        let log = self.work.join("t.log");
        std::fs::write(&log, b"a log the system owns").unwrap();
        sys.set_file_security(
            &log,
            id_of(&sys, &log),
            "O:SYG:SYD:PAI(A;;FA;;;SY)(A;;FA;;;BA)",
        )
        .unwrap();
        std::fs::write(&self.system32, b"in System32").unwrap();
        sys.set_file_security(
            &self.system32,
            id_of(&sys, &self.system32),
            &format!("O:{TI}G:SYD:P(A;;FA;;;{TI})(A;;FA;;;BA)(A;;0x1200a9;;;SY)"),
        )
        .unwrap();
        for key in &self.keys {
            sample_tree(&mut sys, &key.child("tree"));
            sys.reg_import_key(&key.child("tree").child("owned"), &owned_tree(), false)
                .unwrap();
            sys.reg_set_value(key, "gone", &value(11, &7u64.to_le_bytes()))
                .unwrap();
        }
        sys.reg_set_value(&self.user.0, "gone", &value(1, &sz("old")))
            .unwrap();
    }

    fn changes(&self) -> Vec<Change> {
        let mut out = vec![
            Change::Remove {
                path: self.work.join("item"),
                root: None,
            },
            Change::Remove {
                path: self.system32.clone(),
                root: None,
            },
            Change::Truncate {
                path: self.work.join("t.log"),
                root: None,
            },
            Change::DeleteValue {
                key: self.user.0.clone(),
                name: "gone".to_owned(),
            },
        ];
        for key in &self.keys {
            out.push(Change::DeleteKey {
                key: key.child("tree"),
            });
            out.push(Change::DeleteValue {
                key: key.clone(),
                name: "gone".to_owned(),
            });
            out.push(Change::SetValue {
                key: key.child("made"),
                name: "v".to_owned(),
                value: value(4, &[1, 0, 0, 0]),
            });
        }
        out
    }

    /// Everything the changes touch, as an undo must give it back (see `engine::World::state`).
    fn state(&self) -> impl PartialEq + std::fmt::Debug + use<> {
        let sys = Win32System::new();
        let mut files = snapshot(&sys, &self.work);
        files.retain(|e| !e.0.as_os_str().is_empty());
        let system32 = (
            std::fs::read(&self.system32).ok(),
            sys.file_id(&self.system32)
                .unwrap()
                .map(|id| sys.file_security(&self.system32, id).unwrap()),
        );
        let keys: Vec<_> = self
            .keys
            .iter()
            .chain([&self.user.0])
            .map(|k| sys.reg_export_key(k).unwrap().map(sorted))
            .collect();
        (files, system32, keys)
    }
}

impl Drop for RealWorld {
    fn drop(&mut self) {
        let mut sys = Win32System::new();
        let root = self.work.parent().unwrap();
        if let Ok(Some(id)) = sys.file_id(root) {
            let _ = sys.delete_tree(root, id);
        }
        if let Ok(Some(id)) = sys.file_id(&self.system32) {
            let _ = sys.delete_tree(&self.system32, id);
        }
        for key in &self.keys {
            let _ = sys.reg_delete_key(key);
        }
    }
}

/// What is directly in each batch folder of the holding area: the held items.
fn held_items(holding: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for batch in std::fs::read_dir(holding).into_iter().flatten().flatten() {
        for item in std::fs::read_dir(batch.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            out.push(item.path());
        }
    }
    out
}

#[test]
#[ignore = "test machines only: changes System32, HKLM and %ProgramData%"]
fn vm_a_batch_in_the_real_places_round_trips_exactly() {
    elevated();
    let world = RealWorld::new();
    world.fill();
    let before = world.state();
    let top = super::super::program_data().unwrap();
    let config = Config {
        side: Side::Windows,
        dir: top.join("Mister Cleaner").join("changes"),
        protected_paths: vec![top.join("Mister Cleaner")],
        protected_keys: Vec::new(),
    };
    let (mut engine, _) =
        Engine::open(Probe::new(Win32System::new()), config).expect("engine opens");
    let preview = engine.preview("Test", world.changes());
    for item in preview.items() {
        assert_eq!(item.action, Action::Apply, "{}", item.text());
    }
    let report = engine
        .run(&preview, &mut |_: &mcl_changes::SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    // Each held item is the Administrators' and the system's alone while held: the two moved
    // in are given the held security; the truncation's copy and each deleted key's export
    // (`<n>.key.json`) the holding folder's rule.
    let held = held_items(engine.holding_dir());
    let exports = held
        .iter()
        .filter(|p| p.to_string_lossy().ends_with(".key.json"))
        .count();
    assert_eq!(
        (held.len() - exports, exports),
        (3, world.keys.len()),
        "{held:?}"
    );
    let sys = Win32System::new();
    let held_security = as_windows_writes(HELD_SECURITY);
    let (moved, copies): (Vec<_>, Vec<_>) = held
        .iter()
        .map(|item| (item, sddl(&sys, item)))
        .partition(|(_, s)| *s == held_security);
    assert_eq!(moved.len(), 2, "{moved:?} {copies:?}");
    for (item, s) in moved.iter().chain(&copies) {
        let locked = sys.has_held_security(item, id_of(&sys, item)).unwrap();
        assert_eq!(locked, *s == held_security, "{}", item.display());
    }
    for (item, s) in &copies {
        let aces: Vec<&str> = s[s.find("D:").unwrap()..].split('(').skip(1).collect();
        // The owner's own line gives less than an owner has without it: reading the rule only.
        let admins_only = |a: &&str| {
            *a == "A;ID;RC;;;OW)"
                || (a.starts_with("A;ID;") && (a.ends_with(";;;BA)") || a.ends_with(";;;SY)")))
        };
        assert!(
            !aces.is_empty() && aces.iter().all(admins_only),
            "{}: {s}",
            item.display()
        );
    }
    let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(world.state(), before);
    // Made again and purged: nothing is left held.
    let preview = engine.preview("Again", world.changes());
    let report = engine
        .run(&preview, &mut |_: &mcl_changes::SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    let purged = engine
        .purge(
            BatchKind::Other,
            SystemTime::now() + Duration::from_secs(3600),
        )
        .expect("purge runs");
    assert!(purged.failed.is_empty(), "{:?}", purged.failed);
    assert_eq!(held_items(engine.holding_dir()), Vec::<PathBuf>::new());
}

/// A virtual disk of `fs` (`fat32`, `exfat`) attached at `letter`, made and taken away by
/// diskpart (no window: it runs without a console of its own).
struct Vhd {
    file: PathBuf,
    root: PathBuf,
}

impl Vhd {
    fn new(fs: &str, letter: char) -> Vhd {
        let file = PathBuf::from(format!(r"{}\MisterCleanerTest-{fs}.vhd", system_drive()));
        diskpart(&format!(
            "create vdisk file=\"{f}\" maximum=128 type=expandable\nselect vdisk file=\"{f}\"\n\
             attach vdisk\ncreate partition primary\nformat fs={fs} quick label=MCLTEST\n\
             assign letter={letter}\n",
            f = file.display()
        ));
        Vhd {
            file,
            root: PathBuf::from(format!(r"{letter}:\")),
        }
    }
}

impl Drop for Vhd {
    fn drop(&mut self) {
        diskpart(&format!(
            "select vdisk file=\"{f}\"\ndetach vdisk\n",
            f = self.file.display()
        ));
        let _ = std::fs::remove_file(&self.file);
    }
}

/// `script` run by diskpart, which must succeed.
fn diskpart(script: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let path = std::env::temp_dir().join(format!("mcl-diskpart-{}.txt", unique()));
    std::fs::write(&path, script).unwrap();
    let out = std::process::Command::new("diskpart")
        .arg("/s")
        .arg(&path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "diskpart: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
#[ignore = "test machines only: attaches virtual disks"]
fn vm_fat_exfat_and_network_paths_have_no_stable_id() {
    elevated();
    let sys = Win32System::new();
    for (fs, letter) in [("fat32", 'R'), ("exfat", 'S')] {
        let disk = Vhd::new(fs, letter);
        let f = disk.root.join("f.txt");
        std::fs::create_dir(disk.root.join("d")).unwrap();
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(sys.file_id(&f).unwrap(), None, "{fs}");
        assert_eq!(sys.file_id(&disk.root.join("d")).unwrap(), None, "{fs}");
        assert!(sys.path_info(&f).unwrap().is_some(), "{fs}");
        // No streams there: an empty list, not an error.
        let open = std::os::windows::io::OwnedHandle::from(std::fs::File::open(&f).unwrap());
        assert!(super::super::take::extra_streams(&open).unwrap().is_empty());
    }
    // The same file through a share of this machine.
    let drive = system_drive();
    let dir = PathBuf::from(format!(r"{drive}\MisterCleanerTest-{}", unique()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("n.txt"), b"x").unwrap();
    let local = id_of(&sys, &dir.join("n.txt"));
    let share = PathBuf::from(format!(
        r"\\localhost\{}$\{}\n.txt",
        &drive[..1],
        dir.file_name().unwrap().to_string_lossy()
    ));
    let through = sys.file_id(&share);
    let seen = sys.path_info(&share);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(seen.unwrap().is_some());
    assert_eq!(through.unwrap(), None, "{local:?}");
}

/// Windows' build number (`CurrentBuildNumber`).
fn build() -> u32 {
    let sys = Win32System::new();
    let v = sys
        .reg_value(
            &RegKey::new(
                RegRoot::LocalMachine,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            ),
            "CurrentBuildNumber",
        )
        .unwrap()
        .unwrap();
    let units: Vec<u16> = v
        .data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&units).parse().unwrap()
}

/// The description of the restore point System Restore lists as `sequence`, if it lists it.
fn listed_as(sequence: u64) -> Option<String> {
    let listed = restore_points();
    eprintln!("restore points: {listed:?}");
    listed
        .into_iter()
        .find(|(n, _)| u64::from(*n) == sequence)
        .map(|(_, text)| text)
}

/// This thread's log printed with the test's output while the guard lives: the times of the
/// restore point's steps, as the app logs them.
fn printed_log() -> tracing::subscriber::DefaultGuard {
    tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .finish(),
    )
}

/// The app's own program, run as the restore point helper: the test machines' run puts it beside
/// the test program and names it in `MCL_VM_APP`.
fn app_exe() -> PathBuf {
    PathBuf::from(std::env::var_os("MCL_VM_APP").expect("MCL_VM_APP: the app's program"))
}

/// A system whose restore points are asked of the app's program.
fn system() -> Win32System {
    Win32System::new().with_helper(app_exe())
}

/// A restore point nobody cancels.
fn point(description: &str) -> RestorePointResult {
    system().create_restore_point(description, &RunProgress::default())
}

/// Why it couldn't be made.
fn failed(got: RestorePointResult) -> mcl_changes::SysError {
    match got {
        Err(mcl_changes::NoRestorePoint::Failed(e)) => e,
        other => panic!("{other:?}"),
    }
}

/// The restore points System Restore lists.
fn restore_points() -> Vec<super::super::Point> {
    super::super::restore_points(&|| false).unwrap()
}

/// System Restore's daily limit (`SystemRestorePointCreationFrequency`, minutes; Windows 8 and
/// later) set for a test, put back as it was when dropped.
struct DailyLimit {
    sys: Win32System,
    old: Option<mcl_changes::RegValue>,
}

impl DailyLimit {
    const NAME: &str = "SystemRestorePointCreationFrequency";

    fn key() -> RegKey {
        RegKey::new(
            RegRoot::LocalMachine,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore",
        )
    }

    fn set(minutes: u32) -> DailyLimit {
        let sys = Win32System::new();
        let old = sys.reg_value(&Self::key(), Self::NAME).unwrap();
        let mut limit = DailyLimit { sys, old };
        limit.to(minutes);
        limit
    }

    fn to(&mut self, minutes: u32) {
        self.sys
            .reg_set_value(&Self::key(), Self::NAME, &value(4, &minutes.to_le_bytes()))
            .unwrap();
    }
}

impl Drop for DailyLimit {
    fn drop(&mut self) {
        let _ = match self.old.take() {
            Some(old) => self.sys.reg_set_value(&Self::key(), Self::NAME, &old),
            None => self.sys.reg_delete_value(&Self::key(), Self::NAME),
        };
    }
}

/// A batch run by the engine with a restore point asked for first; what it recorded of it. The
/// batch is undone after.
fn engine_restore_point() -> RestorePointRecord {
    let world = super::engine::World::new();
    world.fill();
    let mut probe = world.system();
    probe.sys.helper = Some(super::super::Program::Other(app_exe()));
    probe.points = true;
    let (mut engine, _) = Engine::open(probe, world.config()).expect("engine opens");
    let preview = engine.preview("Test", world.changes());
    let report = engine
        .run(&preview, &mut |_: &mcl_changes::SysError| true)
        .expect("batch runs");
    eprintln!("the engine's restore point: {:?}", report.restore_point);
    let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    report.restore_point.expect("a restore point record")
}

/// Keys a test made outside its own test key, removed when it ends, passed or failed.
struct KeysGone(Vec<RegKey>);

impl Drop for KeysGone {
    fn drop(&mut self) {
        let mut sys = Win32System::new();
        for key in &self.0 {
            let _ = sys.reg_delete_key(key);
        }
    }
}

#[test]
#[ignore = "test machines only: writes under the account's own CLSID key"]
fn vm_the_32_bit_view_is_asked_for_explicitly() {
    // This account's classes (HKU\<SID>_Classes) are the one part of its registry with a
    // 32-bit view of its own on 64-bit Windows (CLSID and a few other keys, redirected to
    // WOW6432Node): a value written in one view isn't in the other there. The account's live
    // COM registrations are there too, so only in a test machine.
    elevated();
    let mut sys = Win32System::new();
    let name = format!(r"{}_Classes\CLSID\MisterCleanerTest-{}", sid(), unique());
    let native = RegKey::new(RegRoot::Users, &name);
    let bits32 = native.clone().in_view(RegView::Bits32);
    let _gone = KeysGone(vec![bits32.clone(), native.clone()]);
    sys.reg_set_value(&bits32, "v", &value(4, &[3, 0, 0, 0]))
        .unwrap();
    let seen_native = sys.reg_value(&native, "v").unwrap();
    let in_32 = sys.reg_value(&bits32, "v").unwrap();
    sys.reg_delete_key(&bits32).unwrap();
    assert_eq!(in_32, Some(value(4, &[3, 0, 0, 0])));
    if cfg!(target_pointer_width = "64") || std::env::var_os("PROCESSOR_ARCHITEW6432").is_some() {
        assert_eq!(
            seen_native, None,
            "the 32-bit view's value showed in the native view"
        );
    }
    assert_eq!(sys.reg_key(&bits32).unwrap(), None);
}

#[test]
#[ignore = "test machines only: asks to remove a hive's own key (refused)"]
fn vm_a_hives_own_key_is_never_removed() {
    elevated();
    let mut sys = Win32System::new();
    for hive in [
        RegKey::new(RegRoot::CurrentUser, ""),
        RegKey::new(RegRoot::LocalMachine, ""),
    ] {
        assert_eq!(kind(sys.reg_delete_empty_key(&hive)), ErrorKind::Invalid);
        assert_eq!(kind(sys.reg_delete_key(&hive)), ErrorKind::Invalid);
    }
    assert!(
        sys.reg_key(&RegKey::new(RegRoot::CurrentUser, "Software"))
            .unwrap()
            .is_some()
    );
}

/// Whether System Restore is `state` (`on` or `off`) in this machine, as the run says
/// (`MCL_VM_SR`). A run that doesn't say fails: a restore point test never passes unrun.
fn system_restore_is(state: &str) -> bool {
    match std::env::var("MCL_VM_SR").as_deref() {
        Ok(v @ ("on" | "off")) => v == state,
        other => panic!(
            "MCL_VM_SR must say whether System Restore is on or off in this machine \
             (on|off), not {other:?}"
        ),
    }
}

#[test]
#[ignore = "test machines only, with System Restore off (MCL_VM_SR=off)"]
fn vm_restore_point_with_system_restore_off_is_disabled() {
    elevated();
    if !system_restore_is("off") {
        eprintln!("MCL_VM_SR isn't off: skipped (this test runs in the other phase)");
        return;
    }
    let e = failed(point("Mister Cleaner test"));
    eprintln!("restore point, System Restore off: {e}");
    assert_eq!(e.kind, ErrorKind::Disabled, "{e}");
}

#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_restore_points_are_reported_only_when_made() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    // No daily limit: each point asked for is made.
    let _limit = DailyLimit::set(0);
    let made = point("Mister Cleaner test").expect("a restore point");
    eprintln!("restore point made: {made:?}");
    assert_eq!(
        listed_as(made.sequence).as_deref(),
        Some("Mister Cleaner test")
    );
    // The engine's, recorded as made.
    match engine_restore_point() {
        RestorePointRecord::Made { point } => {
            assert!(point.sequence > made.sequence, "{point:?}");
            assert!(listed_as(point.sequence).is_some());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_a_restore_point_is_made_from_a_thread_in_multithreaded_com() {
    use mcl_sysinfo::os::WmiError;
    use std::sync::atomic::{AtomicBool, Ordering};
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _limit = DailyLimit::set(0);
    // The list read over and over meanwhile, for the log: how long a read takes on this
    // machine while the snapshot is made, and how many time out.
    let done = std::sync::Arc::new(AtomicBool::new(false));
    let reader = std::thread::spawn({
        let done = done.clone();
        move || {
            let (mut reads, mut timed_out, mut longest) = (0, 0, Duration::ZERO);
            while !done.load(Ordering::Relaxed) {
                let started = std::time::Instant::now();
                let got = super::super::restore_points(&|| false);
                longest = longest.max(started.elapsed());
                reads += 1;
                match got {
                    Ok(_) => {}
                    Err(WmiError::TimedOut) => timed_out += 1,
                    Err(e) => panic!("the list: {}", e.why()),
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            eprintln!("the list read {reads} times, {timed_out} timed out, longest {longest:?}");
        }
    });
    let started = std::time::Instant::now();
    let made = super::super::super::tests::on_multithreaded_com(|| {
        let _log = printed_log();
        point("Mister Cleaner test, multi-threaded")
    });
    eprintln!("restore point after {:?}: {made:?}", started.elapsed());
    done.store(true, Ordering::Relaxed);
    reader.join().expect("the list read meanwhile");
    assert_eq!(
        listed_as(made.expect("a restore point").sequence).as_deref(),
        Some("Mister Cleaner test, multi-threaded")
    );
}

#[test]
#[ignore = "test machines only, with System Restore on (MCL_VM_SR=on): makes restore points"]
fn vm_the_daily_limit_is_reported_as_skipped() {
    elevated();
    if !system_restore_is("on") {
        eprintln!("MCL_VM_SR isn't on: skipped (this test runs in the other phase)");
        return;
    }
    let _log = printed_log();
    let mut limit = DailyLimit::set(0);
    let first = point("Mister Cleaner test").expect("a restore point");
    // Windows' own limit: one a day (Windows 8 and later; Windows 7 has none).
    limit.to(24 * 60);
    let before = restore_points();
    let second = point("Mister Cleaner test, again");
    eprintln!("second restore point: {second:?}");
    if build() >= 9200 {
        let e = failed(second);
        assert_eq!(e.kind, ErrorKind::Other, "{e}");
        assert_eq!(e.detail, super::super::RESTORE_POINT_SKIPPED);
        assert_eq!(restore_points(), before);
        match engine_restore_point() {
            RestorePointRecord::Failed { error, continued } => {
                assert!(continued);
                assert!(error.contains("one a day"), "{error}");
            }
            other => panic!("{other:?}"),
        }
    } else {
        let second = second.expect("Windows 7 makes another");
        assert!(second.sequence > first.sequence);
        assert_eq!(
            listed_as(second.sequence).as_deref(),
            Some("Mister Cleaner test, again")
        );
    }
}
