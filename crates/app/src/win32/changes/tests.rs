//! [`Win32System`] on this computer, without administrator rights: everything here happens in a
//! test's own folder in the temporary folder and in a test's own key,
//! `HKCU\Software\MisterCleanerTest-<unique>`, both removed when the test ends. What needs an
//! administrator (HKLM, owners given back, System32, restore points) runs in the test machines
//! only: [`vm`].

use std::path::{Path, PathBuf};

use mcl_changes::{
    ErrorKind, FileId, HELD_SECURITY, KeyInfo, OnDisk, PackageId, PackageKind, RegKey, RegRoot,
    RegTree, RegValue, StartType, SysError, SysResult, System, Taken,
};

use windows_sys::Win32::System::Registry::KEY_READ;

use super::super::tests::{junction, scratch};
use super::{Parts, Rules, Win32System};

mod apps;
mod browser_files;
mod cancel;
mod engine;
mod helper;
mod start;
mod take;
mod vm;

// ---- Helpers ----

/// A name no other test run uses.
fn unique() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{:x}-{:x}-{}",
        nanos,
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

/// A test's own registry key, `HKCU\Software\MisterCleanerTest-<unique>` (not made yet), removed
/// with all it holds when the test ends (link keys as links, by the system under test's own
/// walk: `RegDeleteTreeW` would follow them). It has no parent that a test removes.
pub(in crate::win32) struct TestKey(pub(in crate::win32) RegKey);

impl TestKey {
    pub(in crate::win32) fn new() -> TestKey {
        TestKey(RegKey::new(
            RegRoot::CurrentUser,
            &format!(r"Software\MisterCleanerTest-{}", unique()),
        ))
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        let mut sys = Win32System::new();
        match sys.reg_delete_key(&self.0) {
            Ok(()) => {}
            Err(e) if e.kind == ErrorKind::NotFound => {}
            Err(e) => {
                let left = format!("the test left {} behind: {e}", self.0);
                if std::thread::panicking() {
                    eprintln!("{left}");
                } else {
                    panic!("{left}");
                }
            }
        }
    }
}

/// The key's own rule, set as it is.
fn give_rule(key: &RegKey, rule: &str) {
    use windows_sys::Win32::Storage::FileSystem::{WRITE_DAC, WRITE_OWNER};
    let h = super::open_key(key, WRITE_DAC | WRITE_OWNER).unwrap();
    super::set_key_sddl(&h.expect("the key"), rule).unwrap();
}

/// What the account may remove below a key in which it may make nothing comes back all the same: only the
/// key that a new one goes in is asked for that right.
#[test]
fn what_is_below_a_key_that_takes_no_new_ones_comes_back() {
    use mcl_changes::{Change, Engine, UndoOptions};
    let w = engine::World::new();
    let mut sys = Win32System::new();
    let above = w.key.child("above");
    let below = above.child("below");
    for key in [
        below.clone(),
        below.child("X"),
        below.child("X").child("sub"),
    ] {
        sys.reg_set_value(&key, "v", &value(4, &[1, 0, 0, 0]))
            .unwrap();
    }
    let me = sid();
    give_rule(
        &above,
        &format!("O:{me}G:{me}D:P(D;;0x4;;;{me})(A;CI;KA;;;{me})"),
    );
    let before = sys.reg_export_key(&above).unwrap();
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let changes = vec![
        Change::DeleteKey {
            key: below.child("X"),
        },
        Change::DeleteValue {
            key: below.clone(),
            name: "v".to_owned(),
        },
    ];
    let preview = engine.preview("Test", changes);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(sys.reg_export_key(&above).unwrap(), before);
}

/// A subkey that another program makes while the key is being put back is its own: nothing in it is
/// written over, and the undo doesn't call itself done.
#[test]
fn a_subkey_made_while_its_key_comes_back_isnt_written_over() {
    use mcl_changes::{Change, Engine, UndoOptions};
    let w = engine::World::new();
    let mut sys = Win32System::new();
    let key = w.key.child("tree");
    let sub = key.child("sub");
    sys.reg_set_value(&sub, "v", &value(4, &[1, 0, 0, 0]))
        .unwrap();
    let before = sys.reg_export_key(&key).unwrap();
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.done, vec![1], "{report:?}");
    let theirs = sub.clone();
    super::KEY_COMES.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |_| {
            Win32System::new()
                .reg_set_value(&theirs, "v", &value(4, &[9, 0, 0, 0]))
                .unwrap();
        }));
    });
    let undo = engine.undo_batch(1, UndoOptions::default());
    super::KEY_COMES.with(|hook| hook.borrow_mut().take());
    assert_eq!(undo.failed.len(), 1, "{undo:?}");
    assert_eq!(
        sys.reg_value(&sub, "v").unwrap(),
        Some(value(4, &[9, 0, 0, 0]))
    );
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(sys.reg_export_key(&key).unwrap(), before);
}

/// A key whose own rule wouldn't let a second try go on after a cut undo isn't removed at all.
#[test]
fn a_key_whose_cut_undo_couldnt_go_on_is_left() {
    use mcl_changes::{Change, Engine};
    let w = engine::World::new();
    let mut sys = Win32System::new();
    let me = sid();
    let key = w.key.child("tight");
    for name in ["a", "b"] {
        sys.reg_set_value(&key, name, &value(4, &[1, 0, 0, 0]))
            .unwrap();
    }
    give_rule(&key, &format!("O:{me}G:{me}D:P(A;CI;KRSD;;;{me})"));
    let before = sys.reg_export_key(&key).unwrap().expect("exported");
    // What a cut import leaves of it, and the try after it.
    let mut half = before.clone();
    half.values.truncate(1);
    let copy = w.key.child("copy");
    // Under this rule even the first try can't end: the key is made, its rule not set exactly.
    let _ = sys.reg_import_key(&copy, &half, true);
    assert!(sys.reg_key(&copy).unwrap().is_some());
    assert!(sys.reg_import_key(&copy, &before, false).is_err());
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let preview = engine.preview("Test", vec![Change::DeleteKey { key: key.clone() }]);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert!(report.done.is_empty(), "{report:?}");
    assert_eq!(report.skipped.len(), 1, "{report:?}");
    assert_eq!(sys.reg_export_key(&key).unwrap(), Some(before));
}

/// Whether a key could be made again is said as Windows then answers it: with another owner, and with
/// permissions under which its subkeys couldn't be made.
#[test]
fn what_is_said_of_a_key_is_what_windows_does() {
    let own = TestKey::new();
    let mut sys = Win32System::new();
    let me = sid();
    let all = format!("(A;CI;KA;;;{me})");
    let rules = [
        ("mine", format!("O:{me}G:{me}D:P{all}")),
        ("another's group", format!("O:{me}G:SYD:P{all}")),
        ("the Administrators'", format!("O:BAG:{me}D:P{all}")),
        ("the system's", format!("O:SYG:{me}D:P{all}")),
        (
            "only read and removed",
            format!("O:{me}G:{me}D:P(A;CI;KRSD;;;{me})"),
        ),
        ("no subkeys", format!("O:{me}G:{me}D:P(D;;0x4;;;{me}){all}")),
    ];
    let part = |name: &str, rule: &str, subkeys: Vec<RegTree>| RegTree {
        name: name.to_owned(),
        values: Vec::new(),
        subkeys,
        security: Some(rule.to_owned()),
        class: None,
        volatile: false,
    };
    sys.reg_set_value(&own.0, "v", &value(4, &[0; 4])).unwrap();
    let mut answers = Vec::new();
    for (i, (what, rule)) in rules.iter().enumerate() {
        let trees = [
            part("k", rule, Vec::new()),
            part("k", rule, vec![part("sub", &rules[0].1, Vec::new())]),
            part("k", &rules[0].1, vec![part("sub", rule, Vec::new())]),
        ];
        for (n, tree) in trees.iter().enumerate() {
            let key = own.0.child(&format!("k{i}-{n}"));
            let said = sys.reg_can_make(&key, tree).unwrap();
            let done = sys.reg_import_key(&key, tree, true);
            // Said of less than Windows allows once: a try after a cut one opens the keys again.
            assert!(!said || done.is_ok(), "{what}, tree {n}: {done:?}");
            let again = sys.reg_import_key(&key, tree, false);
            assert_eq!(
                said,
                done.is_ok() && again.is_ok(),
                "{what}, tree {n}: {again:?}"
            );
            answers.push(said);
        }
    }
    assert_eq!(answers[..6], [true; 6]);
    if super::super::is_elevated() == Some(false) {
        assert_eq!(answers[6..12], [false; 6]);
    }
    assert_eq!(answers[12..], [false; 6]);
    // Below a key that lets this program make none in it, in one that does.
    let below = own.0.child("above").child("below");
    sys.reg_set_value(&below, "v", &value(4, &[0; 4])).unwrap();
    give_rule(&own.0.child("above"), &rules[5].1);
    for tree in [
        part("k", &rules[0].1, Vec::new()),
        part("k", &rules[2].1, Vec::new()),
    ] {
        let key = below.child("k");
        let said = sys.reg_can_make(&key, &tree).unwrap();
        let done = sys.reg_import_key(&key, &tree, true);
        assert_eq!(said, done.is_ok(), "{done:?}");
        if tree.security.as_ref() == Some(&rules[0].1) {
            assert!(said);
            sys.reg_delete_key(&key).unwrap();
        }
    }
    // In a key that lets this program make none, whatever the new one's own rule.
    let inside = own.0.child("above").child("k");
    let tree = part("k", &rules[0].1, Vec::new());
    assert!(!sys.reg_can_make(&inside, &tree).unwrap());
    assert!(sys.reg_import_key(&inside, &tree, true).is_err());
}

/// One test's cleaning up never takes away what another one is using: keys made and removed by
/// several tests at once (a shared parent that the last one removes fails here with 1018, "marked
/// for deletion", when another test is just making its key in it).
#[test]
fn test_keys_made_and_removed_at_once_dont_disturb_each_other() {
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                for _ in 0..200 {
                    let key = TestKey::new();
                    Win32System::new()
                        .reg_set_value(&key.0, "v", &value(4, &[1, 0, 0, 0]))
                        .unwrap();
                }
            });
        }
    });
}

/// What is directly in a key is read up to a limit, and what was left out is said.
#[test]
fn a_keys_list_ends_at_the_limit_and_says_so() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    for n in ["a", "b", "c"] {
        sys.reg_set_value(&key.0, n, &value(4, &[1, 0, 0, 0]))
            .unwrap();
        sys.reg_set_value(&key.0.child(n), "v", &value(4, &[1, 0, 0, 0]))
            .unwrap();
    }
    let h = super::open_key(&key.0, KEY_READ).unwrap().unwrap();
    for (most, count, cut) in [(0, 0, true), (2, 2, true), (3, 3, false), (9, 3, false)] {
        let values = super::values_up_to(&h, most).unwrap();
        assert_eq!((values.items.len(), values.cut), (count, cut), "{most}");
        let keys = super::keys_up_to(&h, most).unwrap();
        assert_eq!((keys.items.len(), keys.cut), (count, cut), "{most}");
        assert_eq!((values.odd, keys.odd), (0, 0));
    }
}

/// A value of `kind` holding `data`.
fn value(kind: u32, data: &[u8]) -> RegValue {
    RegValue {
        kind,
        data: data.to_vec(),
    }
}

/// Text as `REG_SZ` data: UTF-16, its NUL included.
fn sz(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// The identity of what is at `path` (it must be there).
fn id_of(sys: &Win32System, path: &Path) -> FileId {
    sys.file_id(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .unwrap_or_else(|| panic!("{} has no identity", path.display()))
}

/// The error kind of a result that must have failed.
fn kind<T: std::fmt::Debug>(r: SysResult<T>) -> ErrorKind {
    match r {
        Ok(v) => panic!("succeeded: {v:?}"),
        Err(e) => e.kind,
    }
}

/// This account's SID.
fn sid() -> String {
    super::super::user_sid().expect("this account's SID")
}

/// The rules a test's engine folder is judged by: `top` stands for `%ProgramData%`, this account
/// is trusted (the tests don't run elevated here), new folders get full control for it, the
/// system and the Administrators.
pub(in crate::win32) fn rules(top: &Path) -> Rules {
    let sid = sid();
    Rules {
        top: Some(top.to_owned()),
        trusted: vec![sid.clone()],
        make: format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"),
    }
}

/// `sddl` given to `path` as Windows passes rules on (tests: an entry's own rule).
fn set_rule(path: &Path, sddl: &str) {
    super::super::set_rule(path, sddl).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// A file or folder's security descriptor as SDDL, read as the system under test reads it.
fn sddl(sys: &Win32System, path: &Path) -> String {
    sys.file_security(path, id_of(sys, path))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `sddl` as Windows writes it back: well-known accounts by their short names (`O:BA`, `;;;SY)`),
/// this account too where it has one (`LA` for the built-in Administrator).
fn as_windows_writes(sddl: &str) -> String {
    let sd = super::super::Descriptor::of(sddl).expect("valid SDDL");
    // SAFETY: the descriptor just made, alive for the call.
    unsafe { super::sddl_of(sd.0) }.expect("written as text")
}

/// A file or folder as [`snapshot`] records it: its path below the folder, content,
/// attributes, write time and security descriptor.
type Entry = (PathBuf, Vec<u8>, u32, u64, String);

/// Every file and folder under `dir` (itself included) with what a change must keep: its path
/// below `dir`, content, attributes, write time and security descriptor. Links are listed as
/// links, never entered.
fn snapshot(sys: &Win32System, dir: &Path) -> Vec<Entry> {
    use std::os::windows::fs::MetadataExt;
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(p) = todo.pop() {
        let meta = std::fs::symlink_metadata(&p).unwrap();
        let link = meta.file_attributes() & 0x400 != 0;
        let content = if meta.is_file() && !link {
            std::fs::read(&p).unwrap()
        } else {
            Vec::new()
        };
        if meta.is_dir() && !link {
            for e in std::fs::read_dir(&p).unwrap() {
                todo.push(e.unwrap().path());
            }
        }
        out.push((
            p.strip_prefix(dir).unwrap().to_owned(),
            content,
            meta.file_attributes(),
            meta.last_write_time(),
            sddl(sys, &p),
        ));
    }
    out.sort();
    out
}

// ---- Paths ----

#[test]
fn parts_refuse_what_isnt_one_files_full_path() {
    for bad in [
        r"relative\path",
        r"\no\drive",
        r"C:\a\..\b",
        r"C:\file.txt:stream",
        r"C:\file.txt::$DATA",
        r"\\.\PhysicalDrive0",
        "C:\\a\0b",
    ] {
        let e = Parts::of(Path::new(bad)).expect_err(bad);
        assert_eq!(e.kind, ErrorKind::Invalid, "{bad}: {e}");
    }
    // A name with an unpaired surrogate: not Unicode, never written back.
    use std::os::windows::ffi::OsStringExt;
    let unpaired = std::ffi::OsString::from_wide(&[0x43, 0x3A, 0x5C, 0x61, 0xD800]);
    let e = Parts::of(Path::new(&unpaired)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Invalid, "{e}");
}

#[test]
fn parts_read_a_path_as_windows_does() {
    let p = Parts::of(Path::new(r"c:/Data\Profile\notes. . \x.txt")).unwrap();
    assert_eq!(p.root, PathBuf::from(r"C:\"));
    assert_eq!(p.names, ["Data", "Profile", "notes", "x.txt"]);
    assert_eq!(
        p.verbatim(),
        PathBuf::from(r"\\?\C:\Data\Profile\notes\x.txt")
    );
    // A `\\?\` path is taken as written: its trailing dot stays.
    let v = Parts::of(Path::new(r"\\?\C:\Profile\odd.")).unwrap();
    assert_eq!(v.names, ["Profile", "odd."]);
    // A `.` in the middle is this folder, as Windows reads it.
    let dot = Parts::of(Path::new(r"C:\a\.\b")).unwrap();
    assert_eq!(dot.names, ["a", "b"]);
    let unc = Parts::of(Path::new(r"\\server\share\dir\f")).unwrap();
    assert_eq!(unc.root, PathBuf::from(r"\\server\share\"));
    assert_eq!(unc.verbatim(), PathBuf::from(r"\\?\UNC\server\share\dir\f"));
}

// ---- Registry ----

#[test]
fn values_of_every_type_come_back_byte_for_byte() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let values = [
        ("sz", value(1, &sz("text"))),
        ("sz without its NUL", value(1, &[b'a', 0, b'b', 0])),
        ("sz of odd length", value(1, &[b'a', 0, b'b'])),
        ("expand", value(2, &sz(r"%SystemRoot%\x"))),
        ("binary", value(3, &[0, 1, 2, 255])),
        ("dword", value(4, &7u32.to_le_bytes())),
        ("dword big endian", value(5, &7u32.to_be_bytes())),
        ("multi", value(7, &[sz("a"), sz("b"), vec![0, 0]].concat())),
        ("qword", value(11, &u64::MAX.to_le_bytes())),
        ("none", value(0, &[9, 9])),
        ("empty binary", value(3, &[])),
        ("", value(1, &sz("the default value"))),
        ("unknown type", value(0x1234, &[1, 2, 3])),
    ];
    for (name, v) in &values {
        sys.reg_set_value(&key.0, name, v).unwrap();
    }
    for (name, v) in &values {
        assert_eq!(
            sys.reg_value(&key.0, name).unwrap().as_ref(),
            Some(v),
            "{name}"
        );
    }
    assert_eq!(sys.reg_value(&key.0, "missing").unwrap(), None);
    assert_eq!(sys.reg_value(&key.0.child("missing"), "x").unwrap(), None);
    assert_eq!(
        sys.reg_key(&key.0).unwrap(),
        Some(KeyInfo {
            values: values.len(),
            subkeys: 0
        })
    );
    assert_eq!(sys.reg_key(&key.0.child("missing")).unwrap(), None);
}

#[test]
fn values_and_empty_keys_are_removed_as_the_contract_says() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let deep = key.0.child("a").child("b");
    // Keys above a value are made with it.
    sys.reg_set_value(&deep, "v", &value(4, &[1, 0, 0, 0]))
        .unwrap();
    assert_eq!(
        kind(sys.reg_delete_value(&deep, "missing")),
        ErrorKind::NotFound
    );
    assert_eq!(
        kind(sys.reg_delete_value(&key.0.child("missing"), "v")),
        ErrorKind::NotFound
    );
    // Not empty: a value, then a subkey, keep it.
    assert_eq!(
        kind(sys.reg_delete_empty_key(&deep)),
        ErrorKind::AlreadyExists
    );
    sys.reg_delete_value(&deep, "v").unwrap();
    assert_eq!(sys.reg_value(&deep, "v").unwrap(), None);
    let a = key.0.child("a");
    assert_eq!(kind(sys.reg_delete_empty_key(&a)), ErrorKind::AlreadyExists);
    sys.reg_delete_empty_key(&deep).unwrap();
    assert_eq!(sys.reg_key(&deep).unwrap(), None);
    sys.reg_delete_empty_key(&a).unwrap();
    assert_eq!(kind(sys.reg_delete_empty_key(&a)), ErrorKind::NotFound);
    // A hive's own key is never one to remove: `vm_a_hives_own_key_is_never_removed` (asked
    // only in a test machine).
}

#[test]
fn hkcr_and_hkcc_are_refused_as_views_of_other_keys() {
    let sys = Win32System::new();
    for root in [RegRoot::ClassesRoot, RegRoot::CurrentConfig] {
        let e = sys.reg_value(&RegKey::new(root, "x"), "v").unwrap_err();
        assert_eq!(e.kind, ErrorKind::Invalid, "{root:?}");
    }
}

/// A tree with what an export must keep: values of several types, subkeys, a class, a volatile
/// subkey, a subkey with a rule of its own.
fn sample_tree(sys: &mut Win32System, key: &RegKey) {
    let sid = sid();
    let tree = RegTree {
        name: "made".to_owned(),
        values: vec![mcl_changes::NamedValue {
            name: "top".to_owned(),
            value: value(3, &[1, 2, 3]),
        }],
        subkeys: vec![
            RegTree {
                name: "Classy".to_owned(),
                values: vec![mcl_changes::NamedValue {
                    name: "".to_owned(),
                    value: value(1, &sz("default")),
                }],
                subkeys: Vec::new(),
                security: None,
                class: Some("SomeClass".to_owned()),
                volatile: false,
            },
            RegTree {
                name: "Ruled".to_owned(),
                values: Vec::new(),
                subkeys: vec![RegTree {
                    name: "Inside".to_owned(),
                    values: vec![mcl_changes::NamedValue {
                        name: "q".to_owned(),
                        value: value(11, &5u64.to_le_bytes()),
                    }],
                    subkeys: Vec::new(),
                    security: None,
                    class: None,
                    volatile: false,
                }],
                security: Some(format!("O:{sid}G:{sid}D:P(A;CI;KA;;;{sid})(A;CI;KR;;;SY)")),
                class: None,
                volatile: false,
            },
            RegTree {
                name: "Inherited".to_owned(),
                values: Vec::new(),
                subkeys: Vec::new(),
                security: Some(format!(
                    "O:{sid}G:{sid}D:AI(A;CIID;KA;;;{sid})(A;CIID;KR;;;SY)"
                )),
                class: None,
                volatile: false,
            },
            RegTree {
                name: "Volatile".to_owned(),
                values: vec![mcl_changes::NamedValue {
                    name: "m".to_owned(),
                    value: value(7, &[sz("x"), vec![0, 0]].concat()),
                }],
                subkeys: Vec::new(),
                security: None,
                class: None,
                volatile: true,
            },
        ],
        security: None,
        class: None,
        volatile: false,
    };
    sys.reg_import_key(key, &tree, false).unwrap();
}

#[test]
fn a_key_exported_removed_and_imported_comes_back_exactly() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let made = key.0.child("made");
    sample_tree(&mut sys, &made);
    let before = sys.reg_export_key(&made).unwrap().expect("exported");
    assert_eq!(before.name, "made");
    assert_eq!(before.subkeys.len(), 4);
    let classy = &before.subkeys[0];
    assert_eq!(classy.class.as_deref(), Some("SomeClass"));
    assert!(before.subkeys[3].volatile);
    assert!(before.subkeys.iter().all(|s| s.security.is_some()));
    let inherited = before.subkeys[1].security.as_deref().unwrap();
    assert!(inherited.contains("D:AI("), "{inherited}");
    let ruled = before.subkeys[2].security.as_deref().unwrap();
    assert!(ruled.contains("D:P"), "{ruled}");
    sys.reg_delete_key(&made).unwrap();
    assert_eq!(sys.reg_key(&made).unwrap(), None);
    assert_eq!(sys.reg_export_key(&made).unwrap(), None);
    sys.reg_import_key(&made, &before, false).unwrap();
    let after = sys.reg_export_key(&made).unwrap().expect("imported");
    assert_eq!(after, before);
}

/// Values without data, of any type and the default one too: their key is read whole with what is
/// beside them, and each comes back empty and of its type.
#[test]
fn a_key_with_empty_values_comes_back_exactly() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let made = key.0.child("made");
    let inside = made.child("inside");
    let kinds = [0, 1, 2, 3, 4, 7, 11, 0x1234];
    let mut values: Vec<(String, RegValue)> = kinds
        .map(|kind| (format!("empty {kind}"), value(kind, &[])))
        .to_vec();
    values.push(("full".to_owned(), value(1, &sz("text"))));
    // The default value has no name: here it is empty, in the key inside it isn't.
    let with = |default| [values.clone(), vec![(String::new(), default)]].concat();
    let wanted = [
        (&made, with(value(1, &[]))),
        (&inside, with(value(1, &sz("default")))),
    ];
    for (key, values) in &wanted {
        for (name, v) in values {
            sys.reg_set_value(key, name, v).unwrap();
        }
    }
    let of = |tree: &RegTree| {
        let values = tree.values.iter();
        let mut all: Vec<_> = values.map(|v| (v.name.clone(), v.value.clone())).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let sorted = |mut all: Vec<(String, RegValue)>| {
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    let before = sys.reg_export_key(&made).unwrap().expect("exported");
    assert_eq!(of(&before), sorted(wanted[0].1.clone()));
    assert_eq!(of(&before.subkeys[0]), sorted(wanted[1].1.clone()));
    sys.reg_delete_key(&made).unwrap();
    sys.reg_import_key(&made, &before, false).unwrap();
    let after = sys.reg_export_key(&made).unwrap().expect("imported");
    assert_eq!(after, before);
    for (key, values) in &wanted {
        for (name, v) in values {
            let read = sys.reg_value(key, name).unwrap();
            assert_eq!(read.as_ref(), Some(v), "{name}");
        }
    }
}

#[test]
fn an_import_leaves_what_isnt_in_the_tree() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let made = key.0.child("made");
    sample_tree(&mut sys, &made);
    let tree = sys.reg_export_key(&made).unwrap().unwrap();
    sys.reg_set_value(&made, "extra", &value(4, &[0; 4]))
        .unwrap();
    sys.reg_set_value(&made, "top", &value(4, &[1; 4])).unwrap();
    sys.reg_import_key(&made, &tree, false).unwrap();
    assert_eq!(
        sys.reg_value(&made, "extra").unwrap(),
        Some(value(4, &[0; 4]))
    );
    assert_eq!(
        sys.reg_value(&made, "top").unwrap(),
        Some(value(3, &[1, 2, 3]))
    );
}

/// A retried import (the first one stopped partway) finds keys of the tree already there with the
/// security Windows gave them: each is given the tree's own, exactly.
#[test]
fn keys_an_earlier_import_left_get_the_trees_security() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let sid = sid();
    let own = |n: &str| format!("O:{sid}G:{sid}D:P(A;CI;KA;;;{sid})(A;CI;KR;;;SY)(A;;KR;;;{n})");
    let tree = RegTree {
        name: "left".to_owned(),
        values: Vec::new(),
        subkeys: vec![RegTree {
            name: "sub".to_owned(),
            values: Vec::new(),
            subkeys: Vec::new(),
            security: Some(own("BU")),
            class: None,
            volatile: false,
        }],
        security: Some(own("WD")),
        class: None,
        volatile: false,
    };
    let left = key.0.child("left");
    // What the first try left: both keys, with the security they inherit here.
    sys.reg_set_value(&left.child("sub"), "x", &value(4, &[0; 4]))
        .unwrap();
    sys.reg_import_key(&left, &tree, false).unwrap();
    let got = sys.reg_export_key(&left).unwrap().unwrap();
    assert_eq!(got.security, Some(as_windows_writes(&own("WD"))));
    assert_eq!(got.subkeys[0].security, Some(as_windows_writes(&own("BU"))));
    // One that has to be new isn't written into.
    let other = RegTree {
        values: Vec::new(),
        ..tree.clone()
    };
    let there = sys.reg_import_key(&left, &other, true);
    assert_eq!(kind(there), ErrorKind::AlreadyExists);
    assert_eq!(sys.reg_export_key(&left).unwrap().unwrap(), got);
    // Imported again: nothing differs, nothing is set.
    sys.reg_import_key(&left, &tree, false).unwrap();
    assert_eq!(sys.reg_export_key(&left).unwrap().unwrap(), got);
}

/// A link key at `link` (made with `REG_OPTION_CREATE_LINK`) to `target`, both in this account's
/// hive. Windows may refuse it to a standard account: then `None`, and the test says so (the
/// test machines repeat it in HKLM, elevated).
fn link_key(link: &RegKey, target: &RegKey) -> Option<()> {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_ALL_ACCESS, KEY_CREATE_LINK, REG_LINK, REG_OPTION_CREATE_LINK,
        RegCloseKey, RegCreateKeyExW, RegSetValueExW,
    };
    let path: Vec<u16> = link.path.encode_utf16().chain(Some(0)).collect();
    let mut h = std::ptr::null_mut();
    // SAFETY: a predefined key and a NUL-terminated path; `h` receives a key, closed below.
    let r = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_CREATE_LINK,
            KEY_ALL_ACCESS | KEY_CREATE_LINK,
            std::ptr::null(),
            &mut h,
            std::ptr::null_mut(),
        )
    };
    if r != 0 {
        eprintln!("no link key: Windows said {r}");
        return None;
    }
    let to = format!(r"\REGISTRY\USER\{}\{}", sid(), target.path);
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
    Some(())
}

#[test]
fn link_keys_are_found_refused_and_removed_as_links() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let target = key.0.child("target");
    sys.reg_set_value(&target.child("deep"), "kept", &value(4, &[1, 0, 0, 0]))
        .unwrap();
    let link = key.0.child("link");
    if link_key(&link, &target).is_none() {
        return;
    }
    // Found on the way, the key itself included; a missing part ends the walk.
    assert!(sys.reg_link_on_path(&link).unwrap());
    assert!(sys.reg_link_on_path(&link.child("deep")).unwrap());
    assert!(!sys.reg_link_on_path(&target.child("deep")).unwrap());
    assert!(
        !sys.reg_link_on_path(&key.0.child("missing").child("x"))
            .unwrap()
    );
    // Nothing is read or written through it.
    let through = link.child("deep");
    assert_eq!(kind(sys.reg_value(&through, "kept")), ErrorKind::Changed);
    assert_eq!(
        kind(sys.reg_set_value(&through, "new", &value(4, &[0; 4]))),
        ErrorKind::Changed
    );
    assert_eq!(
        kind(sys.reg_delete_value(&through, "kept")),
        ErrorKind::Changed
    );
    assert_eq!(kind(sys.reg_delete_key(&through)), ErrorKind::Changed);
    assert_eq!(kind(sys.reg_export_key(&through)), ErrorKind::Changed);
    // A key holding a link isn't exported (it couldn't come back exactly).
    assert_eq!(kind(sys.reg_export_key(&key.0)), ErrorKind::AccessDenied);
    // Removing the key that holds it removes the link, never what it leads to.
    let holder = key.0.child("holder");
    let inner = holder.child("link");
    sys.reg_set_value(&holder, "v", &value(4, &[0; 4])).unwrap();
    if link_key(&inner, &target).is_none() {
        return;
    }
    sys.reg_delete_key(&holder).unwrap();
    assert_eq!(sys.reg_key(&holder).unwrap(), None);
    assert_eq!(
        sys.reg_value(&target.child("deep"), "kept").unwrap(),
        Some(value(4, &[1, 0, 0, 0]))
    );
}

#[test]
fn the_accounts_software_classes_is_a_link_key_and_refused() {
    // HKCU\Software\Classes is Windows' own link to HKU\<SID>_Classes: the engine names the
    // real key, and the system refuses the link.
    let sys = Win32System::new();
    let classes = RegKey::new(RegRoot::CurrentUser, r"Software\Classes");
    assert!(sys.reg_link_on_path(&classes.child(".txt")).unwrap());
    assert_eq!(kind(sys.reg_value(&classes, "")), ErrorKind::Changed);
}

// ---- Files: identity and links ----

#[test]
fn file_ids_name_one_file_whatever_its_spelling() {
    let s = scratch();
    let sys = Win32System::new();
    let f = s.path().join("file.txt");
    std::fs::write(&f, b"x").unwrap();
    let id = id_of(&sys, &f);
    assert_eq!(id.links, 1);
    // A trailing dot or space, `\\?\`, another case: the same file.
    let spelled = PathBuf::from(format!("{}.", f.display()));
    assert_eq!(id_of(&sys, &spelled), id);
    let upper = PathBuf::from(f.to_string_lossy().to_uppercase());
    assert_eq!(id_of(&sys, &upper), id);
    // A hard link: the same id, two links, seen from both names.
    let second = s.path().join("second.txt");
    std::fs::hard_link(&f, &second).unwrap();
    let both = id_of(&sys, &second);
    assert_eq!((both.volume, both.id, both.links), (id.volume, id.id, 2));
    // A stream's spelling is never the file.
    let stream = PathBuf::from(format!("{}:s", f.display()));
    assert_eq!(kind(sys.file_id(&stream)), ErrorKind::Invalid);
    assert_eq!(sys.file_id(&s.path().join("missing")).unwrap(), None);
    assert_eq!(
        sys.file_id(&s.path().join("missing").join("x")).unwrap(),
        None
    );
    // A folder has an id too.
    let dir = id_of(&sys, s.path());
    assert_ne!(dir.id, id.id);
}

#[test]
fn a_short_name_gives_the_same_id() {
    let s = scratch();
    let sys = Win32System::new();
    let f = s.path().join("a rather long file name.text");
    std::fs::write(&f, b"x").unwrap();
    let short = super::super::tests::short_path(&f);
    if short == f {
        eprintln!("this volume makes no short names: nothing to compare");
        return;
    }
    assert_eq!(id_of(&sys, &short), id_of(&sys, &f));
    assert_eq!(
        sys.canonical_path(&short).unwrap(),
        sys.canonical_path(&f).unwrap()
    );
}

#[test]
fn links_on_a_path_are_found_and_resolved() {
    let s = scratch();
    let sys = Win32System::new();
    let real = s.path().join("real");
    std::fs::create_dir_all(real.join("in")).unwrap();
    std::fs::write(real.join("in").join("f"), b"x").unwrap();
    let j = s.path().join("j");
    junction(&j, &real);
    assert_eq!(
        sys.link_on_path(&j.join("in").join("f")).unwrap(),
        Some(j.clone())
    );
    assert_eq!(sys.link_on_path(&j).unwrap(), Some(j.clone()));
    assert_eq!(sys.link_on_path(&real.join("in").join("f")).unwrap(), None);
    assert_eq!(
        sys.link_on_path(&s.path().join("missing").join("x"))
            .unwrap(),
        None
    );
    // Its canonical path follows it, a link at the path itself too; a missing path is NotFound.
    assert_eq!(
        sys.canonical_path(&j).unwrap(),
        sys.canonical_path(&real).unwrap()
    );
    assert_eq!(
        sys.canonical_path(&j.join("in"))
            .unwrap()
            .to_string_lossy()
            .to_lowercase(),
        sys.canonical_path(&real.join("in"))
            .unwrap()
            .to_string_lossy()
            .to_lowercase()
    );
    assert!(
        !sys.canonical_path(&real)
            .unwrap()
            .to_string_lossy()
            .starts_with(r"\\?\")
    );
    assert_eq!(
        kind(sys.canonical_path(&s.path().join("missing"))),
        ErrorKind::NotFound
    );
    // path_info doesn't follow the link at the path itself.
    let info = sys.path_info(&j).unwrap().unwrap();
    assert!(info.dir);
    assert_eq!(sys.path_info(&s.path().join("missing")).unwrap(), None);
    let file = sys.path_info(&real.join("in").join("f")).unwrap().unwrap();
    assert_eq!((file.dir, file.size), (false, 1));
    assert!(file.modified > 0);
}

#[test]
fn an_empty_folder_is_told_on_its_checked_handle() {
    let s = scratch();
    let sys = Win32System::new();
    let d = s.path().join("d");
    std::fs::create_dir(&d).unwrap();
    let id = id_of(&sys, &d);
    assert!(sys.folder_is_empty(&d, id).unwrap());
    std::fs::write(d.join(".hidden"), b"").unwrap();
    assert!(!sys.folder_is_empty(&d, id).unwrap());
    let f = d.join(".hidden");
    assert_eq!(
        kind(sys.folder_is_empty(&f, id_of(&sys, &f))),
        ErrorKind::Invalid
    );
    assert_eq!(
        kind(sys.folder_is_empty(&s.path().join("missing"), id)),
        ErrorKind::NotFound
    );
    // Another folder at the path now: Changed.
    std::fs::remove_file(&f).unwrap();
    std::fs::remove_dir(&d).unwrap();
    std::fs::create_dir(&d).unwrap();
    assert_eq!(kind(sys.folder_is_empty(&d, id)), ErrorKind::Changed);
}

// ---- Files: security ----

#[test]
fn an_items_security_is_set_on_it_alone_and_comes_back_exactly() {
    let s = scratch();
    let mut sys = Win32System::new();
    let d = s.path().join("d");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub").join("f"), b"x").unwrap();
    let before = snapshot(&sys, s.path());
    let id = id_of(&sys, &d);
    let own = sddl(&sys, &d);
    let sid = sid();
    let group = own
        .split("G:")
        .nth(1)
        .and_then(|g| g.split("D:").next())
        .unwrap()
        .to_owned();
    let held = format!("O:{sid}G:{group}D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)");
    sys.set_file_security(&d, id, &held).unwrap();
    assert_eq!(sddl(&sys, &d), as_windows_writes(&held));
    // Nothing passed on to what it holds.
    let inside = |snap: &[Entry]| {
        snap.iter()
            .filter(|e| e.0.starts_with("d") && e.0 != Path::new("d"))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(inside(&snapshot(&sys, s.path())), inside(&before));
    sys.set_file_security(&d, id, &own).unwrap();
    assert_eq!(snapshot(&sys, s.path()), before);
    // Another item at the path: Changed, nothing set.
    let f = d.join("sub").join("f");
    assert_eq!(
        kind(sys.set_file_security(&f, id, &held)),
        ErrorKind::Changed
    );
    assert_eq!(kind(sys.file_security(&f, id)), ErrorKind::Changed);
    // The held security is valid SDDL (setting it needs an administrator: the test machines).
    assert_eq!(
        as_windows_writes(HELD_SECURITY),
        "O:BAG:SYD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"
    );
}

// ---- Files: moves ----

/// A folder with what a move must keep: files, a hidden one, a read-only one, a subfolder, a
/// stream, a junction (moved as a link).
fn sample_folder(at: &Path, outside: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::create_dir_all(at.join("sub")).unwrap();
    std::fs::write(at.join("a.txt"), b"alpha").unwrap();
    std::fs::write(at.join("sub").join("b.bin"), [0u8, 1, 2]).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(0x2) // hidden
        .open(at.join("hidden.txt"))
        .unwrap();
    std::fs::write(at.join("ro.txt"), b"ro").unwrap();
    let mut perms = std::fs::metadata(at.join("ro.txt")).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(at.join("ro.txt"), perms).unwrap();
    std::fs::write(
        PathBuf::from(format!("{}:stream", at.join("a.txt").display())),
        b"s",
    )
    .unwrap();
    std::fs::create_dir_all(outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    junction(&at.join("link"), outside);
}

#[test]
fn a_move_by_handle_round_trips_everything() {
    let s = scratch();
    let mut sys = Win32System::new();
    let from = s.path().join("work").join("item");
    sample_folder(&from, &s.path().join("outside"));
    let before = snapshot(&sys, &from);
    let to = s.path().join("hold").join("b1").join("1");
    let id = id_of(&sys, &from);
    let top = id_of(&sys, s.path());
    sys.move_path(&from, &to, id, top).unwrap();
    assert!(!from.exists());
    assert_eq!(id_of(&sys, &to), id);
    assert_eq!(snapshot(&sys, &to), before);
    let stream = PathBuf::from(format!("{}:stream", to.join("a.txt").display()));
    assert_eq!(std::fs::read(stream).unwrap(), b"s");
    // And back.
    let work = id_of(&sys, &s.path().join("work"));
    sys.move_path(&to, &from, id, work).unwrap();
    assert_eq!(snapshot(&sys, &from), before);
    assert_eq!(
        std::fs::read(s.path().join("outside").join("keep.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn a_move_refuses_anything_but_what_was_checked() {
    let s = scratch();
    let mut sys = Win32System::new();
    let work = s.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let f = work.join("f.txt");
    std::fs::write(&f, b"x").unwrap();
    let g = work.join("g.txt");
    std::fs::write(&g, b"y").unwrap();
    let (fid, gid) = (id_of(&sys, &f), id_of(&sys, &g));
    let top = id_of(&sys, s.path());
    let to = s.path().join("hold").join("b").join("1");
    // Another file at the path.
    assert_eq!(kind(sys.move_path(&f, &to, gid, top)), ErrorKind::Changed);
    // The destination's folder isn't the one checked: nothing made is left.
    assert_eq!(kind(sys.move_path(&f, &to, fid, gid)), ErrorKind::Changed);
    assert!(!s.path().join("hold").exists());
    // What is at the destination is never replaced; the folders made for it are removed again.
    let taken = s.path().join("hold2").join("1");
    std::fs::create_dir_all(taken.parent().unwrap()).unwrap();
    std::fs::write(&taken, b"there").unwrap();
    let hold2 = id_of(&sys, taken.parent().unwrap());
    assert_eq!(
        kind(sys.move_path(&f, &taken, fid, hold2)),
        ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read(&taken).unwrap(), b"there");
    // A junction on the source's way: the walk never enters it.
    let j = s.path().join("j");
    junction(&j, &work);
    assert_eq!(
        kind(sys.move_path(&j.join("f.txt"), &to, fid, top)),
        ErrorKind::Changed
    );
    // A junction on the destination's way.
    assert_eq!(
        kind(sys.move_path(&f, &j.join("new").join("1"), fid, top)),
        ErrorKind::Changed
    );
    assert!(!work.join("new").exists());
    // A move Windows refuses once the folders on the way are made (a folder into itself): they
    // are removed again.
    let wid = id_of(&sys, &work);
    assert!(
        sys.move_path(&work, &work.join("new").join("1"), wid, wid)
            .is_err()
    );
    assert!(!work.join("new").exists());
    assert_eq!(std::fs::read(&f).unwrap(), b"x");
    // Across volumes: not this method's job.
    let other = PathBuf::from(r"\\?\Volume{00000000-0000-0000-0000-000000000000}\x");
    assert_eq!(
        kind(sys.move_path(&f, &other, fid, top)),
        ErrorKind::Unsupported
    );
}

// ---- Files: purge ----

#[test]
fn a_purge_deletes_everything_and_enters_no_link() {
    let s = scratch();
    let mut sys = Win32System::new();
    let doomed = s.path().join("doomed");
    let outside = s.path().join("outside");
    sample_folder(&doomed, &outside);
    let id = id_of(&sys, &doomed);
    // Another item at the path: nothing deleted.
    let f = doomed.join("a.txt");
    assert_eq!(kind(sys.delete_tree(&f, id)), ErrorKind::Changed);
    assert!(f.exists());
    sys.delete_tree(&doomed, id).unwrap();
    assert!(!doomed.exists());
    assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    // A file alone, read-only.
    let ro = s.path().join("ro");
    std::fs::write(&ro, b"x").unwrap();
    let mut perms = std::fs::metadata(&ro).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&ro, perms).unwrap();
    sys.delete_tree(&ro, id_of(&sys, &ro)).unwrap();
    assert!(!ro.exists());
}

/// The bytes a deletion says it freed: each file whose last name went, in a folder too.
#[test]
fn a_purge_counts_what_the_drive_gets_back() {
    let s = scratch();
    let mut sys = Win32System::new();
    let doomed = s.path().join("doomed");
    std::fs::create_dir_all(doomed.join("sub")).unwrap();
    std::fs::write(doomed.join("a"), [0; 300]).unwrap();
    std::fs::write(doomed.join("sub").join("b"), [0; 40]).unwrap();
    // Two names inside: its room goes with the second. One name outside: it stays.
    std::fs::write(doomed.join("twice"), [0; 7]).unwrap();
    std::fs::hard_link(doomed.join("twice"), doomed.join("sub").join("again")).unwrap();
    let kept = s.path().join("kept");
    std::fs::write(&kept, [0; 1000]).unwrap();
    std::fs::hard_link(&kept, doomed.join("kept")).unwrap();
    let id = id_of(&sys, &doomed);
    assert_eq!(sys.delete_tree(&doomed, id), Ok(347));
    let id = id_of(&sys, &kept);
    assert_eq!(sys.delete_tree(&kept, id), Ok(1000));
}

/// A key goes as it was saved, each part looked at right before it goes: what another program writes
/// meanwhile stops it. Nothing went: `Changed`. Something went: another kind, for the engine to look.
#[test]
fn a_key_written_into_as_it_is_removed_stops_there() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let made = key.0.child("made");
    let subs = ["Classy", "Inherited", "Ruled", "Volatile"];
    // The key another program writes into, as which key is looked at; what is left then.
    for (at, into, left) in [
        ("Classy", "Classy", Some(4)),
        ("made", "", Some(0)),
        ("made", "new", Some(1)),
        ("none", "", None),
    ] {
        sample_tree(&mut sys, &made);
        let saved = sys.reg_export_key(&made).unwrap().expect("exported");
        let theirs = match into {
            "" => made.clone(),
            sub => made.child(sub),
        };
        super::KEY_GOES.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |name: &str| {
                if name == at {
                    Win32System::new()
                        .reg_set_value(&theirs, "theirs", &value(4, &[9, 0, 0, 0]))
                        .unwrap();
                }
            }));
        });
        let result = sys.reg_delete_key_as(&made, &saved);
        super::KEY_GOES.with(|hook| hook.borrow_mut().take());
        let now = sys.reg_key(&made).unwrap();
        assert_eq!(now.map(|k| k.subkeys), left, "{at}: {result:?}");
        match left {
            None => result.unwrap(),
            Some(n) => {
                let changed = kind(result) == ErrorKind::Changed;
                assert_eq!(changed, n == subs.len(), "{at}");
                sys.reg_delete_key(&made).unwrap();
            }
        }
    }
}

#[test]
fn a_folder_swapped_for_a_junction_during_a_purge_is_removed_as_the_junction() {
    let s = scratch();
    let mut sys = Win32System::new();
    let doomed = s.path().join("doomed");
    std::fs::create_dir_all(doomed.join("sub")).unwrap();
    std::fs::write(doomed.join("sub").join("x"), b"x").unwrap();
    let outside = s.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let id = id_of(&sys, &doomed);
    let (sub, moved) = (doomed.join("sub"), s.path().join("moved"));
    let (swap_from, swap_link, swap_target) = (sub.clone(), moved.clone(), outside.clone());
    let mut swapped = false;
    super::LISTED.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move |listed: &Path| {
            let doomed_listed = listed
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("doomed"));
            if doomed_listed && !swapped {
                swapped = true;
                std::fs::rename(&swap_from, &swap_link).unwrap();
                junction(&swap_from, &swap_target);
            }
        }));
    });
    let result = sys.delete_tree(&doomed, id);
    super::LISTED.with(|hook| hook.borrow_mut().take());
    result.unwrap();
    assert!(!doomed.exists());
    assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    assert_eq!(std::fs::read(moved.join("x")).unwrap(), b"x");
}

// ---- Files: copies, truncation, write-back ----

#[test]
fn a_truncation_round_trips_through_its_copy() {
    use std::os::windows::fs::MetadataExt;
    let s = scratch();
    let mut sys = Win32System::new();
    let f = s.path().join("work").join("log.txt");
    std::fs::create_dir(f.parent().unwrap()).unwrap();
    std::fs::write(&f, b"a long log").unwrap();
    let meta = std::fs::metadata(&f).unwrap();
    let id = id_of(&sys, &f);
    let rule = sddl(&sys, &f);
    let copy = s.path().join("hold").join("b").join("1");
    sys.copy_file(&f, &copy, id).unwrap();
    assert_eq!(std::fs::read(&copy).unwrap(), b"a long log");
    let kept = std::fs::metadata(&copy).unwrap();
    assert_eq!(kept.last_write_time(), meta.last_write_time());
    assert_eq!(kept.creation_time(), meta.creation_time());
    // Written since its copy: nothing is emptied.
    let seen = sys.path_info(&f).unwrap().unwrap();
    let older = mcl_changes::PathInfo {
        size: seen.size - 1,
        ..seen
    };
    let since = sys.truncate_file(&f, id, &older);
    assert_eq!(kind(since), ErrorKind::Changed);
    assert_eq!(std::fs::read(&f).unwrap(), b"a long log");
    sys.truncate_file(&f, id, &seen).unwrap();
    assert_eq!(std::fs::metadata(&f).unwrap().len(), 0);
    assert_eq!(id_of(&sys, &f), id);
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Written again, or open in a program that may write: it stays as that program has it.
    std::fs::write(&f, b"new").unwrap();
    let since = sys.write_back(&copy, &f, id, true);
    assert_eq!(kind(since), ErrorKind::Changed);
    let theirs = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
    let open = sys.write_back(&copy, &f, id, false);
    assert_eq!(kind(open), ErrorKind::InUse);
    assert_eq!(std::fs::read(&f).unwrap(), b"new");
    // A log is emptied under the program that has it open.
    let now = sys.path_info(&f).unwrap().unwrap();
    sys.truncate_file(&f, id, &now).unwrap();
    drop(theirs);
    sys.write_back(&copy, &f, id, true).unwrap();
    assert_eq!(std::fs::read(&f).unwrap(), b"a long log");
    assert_eq!(id_of(&sys, &f), id);
    assert_eq!(sddl(&sys, &f), rule);
    assert_eq!(
        std::fs::metadata(&f).unwrap().last_write_time(),
        meta.last_write_time()
    );
    // A copy never replaces what is there; a failed one leaves nothing.
    assert_eq!(kind(sys.copy_file(&f, &copy, id)), ErrorKind::AlreadyExists);
    let elsewhere = s.path().join("hold").join("c").join("1");
    let other = id_of(&sys, &copy);
    assert_eq!(
        kind(sys.copy_file(&f, &elsewhere, other)),
        ErrorKind::Changed
    );
    assert!(!elsewhere.parent().unwrap().exists());
    // A folder isn't a file to copy or empty.
    let dir = f.parent().unwrap();
    let dir_id = id_of(&sys, dir);
    assert_eq!(
        kind(sys.truncate_file(dir, dir_id, &seen)),
        ErrorKind::Invalid
    );
}

#[test]
fn a_file_with_another_hard_link_is_never_emptied() {
    let s = scratch();
    let mut sys = Win32System::new();
    let f = s.path().join("f.txt");
    std::fs::write(&f, b"shared").unwrap();
    std::fs::hard_link(&f, s.path().join("g.txt")).unwrap();
    let id = id_of(&sys, &f);
    let seen = sys.path_info(&f).unwrap().unwrap();
    let linked = sys.truncate_file(&f, id, &seen);
    assert_eq!(kind(linked), ErrorKind::Changed);
    assert_eq!(std::fs::read(&f).unwrap(), b"shared");
    let copy = s.path().join("copy");
    std::fs::write(&copy, b"other").unwrap();
    assert_eq!(
        kind(sys.write_back(&copy, &f, id, false)),
        ErrorKind::Changed
    );
    assert_eq!(std::fs::read(&f).unwrap(), b"shared");
}

// ---- The engine's folder ----

#[test]
fn the_engine_folder_is_made_checked_and_held() {
    let s = scratch();
    let dir = s.path().join("Mister Cleaner").join("changes");
    let mut sys = Win32System::with_rules(rules(s.path()));
    sys.secure_dir(&dir).unwrap();
    assert!(dir.is_dir());
    // Held: neither it nor a folder above it can be renamed or removed meanwhile.
    let renamed = s.path().join("renamed");
    assert!(std::fs::rename(s.path().join("Mister Cleaner"), &renamed).is_err());
    assert!(std::fs::rename(&dir, s.path().join("Mister Cleaner").join("x")).is_err());
    // The engine writes in it.
    std::fs::write(dir.join("journal"), b"{}").unwrap();
    std::fs::create_dir_all(dir.join("holding").join("b1")).unwrap();
    // Asked again (the engine's next start): the same answer.
    let mut again = Win32System::with_rules(rules(s.path()));
    again.secure_dir(&dir).unwrap();
    drop((sys, again));
    std::fs::rename(s.path().join("Mister Cleaner"), &renamed).unwrap();
}

/// The person's own engine keeps its folder in their profile: made with their rule, owned by an
/// account that is trusted, held, and refused when it is a link, leads through one, holds one, or
/// lets other people change it.
#[test]
fn the_persons_own_folder_is_made_checked_and_held() {
    let s = scratch();
    let sid = sid();
    let dir = s.path().join("Mister Cleaner").join("changes");
    let holding = dir.join("holding");
    let refused = |dir: &Path, what: &str| {
        let mut sys = Win32System::with_person_top(s.path());
        let e = sys.own_dir(dir).expect_err(what);
        assert_eq!(e.kind, ErrorKind::AccessDenied, "{what}: {e}");
    };
    let mut sys = Win32System::with_person_top(s.path());
    sys.own_dir(&dir).unwrap();
    std::fs::create_dir_all(holding.join("b1")).unwrap();
    sys.own_dir(&holding).unwrap();
    assert!(std::fs::rename(&dir, s.path().join("x")).is_err());
    assert!(std::fs::rename(&holding, dir.join("x")).is_err());
    // What is made in it is the account's, and nobody else may change it.
    std::fs::write(dir.join("journal.jsonl"), b"{}").unwrap();
    std::fs::remove_dir(holding.join("b1")).unwrap();
    drop(sys);
    // Another account may write a batch folder.
    let real = s.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::create_dir(holding.join("b2")).unwrap();
    set_rule(
        &holding.join("b2"),
        &format!("D:P(A;OICI;FA;;;{sid})(A;OICI;0x1301bf;;;BU)"),
    );
    refused(&holding, "a batch folder others may write");
    std::fs::remove_dir(holding.join("b2")).unwrap();
    // A batch folder, the holding folder, a file of the engine's, and a folder on the way are links.
    junction(&holding.join("b2"), &real);
    refused(&holding, "a batch folder that is a link");
    std::fs::remove_dir(holding.join("b2")).unwrap();
    std::fs::remove_dir(&holding).unwrap();
    junction(&holding, &real);
    refused(&dir, "a holding folder that is a link");
    refused(&holding, "a holding folder that is a link, itself");
    std::fs::remove_dir(&holding).unwrap();
    junction(&s.path().join("j"), &real);
    refused(&s.path().join("j").join("changes"), "a link on the way");
    assert!(!real.join("changes").exists());
    // Outside the profile's folder, or that folder itself.
    let outside = scratch();
    refused(&outside.path().join(unique()), "outside");
    refused(s.path(), "the top itself");
}

#[test]
fn an_engine_folder_others_could_change_is_refused() {
    let s = scratch();
    let sid = sid();
    let denied = |sys: &mut Win32System, dir: &Path| {
        let e = sys.secure_dir(dir).expect_err("refused");
        assert_eq!(e.kind, ErrorKind::AccessDenied, "{}: {e}", dir.display());
    };
    let mut sys = Win32System::with_rules(rules(s.path()));
    // Outside the top (another test folder), or the top itself.
    let outside = scratch();
    denied(&mut sys, &outside.path().join(unique()));
    denied(&mut sys, s.path());
    // A folder on the way that Everyone may write.
    let weak = s.path().join("weak");
    std::fs::create_dir(&weak).unwrap();
    set_rule(
        &weak,
        &format!("D:P(A;OICI;FA;;;{sid})(A;OICI;0x1301bf;;;WD)"),
    );
    denied(&mut sys, &weak.join("changes"));
    assert!(!weak.join("changes").exists());
    // A junction on the way.
    let real = s.path().join("real");
    std::fs::create_dir(&real).unwrap();
    junction(&s.path().join("j"), &real);
    denied(&mut sys, &s.path().join("j").join("changes"));
    assert!(!real.join("changes").exists());
    // Something in the folder with a rule of its own letting others change it.
    let dir = s.path().join("ok");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("journal"), b"").unwrap();
    sys.secure_dir(&dir).unwrap();
    set_rule(
        &dir.join("journal"),
        &format!("D:P(A;;FA;;;{sid})(A;;FA;;;WD)"),
    );
    let mut later = Win32System::with_rules(rules(s.path()));
    denied(&mut later, &dir);
    // A link in it.
    std::fs::remove_file(dir.join("journal")).unwrap();
    junction(&dir.join("link"), &real);
    denied(&mut later, &dir);
    // A top that lets others remove what it holds.
    let loose = s.path().join("loose");
    std::fs::create_dir(&loose).unwrap();
    set_rule(&loose, &format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;WD)"));
    let mut under_loose = Win32System::with_rules(rules(&loose));
    denied(&mut under_loose, &loose.join("changes"));
    drop((sys, later, under_loose));
}

#[test]
fn program_data_is_asked_of_windows() {
    let top = super::program_data().unwrap();
    assert!(top.is_absolute(), "{}", top.display());
    assert!(top.is_dir(), "{}", top.display());
}

// ---- What isn't supported yet ----

// ---- Restore points: the helper (making one only in the test machines) ----

/// What System Restore's list shows (a fake one) decides how a numbered point is reported: made
/// once listed new with its description; skipped for the daily limit only when Windows answered
/// with a point already listed; not listed in time otherwise, never made.
#[test]
fn a_numbered_restore_point_is_reported_by_what_the_list_shows() {
    use super::{RESTORE_POINT_NOT_LISTED, RESTORE_POINT_SKIPPED, listed_in_time};
    use std::time::Duration;
    let before = vec![(7, "Windows Update".to_owned())];
    let text = "Mister Cleaner: Test";
    let wait = Duration::from_millis(50);
    let pause = || std::thread::sleep(Duration::from_millis(5));
    // Listed on the third look: made.
    let mut looks = 0;
    let made = listed_in_time(
        &|| false,
        &before,
        8,
        text,
        || {
            looks += 1;
            let mut list = before.clone();
            if looks >= 3 {
                list.push((8, text.to_owned()));
            }
            Ok(list)
        },
        Duration::from_secs(60),
        || {},
    );
    assert_eq!(made.unwrap().sequence, 8);
    assert_eq!(looks, 3);
    // Windows answered with a point already listed: its daily limit, without waiting.
    let e = listed_in_time(
        &|| false,
        &before,
        7,
        text,
        || panic!("not looked for"),
        wait,
        pause,
    )
    .unwrap_err();
    assert_eq!(
        (e.kind, e.detail.as_str()),
        (ErrorKind::Other, RESTORE_POINT_SKIPPED)
    );
    // A new number never listed, or listed with another description: not listed in time.
    for list in [
        before.clone(),
        vec![(7, "Windows Update".to_owned()), (8, "other".to_owned())],
    ] {
        let e = listed_in_time(
            &|| false,
            &before,
            8,
            text,
            || Ok(list.clone()),
            wait,
            pause,
        )
        .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Other);
        assert!(e.detail.starts_with(RESTORE_POINT_NOT_LISTED), "{e}");
    }
}

/// While the snapshot is made on a slow disk, one read of the list can take longer than a WMI
/// query is given: a read that timed out says nothing about the point, so the next look decides.
#[test]
fn a_restore_point_list_read_that_times_out_is_not_listed_yet() {
    use super::listed_in_time;
    use mcl_sysinfo::os::WmiError;
    use std::time::Duration;
    let text = "Mister Cleaner: Test";
    let mut looks = 0;
    let mut pauses = 0;
    let made = listed_in_time(
        &|| false,
        &[],
        8,
        text,
        || {
            looks += 1;
            match looks {
                1 | 3 => Err(WmiError::TimedOut),
                2 => Ok(Vec::new()),
                _ => Ok(vec![(8, text.to_owned())]),
            }
        },
        Duration::from_secs(60),
        || pauses += 1,
    );
    assert_eq!(made.map(|p| p.sequence), Ok(8));
    assert_eq!((looks, pauses), (4, 3));
}

/// A list whose every read times out is given up on when the whole wait is over, as a point not
/// listed in time; an error after a timed-out read still ends the wait.
#[test]
fn restore_point_list_reads_that_time_out_never_outlast_the_wait() {
    use super::{RESTORE_POINT_NOT_LISTED, listed_in_time};
    use mcl_sysinfo::os::WmiError;
    use std::time::{Duration, Instant};
    let wait = Duration::from_millis(60);
    let mut looks = 0;
    let started = Instant::now();
    let e = listed_in_time(
        &|| false,
        &[],
        8,
        "Mister Cleaner: Test",
        || {
            looks += 1;
            assert!(looks <= 100, "still looking after the wait");
            std::thread::sleep(Duration::from_millis(10));
            Err(WmiError::TimedOut)
        },
        wait,
        || {},
    )
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::Other);
    assert!(e.detail.starts_with(RESTORE_POINT_NOT_LISTED), "{e}");
    assert!(started.elapsed() >= wait, "gave up early");
    // Timed out once, then refused: refused.
    let mut looks = 0;
    let e = listed_in_time(
        &|| false,
        &[],
        8,
        "Mister Cleaner: Test",
        || {
            looks += 1;
            Err(if looks == 1 {
                WmiError::TimedOut
            } else {
                WmiError::Denied
            })
        },
        Duration::from_secs(60),
        || {},
    )
    .unwrap_err();
    assert!(e.detail.contains("access denied"), "{e}");
    assert_eq!(looks, 2);
}

/// A list that can't be read fails the point at the first look, saying why: waiting wouldn't
/// help.
#[test]
fn a_restore_point_list_that_cannot_be_read_fails_at_once() {
    use super::listed_in_time;
    use mcl_sysinfo::os::WmiError;
    use std::time::Duration;
    let failed = 0x8004_1006_u32 as i32;
    for (error, kind, code, detail) in [
        (
            WmiError::Missing,
            ErrorKind::Other,
            None,
            "it isn't there any more",
        ),
        (WmiError::Denied, ErrorKind::Other, None, "access denied"),
        (
            WmiError::Failed(failed),
            ErrorKind::Other,
            Some(i64::from(failed)),
            "couldn't be read",
        ),
    ] {
        let mut looks = 0;
        let e = listed_in_time(
            &|| false,
            &[],
            8,
            "Mister Cleaner: Test",
            || {
                looks += 1;
                Err(error)
            },
            Duration::from_secs(60),
            || panic!("waited after {error:?}"),
        )
        .unwrap_err();
        assert_eq!((e.kind, e.code), (kind, code), "{e}");
        assert!(e.detail.contains(detail), "{e}");
        // The point has a number by then: it is said, and never that this Windows can't make one.
        assert!(e.detail.contains("numbered the restore point 8"), "{e}");
        assert!(!e.detail.contains("no System Restore"), "{e}");
        assert_eq!(looks, 1);
    }
}

/// Windows drops a point whose helper has ended before its snapshot is done, so the helper stays
/// longer than its point can be waited for: the whole wait, then two slow reads of the list (the
/// one running as the wait ends and the last look after it).
#[test]
fn the_restore_point_helper_outlasts_the_wait_for_its_point() {
    use super::{HELPER_LINGER, RESTORE_POINT_LISTED, SLOW_READ};
    use std::time::Duration;
    assert!(RESTORE_POINT_LISTED >= Duration::from_secs(10 * 60));
    let longest = RESTORE_POINT_LISTED + 2 * SLOW_READ;
    assert!(
        HELPER_LINGER > longest,
        "the helper stays {HELPER_LINGER:?}, its point is waited for up to {longest:?}"
    );
}

/// A read that times out as the wait ends says nothing about the point: one more look decides,
/// and only one. A list read in full as the wait ends needs none.
#[test]
fn a_restore_point_gets_one_last_look_after_a_read_that_timed_out() {
    use super::{RESTORE_POINT_NOT_LISTED, listed_in_time};
    use mcl_sysinfo::os::WmiError;
    use std::time::Duration;
    let text = "Mister Cleaner: Test";
    // The wait is over by the end of the first read.
    let look = |reads: Vec<Result<Vec<super::Point>, WmiError>>| {
        let mut looks = 0;
        let got = listed_in_time(
            &|| false,
            &[],
            8,
            text,
            || {
                looks += 1;
                reads[looks - 1].clone()
            },
            Duration::ZERO,
            || {},
        );
        (got.map(|p| p.sequence).map_err(|e| e.detail), looks)
    };
    let there = || Ok(vec![(8, text.to_owned())]);
    let slow = || Err(WmiError::TimedOut);
    assert_eq!(look(vec![slow(), there()]), (Ok(8), 2));
    for (reads, looks) in [
        (vec![slow(), slow(), there()], 2),
        (vec![slow(), Ok(Vec::new()), there()], 2),
        (vec![Ok(Vec::new()), there()], 1),
    ] {
        let (got, looked) = look(reads);
        let why = got.expect_err("not listed in time");
        assert!(why.starts_with(RESTORE_POINT_NOT_LISTED), "{why}");
        assert_eq!(looked, looks);
    }
}

/// The list from before the point is asked for, which a new point is told from: a read that times
/// out is tried again for a while, anything else fails at once, and there is no going on without
/// the list.
#[test]
fn the_restore_point_list_from_before_is_tried_again_only_when_it_times_out() {
    use super::listed_before;
    use mcl_sysinfo::os::WmiError;
    use std::time::Duration;
    let minute = Duration::from_secs(60);
    let there = vec![(7, "Windows Update".to_owned())];
    let mut looks = 0;
    let got = listed_before(
        &|| false,
        || {
            looks += 1;
            if looks < 3 {
                Err(WmiError::TimedOut)
            } else {
                Ok(there.clone())
            }
        },
        minute,
        || {},
    );
    assert_eq!(got, Ok(there.clone()));
    assert_eq!(looks, 3);
    // Timed out until its time is over: that error, never an empty list.
    // (How often it is tried in so short a time is the machine's; that it is, is shown above.)
    let mut looks = 0;
    let e = listed_before(
        &|| false,
        || {
            looks += 1;
            assert!(looks <= 100, "still looking after its time");
            std::thread::sleep(Duration::from_millis(10));
            Err(WmiError::TimedOut)
        },
        Duration::from_millis(60),
        || {},
    )
    .unwrap_err();
    assert_eq!(e, super::list_error(WmiError::TimedOut));
    // Anything else: at once.
    for error in [WmiError::Missing, WmiError::Denied, WmiError::Failed(5)] {
        let e = listed_before(
            &|| false,
            || Err(error),
            minute,
            || panic!("waited after {error:?}"),
        );
        assert_eq!(e, Err(super::list_error(error)));
    }
}

/// A new number not listed in time is named, so the journal says which point to look for.
#[test]
fn a_restore_point_not_listed_in_time_is_named() {
    let e = super::listed_in_time(
        &|| false,
        &[],
        8,
        "Mister Cleaner: Test",
        || Ok(Vec::new()),
        std::time::Duration::ZERO,
        || {},
    )
    .unwrap_err();
    assert_eq!(
        e.detail,
        "Windows didn't list the restore point in time (its number: 8)"
    );
}

/// What the log says of a wait's reads: how many, how many timed out, the longest.
#[test]
fn the_reads_of_the_restore_point_list_are_counted() {
    use super::Reads;
    use mcl_sysinfo::os::WmiError;
    use std::time::Duration;
    let mut reads = Reads::default();
    assert_eq!(reads.read(|| Ok(Vec::new())), Ok(Vec::new()));
    let slow = || {
        std::thread::sleep(Duration::from_millis(20));
        Err(WmiError::TimedOut)
    };
    assert_eq!(reads.read(slow), Err(WmiError::TimedOut));
    assert_eq!(reads.read(|| Err(WmiError::Denied)), Err(WmiError::Denied));
    assert_eq!((reads.count, reads.timed_out), (3, 1));
    assert!(reads.longest >= Duration::from_millis(20), "{reads:?}");
}

#[test]
fn the_restore_point_helpers_line_is_read_strictly() {
    use super::Helper;
    for h in [
        Helper::Missing,
        Helper::Refused(1058),
        Helper::Begun {
            sequence: 17,
            ended: 0,
        },
        Helper::Begun {
            sequence: 3,
            ended: 5,
        },
        Helper::Asking,
        Helper::NotAsked,
        Helper::Removed(17),
        Helper::Left {
            sequence: 17,
            status: 13,
        },
    ] {
        assert_eq!(Helper::parse(&h.line()), Some(h));
        assert_eq!(Helper::parse(&format!("{}\n", h.line())), Some(h));
        assert_eq!(Helper::parse(&format!("{}\r\n", h.line())), Some(h));
    }
    for bad in [
        "",
        "\n",
        "restore-point",
        "restore-point missing extra",
        " restore-point missing",
        "restore-point  missing",
        "restore-point refused -1",
        "restore-point refused +5",
        "restore-point refused 99999999999",
        "restore-point begun 1 ended",
        "restore-point begun x ended 0",
        "restore-point begun -1 ended 0",
        "restore-point missing\n\n",
        "restore-point missing\nrestore-point missing",
        "noise\nrestore-point missing",
    ] {
        assert_eq!(Helper::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn the_restore_point_helper_takes_one_short_description_only() {
    use super::{restore_point_main, restore_point_text_ok};
    assert!(restore_point_text_ok("Mister Cleaner"));
    assert!(restore_point_text_ok(&"x".repeat(128)));
    assert!(!restore_point_text_ok(&"x".repeat(129)));
    assert!(!restore_point_text_ok(""));
    assert!(!restore_point_text_ok("a\0b"));
    // A command line it doesn't take: exit code 2, nothing asked of Windows.
    let long = "x".repeat(129);
    for args in [
        vec!["mistercleaner", "--restore-point"],
        vec!["mistercleaner", "--restore-point", "a", "b"],
        vec!["mistercleaner", "--restore-point", ""],
        vec!["mistercleaner", "--restore-point", long.as_str()],
        vec!["mistercleaner", "--other", "a"],
    ] {
        let args: Vec<String> = args.into_iter().map(String::from).collect();
        assert_eq!(
            restore_point_main(&args),
            std::process::ExitCode::from(2),
            "{args:?}"
        );
    }
}

#[test]
fn services_tasks_and_apps_are_not_supported_yet() {
    let mut sys = Win32System::new();
    let unsupported = |e: SysError| {
        assert_eq!(e.kind, ErrorKind::Unsupported, "{e}");
        assert!(e.detail.contains("not supported yet"), "{e}");
    };
    unsupported(sys.service_start("Spooler").unwrap_err());
    unsupported(
        sys.set_service_start("Spooler", StartType::Manual)
            .unwrap_err(),
    );
    unsupported(sys.task_enabled(r"\Microsoft\Windows\x").unwrap_err());
    unsupported(
        sys.set_task_enabled(r"\Microsoft\Windows\x", false)
            .unwrap_err(),
    );
    let package = PackageId {
        kind: PackageKind::Desktop,
        id: r"HKLM\x".to_owned(),
    };
    unsupported(sys.package(&package).unwrap_err());
    unsupported(sys.remove_package(&package).unwrap_err());
}

#[test]
fn the_account_and_the_clock_are_read() {
    let sys = Win32System::new();
    assert!(sys.user_sid().unwrap().starts_with("S-1-5-"));
    let now = sys.now();
    assert!(now > std::time::UNIX_EPOCH);
}

/// The registry has a 32-bit view of its own on 64-bit Windows only: the one with a
/// `ProgramFiles(x86)` folder.
#[test]
fn the_registry_views_are_asked_of_windows() {
    let sys = Win32System::new();
    assert_eq!(
        sys.two_registry_views().unwrap(),
        std::env::var_os("ProgramFiles(x86)").is_some()
    );
}

// ---- The system under test, watched ----

/// What a [`Probe`] calls before a change to files: the method's name and its first path.
type Hook = Box<dyn FnMut(&str, &Path)>;
/// Which part of a key an import makes first, if it is to be made in two steps.
type Half = Box<dyn Fn(&RegKey, &RegTree) -> Option<RegTree>>;

/// The system under test with a hook before each change to files (another program's step in
/// between, or the moment a crash test's process is killed), and restore points either real
/// (the test machines) or refused (this computer: never a restore point here).
pub(super) struct Probe {
    pub(super) sys: Win32System,
    pub(super) hook: Option<Hook>,
    /// An import made in two steps, with the hook called in between: what a power cut leaves of one.
    pub(super) half: Option<Half>,
    /// The registry is never put on the disk: what the power cut tests have to notice.
    pub(super) unflushed: bool,
    pub(super) points: bool,
    /// What a held item is given in place of [`HELD_SECURITY`] where the tests don't run
    /// elevated (only an administrator may make the Administrators an item's owner): the same
    /// rule, owned by this account.
    held_as: Option<String>,
}

impl Probe {
    pub(super) fn new(sys: Win32System) -> Probe {
        let sid = sid();
        let elevated = super::super::is_elevated() == Some(true);
        Probe {
            sys,
            hook: None,
            half: None,
            unflushed: false,
            points: false,
            held_as: (!elevated).then(|| {
                format!("O:{sid}G:{sid}D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")
            }),
        }
    }

    fn before(&mut self, what: &str, path: &Path) {
        if let Some(hook) = self.hook.as_mut() {
            hook(what, path);
        }
    }
}

impl System for Probe {
    fn now(&self) -> std::time::SystemTime {
        self.sys.now()
    }
    fn user_sid(&self) -> SysResult<String> {
        self.sys.user_sid()
    }
    fn two_registry_views(&self) -> SysResult<bool> {
        self.sys.two_registry_views()
    }
    fn reg_value(&self, key: &RegKey, name: &str) -> SysResult<Option<RegValue>> {
        self.sys.reg_value(key, name)
    }
    fn reg_link_on_path(&self, key: &RegKey) -> SysResult<bool> {
        self.sys.reg_link_on_path(key)
    }
    fn reg_key(&self, key: &RegKey) -> SysResult<Option<KeyInfo>> {
        self.sys.reg_key(key)
    }
    fn reg_set_value(&mut self, key: &RegKey, name: &str, value: &RegValue) -> SysResult<()> {
        self.before("reg_set_value", Path::new(name));
        self.sys.reg_set_value(key, name, value)
    }
    fn reg_delete_value(&mut self, key: &RegKey, name: &str) -> SysResult<()> {
        self.sys.reg_delete_value(key, name)
    }
    fn reg_delete_empty_key(&mut self, key: &RegKey) -> SysResult<()> {
        self.sys.reg_delete_empty_key(key)
    }
    fn reg_export_key(&self, key: &RegKey) -> SysResult<Option<RegTree>> {
        self.sys.reg_export_key(key)
    }
    fn reg_can_make(&self, key: &RegKey, tree: &RegTree) -> SysResult<bool> {
        self.sys.reg_can_make(key, tree)
    }
    fn reg_delete_key_as(&mut self, key: &RegKey, saved: &RegTree) -> SysResult<()> {
        self.before("reg_delete_key", Path::new(&key.path));
        self.sys.reg_delete_key_as(key, saved)
    }
    fn reg_import_key(&mut self, key: &RegKey, tree: &RegTree, new: bool) -> SysResult<()> {
        self.before("reg_import_key", Path::new(&key.path));
        if let Some(half) = self.half.as_ref().and_then(|half| half(key, tree)) {
            self.sys.reg_import_key(key, &half, new)?;
            self.before("reg_import_key is half made", Path::new(&key.path));
            return self.sys.reg_import_key(key, tree, false);
        }
        self.sys.reg_import_key(key, tree, new)
    }
    fn reg_flush(&mut self, key: &RegKey) -> SysResult<()> {
        self.before("reg_flush", Path::new(&key.path));
        let flushed = match self.unflushed {
            true => Ok(()),
            false => self.sys.reg_flush(key),
        };
        self.before("reg_flush is done", Path::new(&key.path));
        flushed
    }
    fn secure_dir(&mut self, path: &Path) -> SysResult<()> {
        self.sys.secure_dir(path)
    }
    fn own_dir(&mut self, path: &Path) -> SysResult<()> {
        self.sys.own_dir(path)
    }
    fn raised(&self) -> SysResult<bool> {
        self.sys.raised()
    }
    fn path_info(&self, path: &Path) -> SysResult<Option<mcl_changes::PathInfo>> {
        self.sys.path_info(path)
    }
    fn canonical_path(&self, path: &Path) -> SysResult<PathBuf> {
        self.sys.canonical_path(path)
    }
    fn file_id(&self, path: &Path) -> SysResult<Option<FileId>> {
        self.sys.file_id(path)
    }
    fn link_on_path(&self, path: &Path) -> SysResult<Option<PathBuf>> {
        self.sys.link_on_path(path)
    }
    fn folder_is_empty(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        self.sys.folder_is_empty(path, expected)
    }
    fn file_security(&self, path: &Path, expected: FileId) -> SysResult<String> {
        self.sys.file_security(path, expected)
    }
    fn set_file_security(&mut self, path: &Path, expected: FileId, sddl: &str) -> SysResult<()> {
        self.before("set_file_security", path);
        let sddl = match &self.held_as {
            Some(own) if sddl == HELD_SECURITY => own.as_str(),
            _ => sddl,
        };
        self.sys.set_file_security(path, expected, sddl)
    }
    fn look(&self, path: &Path) -> SysResult<Option<OnDisk>> {
        self.sys.look(path)
    }
    fn take_file(
        &mut self,
        from: &Path,
        to: &Path,
        seen: &OnDisk,
        security: Option<&str>,
        into: FileId,
        lock: Option<&str>,
        database: bool,
    ) -> SysResult<Taken> {
        self.before("take_file", from);
        let lock = match &self.held_as {
            Some(own) if lock == Some(HELD_SECURITY) => Some(own.as_str()),
            _ => lock,
        };
        let taken = self
            .sys
            .take_file(from, to, seen, security, into, lock, database);
        self.before("take_file is done", to);
        taken
    }
    fn move_path(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        into: FileId,
    ) -> SysResult<()> {
        self.before("move_path", from);
        self.sys.move_path(from, to, expected, into)
    }
    fn delete_tree(&mut self, path: &Path, expected: FileId) -> SysResult<u64> {
        self.before("delete_tree", path);
        self.sys.delete_tree(path, expected)
    }
    fn delete_empty_folder(&mut self, path: &Path, expected: FileId) -> SysResult<()> {
        self.before("delete_empty_folder", path);
        self.sys.delete_empty_folder(path, expected)
    }
    fn has_held_security(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        match &self.held_as {
            Some(own) => Ok(self.file_security(path, expected)? == as_windows_writes(own)),
            None => self.sys.has_held_security(path, expected),
        }
    }
    fn copy_file(&mut self, from: &Path, to: &Path, expected: FileId) -> SysResult<()> {
        self.before("copy_file", from);
        self.sys.copy_file(from, to, expected)
    }
    fn truncate_file(
        &mut self,
        path: &Path,
        expected: FileId,
        copied: &mcl_changes::PathInfo,
    ) -> SysResult<()> {
        self.before("truncate_file", path);
        self.sys.truncate_file(path, expected, copied)
    }
    fn write_back(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        empty: bool,
    ) -> SysResult<()> {
        self.before("write_back", to);
        self.sys.write_back(from, to, expected, empty)
    }
    fn service_start(&self, service: &str) -> SysResult<Option<StartType>> {
        self.sys.service_start(service)
    }
    fn set_service_start(&mut self, service: &str, start: StartType) -> SysResult<()> {
        self.sys.set_service_start(service, start)
    }
    fn task_enabled(&self, task: &str) -> SysResult<Option<bool>> {
        self.sys.task_enabled(task)
    }
    fn set_task_enabled(&mut self, task: &str, enabled: bool) -> SysResult<()> {
        self.sys.set_task_enabled(task, enabled)
    }
    fn package(&self, package: &PackageId) -> SysResult<Option<mcl_changes::PackageInfo>> {
        self.sys.package(package)
    }
    fn packages(&self, all: &[PackageId]) -> Vec<SysResult<Option<mcl_changes::PackageInfo>>> {
        self.sys.packages(all)
    }
    fn remove_package(&mut self, package: &PackageId) -> SysResult<()> {
        self.sys.remove_package(package)
    }
    fn has_app(&self, family: &str) -> SysResult<bool> {
        self.sys.has_app(family)
    }
    fn app_at_work(&self, package: &PackageId) -> SysResult<bool> {
        self.sys.app_at_work(package)
    }
    fn app_kept(&self, family: &str) -> SysResult<bool> {
        self.sys.app_kept(family)
    }
    fn register_app(&mut self, family: &str) -> SysResult<()> {
        self.sys.register_app(family)
    }
    fn create_restore_point(
        &mut self,
        description: &str,
        progress: &mcl_changes::RunProgress,
    ) -> mcl_changes::RestorePointResult {
        if self.points {
            self.sys.create_restore_point(description, progress)
        } else {
            Err(SysError::new(
                ErrorKind::Disabled,
                "no restore point on the computer the tests run on",
            )
            .into())
        }
    }
}

/// A held folder that something was made in stays, with what is in it; an empty one goes, a
/// read-only one too; another folder in its place, or a file, is never taken for it.
#[test]
fn an_emptied_folder_is_deleted_only_while_it_is_empty() {
    let s = scratch();
    let mut sys = Win32System::new();
    let folder = s.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    let id = id_of(&sys, &folder);
    let inside = folder.join("new.txt");
    std::fs::write(&inside, b"new").unwrap();
    let kept = kind(sys.delete_empty_folder(&folder, id));
    assert_eq!(kept, ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&inside).unwrap(), b"new");
    assert_eq!(
        kind(sys.delete_empty_folder(&inside, id_of(&sys, &inside))),
        ErrorKind::Invalid
    );
    std::fs::remove_file(&inside).unwrap();
    let other = s.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let changed = kind(sys.delete_empty_folder(&other, id));
    assert_eq!(changed, ErrorKind::Changed);
    let mut rights = std::fs::metadata(&folder).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&folder, rights).unwrap();
    sys.delete_empty_folder(&folder, id).unwrap();
    assert!(!folder.exists() && other.exists());
}

/// Whether this process has more rights than the account's other programs: only an account all of
/// whose programs are an administrator's (win32.rs has the tests of when that is so) makes an
/// elevated process an equal among them, and what Windows doesn't say counts as more.
#[test]
fn more_rights_than_the_accounts_other_programs() {
    let raised = super::raised;
    // The usual start, whatever else is so.
    assert!(!raised(Some(false), false) && !raised(Some(false), true));
    assert!(raised(Some(true), false));
    assert!(!raised(Some(true), true));
    assert!(raised(None, false));
    // And of this very process.
    let now = Win32System::new().raised().unwrap();
    match super::super::is_elevated() {
        Some(false) => assert!(!now),
        Some(true) if !super::super::one_token() => assert!(now),
        Some(true) => assert_eq!(now, !super::super::admin_without_split_token()),
        None => assert!(now),
    }
}

/// A startup entry's switch by the real engine, in this test's own key: Windows keeps the 12 bytes
/// as they are given, and the undo puts back what was there, or nothing. The person's side does it
/// as in the app; an elevated run, which that side refuses, does the same with the computer's.
#[test]
fn a_startup_switch_is_written_and_undone_in_a_test_key() {
    use mcl_changes::{Config, Engine, EngineError, Side};
    let world = engine::World::new();
    let person = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: world.root().join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    };
    match Engine::open(Win32System::with_person_top(world.root()), person) {
        Ok((engine, _)) => switched_and_undone(engine, &world.key),
        Err(EngineError::Raised) => {
            assert!(Win32System::new().raised().unwrap(), "refused without need");
            let (engine, _) = Engine::open(world.system(), world.config()).unwrap();
            switched_and_undone(engine, &world.key);
        }
        Err(e) => panic!("{e}"),
    }
}

/// Off and on, each undone, for an entry with a record and for one without.
fn switched_and_undone<S: System>(mut engine: mcl_changes::Engine<S>, key: &RegKey) {
    use crate::tools::startup::exact::{Exact, Holds};
    use crate::tools::startup::{Place, switch};
    use mcl_changes::{Change, UndoOptions};
    let old = value(3, &[6, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let mut sys = Win32System::new();
    sys.reg_set_value(key, "Here", &old).unwrap();
    for (name, was) in [("Here", Some(old)), ("New \u{e9}\u{30c6}", None)] {
        let entry = Exact {
            place: Place::AccountRun,
            name: name.encode_utf16().collect(),
            holds: Holds::Value(crate::tools::Stored::TooLong),
            alone: true,
        };
        for on in [false, true] {
            let made = switch::change(&entry, on, std::time::SystemTime::now()).unwrap();
            let Change::SetValue {
                name, value: new, ..
            } = made
            else {
                panic!("only a value is written");
            };
            // The same record, in the test's key.
            let change = Change::SetValue {
                key: key.clone(),
                name: name.clone(),
                value: new.clone(),
            };
            let preview = engine.preview("Test", vec![change]);
            // No restore point is made here; the computer's side asks to go on without one.
            let mut go_on = |_: &SysError| true;
            let report = engine.run(&preview, &mut go_on).unwrap();
            assert_eq!(report.done, [1], "{report:?}");
            let first = if on { 2 } else { 3 };
            assert_eq!((new.kind, new.data.len(), new.data[0]), (3, 12, first));
            assert_eq!(sys.reg_value(key, &name).unwrap(), Some(new));
            let batch = report.batch.unwrap();
            engine
                .undo_change(batch, 1, UndoOptions::default())
                .unwrap();
            assert_eq!(sys.reg_value(key, &name).unwrap(), was, "{name}, on: {on}");
        }
    }
}

/// Nothing outside the tests cleans or deletes for good yet, and no app is removed past the engine:
/// Run Cleaner (#19) is built in steps, and the step that puts it behind its button changes this
/// test. The engine is opened in one place
/// only, `own_changes/door.rs`, and nobody gets there without asking whether the act is closed.
#[test]
fn nothing_starts_a_clean_yet() {
    const STARTS: [&str; 9] = [
        "Engine::open",
        "Change::Clean",
        ".purge(",
        ".purge_batch(",
        ".purge_batch_counted(",
        "deleting_at_once(",
        ".purge_orphaned(",
        "removal::remove",
        "RemovePackageAsync",
    ];
    let starts = |source: &str| STARTS.into_iter().find(|s| source.contains(s));
    assert_eq!(
        starts("let r = engine.purge(kind, now);"),
        Some(".purge("),
        "the search finds one"
    );
    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("folder").flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() && name != "tests" {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") && name != "tests.rs" {
                found.push(path);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(crates).expect("the workspace's crates") {
        let entry = entry.expect("entry");
        let src = entry.path().join("src");
        // The engine itself has them.
        if entry.file_name() != "changes" && src.is_dir() {
            sources(&src, &mut found);
        }
    }
    assert!(found.len() > 20, "{} files", found.len());
    // The plan of a clean names its changes and starts nothing: that one text, in that one file.
    let plan = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cleaning/plan.rs");
    let plan = plan.canonicalize().expect("the plan's source");
    let (mut doors, mut plans, mut removals) = (0, 0, 0);
    for file in found {
        let source = std::fs::read_to_string(&file).expect("source");
        let source = source.replace("\r\n", "\n");
        // This PC's place is taken only by who asks whether the act is closed, and nobody makes one of
        // his own (the tests' two aside).
        let count = |what: &str| source.matches(what).count();
        let asked = count("closed(act), &ONE,") + count("closed(act), &door::ONE,");
        // Whether it is free is only looked at: by the door, in these very lines and no others.
        let look = "\npub fn free() -> bool {\n    free_one(&ONE)\n}\n\n\
                    fn free_one(one: &One) -> bool {\n    one.lock().is_none()\n}\n";
        let looked = usize::from(file.ends_with("app/src/own_changes/door.rs"));
        assert_eq!(count(look), looked, "{}: more than a look", file.display());
        let uses = count("&ONE") + count("door::ONE") + count("ONE.lock(") + count("ONE.open");
        let taken = uses - count(" finish_one(&ONE") - looked;
        assert_eq!(taken, asked, "{}: a way past it", file.display());
        let here = (count("One::new()"), count("Place::take("), asked);
        let wanted = if file.ends_with("app/src/own_changes/door.rs") {
            (2, 2, 1)
        } else if file.ends_with("app/src/own_changes.rs") {
            (1, 1, 1)
        } else {
            (0, 0, 0)
        };
        assert_eq!(here, wanted, "{}: another door", file.display());
        // The door may open the engine, once, and nothing else of the list.
        let source = if file.ends_with("app/src/own_changes/door.rs") {
            doors += 1;
            let named = "#[cfg(any(debug_assertions, feature = \"dev\"))]\n    fn variable(";
            assert!(source.contains(named), "a release knows no test machine");
            let once = "        let (engine, recovery) = Engine::open(system, config)?;\n";
            assert_eq!(source.matches(once).count(), 1);
            source.replacen("Engine::open(", "", 1)
        } else if file.canonicalize().expect("source") == plan {
            plans += 1;
            source.replacen("Change::Clean", "", 1)
        } else if file.ends_with("app/src/win32/changes.rs") {
            // A Store app goes only by the engine's own hand, and by one call to Windows.
            removals += 1;
            source.replacen("removal::remove(&package.id)", "", 1)
        } else if file.ends_with("app/src/win32/apps/removal.rs") {
            removals += 1;
            source.replacen(".RemovePackageAsync(", "", 1)
        } else {
            source
        };
        assert_eq!(starts(&source), None, "{}", file.display());
    }
    assert_eq!((doors, plans), (1, 1), "one door, and one plan");
    assert_eq!(removals, 2, "the engine's removal of an app, and the call");
}

/// Before Windows 10 1809 a read-only mark has to come off before the deletion: it is there again
/// when Windows refuses that one.
#[test]
fn a_folder_that_isnt_deleted_keeps_its_read_only_mark() {
    let s = scratch();
    let folder = s.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("new.txt"), b"new").unwrap();
    let set = |read_only: bool| {
        let mut rights = std::fs::metadata(&folder).unwrap().permissions();
        rights.set_readonly(read_only);
        std::fs::set_permissions(&folder, rights).unwrap();
    };
    let read_only = || std::fs::metadata(&folder).unwrap().permissions().readonly();
    let try_it = || {
        let parts = super::Parts::of(&folder).unwrap();
        let (h, _) = super::open_doomed(|how| super::reach(&parts, how)).unwrap();
        super::mark_deleted_plainly(&h)
    };
    for marked in [true, false] {
        set(marked);
        try_it().unwrap_err();
        assert_eq!(read_only(), marked);
    }
    std::fs::remove_file(folder.join("new.txt")).unwrap();
    set(true);
    try_it().unwrap();
    assert!(!folder.exists());
}
