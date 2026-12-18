//! What only the test machines may run: changes an administrator makes (HKLM, owners given back,
//! the real `%ProgramData%`, System32, restore points, disks of other file systems). Each test is
//! `#[ignore]`d and named `vm_*`. In a test machine, elevated, the whole module runs (its other
//! tests then run elevated too: held items get their real security, owners are given back):
//!
//! ```text
//! <test binary> win32::changes --include-ignored --test-threads=1   (MCL_VM_SR=off, then on)
//! ```
//!
//! first with System Restore off (`MCL_VM_SR=off`), then on (`MCL_VM_SR=on`); then the machine
//! is reverted to its clean checkpoint.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_changes::{
    Action, Change, Config, Engine, ErrorKind, HELD_SECURITY, NamedValue, Outcome, RegKey, RegRoot,
    RegTree, RegView, RestorePointRecord, System, UndoOptions,
};

use super::super::Win32System;
use super::{
    Probe, TestKey, id_of, kind, sample_folder, sample_tree, sddl, snapshot, sz, unique, value,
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

/// A key of this run under `HKLM\SOFTWARE\MisterCleanerTest`, in `view`.
fn hklm_key(view: RegView) -> RegKey {
    RegKey::new(
        RegRoot::LocalMachine,
        &format!(r"SOFTWARE\MisterCleanerTest\{}", unique()),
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
        sys.reg_import_key(&tree.child("owned"), &owned_tree())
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
        sys.reg_import_key(&tree, &before).unwrap();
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
    let _ = sys.reg_delete_empty_key(&RegKey::new(
        RegRoot::LocalMachine,
        r"SOFTWARE\MisterCleanerTest",
    ));
}

#[test]
#[ignore = "test machines only: makes the engine's folder in %ProgramData%"]
fn vm_the_engine_folder_in_program_data_is_made_for_administrators_only() {
    elevated();
    let top = super::super::program_data().unwrap();
    let dir = top.join("Mister Cleaner").join("changes");
    let mut sys = Win32System::new();
    sys.secure_dir(&dir).unwrap();
    for made in [top.join("Mister Cleaner"), dir.clone()] {
        let rule = sddl(&sys, &made);
        eprintln!("{}: {rule}", made.display());
        assert!(rule.starts_with("O:BA"), "{}: {rule}", made.display());
        let dacl = &rule[rule.find("D:").unwrap()..];
        assert!(
            dacl.starts_with("D:P") && dacl.ends_with("(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"),
            "{}: {rule}",
            made.display()
        );
    }
    // Held: not even an administrator renames it meanwhile.
    let moved = top.join("Mister Cleaner moved");
    assert!(std::fs::rename(top.join("Mister Cleaner"), &moved).is_err());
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
