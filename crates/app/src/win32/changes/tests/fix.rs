//! Fixes of the Registry section (#20) over the real engine and the real registry. On this
//! computer in a key and a folder of the test's own; at the real places, on entries that were
//! planted, only in a test machine, as its ordinary user, without administrator rights:
//!
//! ```text
//! set MCL_FIX_DIR=<a folder of the account's own>
//! set MCL_FIX_DO=fix | again | one | all | list
//! <test binary> win32::changes::tests::fix::vm_fixes_what_was_planted --exact --include-ignored --nocapture
//! ```
//!
//! Each start is a program of its own, so that an undo finds its fix in the journal alone.

use std::path::{Path, PathBuf};
use std::time::Instant;

use mcl_changes::{Config, Engine, Exclusions, NamedValue, RunProgress, Side};
use mcl_registry::{Check, Entry, Finding, Listed, Pc, There, Unread, backup, scan};

use super::apps::in_a_test_machine;
use super::*;
use crate::cleaning::clean::{Fate, Moment};
use crate::registry::fix::work::{self, With};
use crate::registry::fix::{Became, Fixed, Order, Why, name};
use crate::registry::save;
use crate::win32::leftovers::ThisRegistry;

const CV: &str = r"Software\Microsoft\Windows\CurrentVersion";

/// This PC with the account's keys below a test's own key, and no key of everyone's.
struct Below(RegKey);

impl Below {
    fn key(&self, key: &RegKey) -> Option<RegKey> {
        (key.root == RegRoot::CurrentUser).then(|| self.0.child(&key.path))
    }
}

impl Pc for Below {
    fn two_views(&self) -> bool {
        ThisRegistry.two_views()
    }
    fn windows(&self) -> Option<String> {
        ThisRegistry.windows()
    }
    fn expand(&self, text: &str) -> String {
        ThisRegistry.expand(text)
    }
    fn account_classes(&self) -> Result<RegKey, Unread> {
        // Below the test's key it is a plain key.
        Ok(RegKey::new(RegRoot::CurrentUser, r"Software\Classes"))
    }
    fn roams(&self) -> bool {
        false
    }
    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        self.key(key)
            .map_or(Ok(Listed::default()), |k| ThisRegistry.values(&k))
    }
    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        self.key(key)
            .map_or(Ok(Listed::default()), |k| ThisRegistry.keys(&k))
    }
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        self.key(key)
            .map_or(Ok(false), |k| ThisRegistry.key_exists(&k))
    }
    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        self.key(key).map_or(Ok(None), |k| ThisRegistry.tree(&k))
    }
    fn at(&self, path: &str) -> There {
        ThisRegistry.at(path)
    }
    fn program(&self, command: &str) -> There {
        ThisRegistry.program(command)
    }
}

/// The person's own engine with its folder below `top`. None: this program has administrator
/// rights it could do without, and the engine refuses those.
fn open(top: &Path) -> Option<Engine<Win32System>> {
    let sys = Win32System::with_person_top(top);
    if sys.raised().unwrap() {
        assert!(std::env::var_os("CI").is_none(), "not checked in CI");
        eprintln!("not checked: run it without administrator rights");
        return None;
    }
    let config = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: top.join("changes"),
        protected_paths: vec![top.to_owned()],
        protected_keys: Vec::new(),
    };
    Some(Engine::open(sys, config).unwrap().0)
}

fn fix(
    engine: &mut Engine<Win32System>,
    order: &Order,
    file: Option<&str>,
    on: &mut dyn FnMut(usize),
) -> Fixed {
    let with = With {
        pc: &ThisRegistry,
        exclusions: Exclusions::default(),
        file,
        progress: &RunProgress::default(),
        now: &Instant::now,
        on,
    };
    work::fix(engine, order, with)
}

/// The backup file of `order` in `folder`, as a fix writes it.
fn back_up(folder: &Path, order: &Order) -> PathBuf {
    let all: Vec<&Entry> = order.entries().iter().map(|f| &f.entry).collect();
    let bytes = backup::file(&all, &["Mister Cleaner"]).unwrap();
    save::backup(folder, "mistercleaner_test", &bytes).unwrap()
}

/// Windows' own tool reads the file in.
fn import(file: &Path) {
    use std::os::windows::process::CommandExt;
    let mut reg = std::process::Command::new("reg.exe");
    // Without a console window.
    let reg = reg.arg("import").arg(file).creation_flags(0x0800_0000);
    let out = reg.output().unwrap();
    assert!(out.status.success(), "{out:?}");
}

/// Names, types and bytes, in the order of the names: what a `.reg` file has a place for.
fn plain(tree: &RegTree, at: &str, out: &mut Vec<String>) {
    out.push(at.to_owned());
    let mut values: Vec<_> = tree.values.iter().collect();
    values.sort_by(|a, b| a.name.cmp(&b.name));
    for v in values {
        out.push(format!("{at} | {} = {:?}", v.name, v.value));
    }
    let mut keys: Vec<_> = tree.subkeys.iter().collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name));
    for k in keys {
        plain(k, &format!(r"{at}\{}", k.name), out);
    }
}

fn read(key: &RegKey) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(tree) = ThisRegistry.tree(key).unwrap() {
        plain(&tree, "", &mut out);
    }
    out
}

/// Leftovers of every kind an account has are found, saved to a file, taken out, and put back
/// exactly: by Undo in a program started later, and by Windows from the file.
#[test]
fn a_fix_of_the_real_registry_comes_back_exactly() {
    let s = scratch();
    let test = TestKey::new();
    let root = &test.0;
    let gone = s.path().join("Gone Boat");
    let gone = gone.to_str().unwrap();
    let mut sys = Win32System::new();
    let mut put = |key: &str, name: &str, value: RegValue| {
        sys.reg_set_value(&root.child(key), name, &value).unwrap();
    };
    let sz = |text: String| RegValue::sz(&text);
    put(
        &format!(r"{CV}\Run"),
        "Boat",
        sz(format!(r#""{gone}\a.exe" /x"#)),
    );
    let boat = format!(r"{CV}\Uninstall\Boat");
    put(&boat, "DisplayName", sz("Boat".into()));
    put(&boat, "UninstallString", sz(format!(r#""{gone}\un.exe""#)));
    put(&boat, "InstallLocation", sz(gone.to_owned()));
    let raw = |kind, data: &[u8]| RegValue {
        kind,
        data: data.to_vec(),
    };
    put(&boat, "", raw(3, &[]));
    put(&boat, "odd", raw(0x1234, &[1, 2, 3]));
    put(&boat, r"a\b", raw(7, &[65, 0, 0, 0, 0, 0]));
    put(
        &format!(r"{boat}\Parts\[1]"),
        "n",
        RegValue::qword(u64::MAX),
    );
    let cache = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    let shown = format!(r"{gone}\a.exe.FriendlyAppName");
    put(cache, &shown, sz("Größe 船".into()));
    // What stays beside them.
    put(
        &format!(r"{CV}\Run"),
        "Kept",
        sz(r#""C:\Windows\explorer.exe""#.into()),
    );

    let report = scan(&Below(root.clone()), &Check::ALL, &mut |_| true);
    let own = report.findings.into_iter().map(|mut f| {
        let (Entry::Value { key, .. } | Entry::Key { key, .. }) = &mut f.entry;
        *key = root.child(&key.path);
        f
    });
    let (order, _) = Order::of(own);
    assert_eq!(order.entries().len(), 3, "{order:?}");
    let before = read(root);
    let whole = ThisRegistry.tree(root).unwrap();

    let file = back_up(s.path(), &order);
    let Some(mut engine) = open(s.path()) else {
        return;
    };
    let fixed = fix(&mut engine, &order, Some("copy.reg"), &mut |_| {});
    assert_eq!(fixed.became, [Became::Fixed; 3]);
    let after = read(root);
    assert!(!after.iter().any(|l| l.contains("Boat")), "{after:#?}");
    assert!(after.iter().any(|l| l.contains("| Kept")), "{after:#?}");
    drop(engine);

    let mut engine = open(s.path()).unwrap();
    let past = work::past(&engine, &|_| Moment::default());
    assert_eq!((past.len(), past[0].registry), (1, 3));
    assert_eq!(
        work::backup_of(&engine, fixed.run).as_deref(),
        Some("copy.reg")
    );
    let one = work::undo(&mut engine, &ThisRegistry, fixed.run, Some(&[0]));
    assert_eq!((one.back, one.out), (1, vec![]));
    let rest = work::undo(&mut engine, &ThisRegistry, fixed.run, None);
    assert_eq!((rest.back, rest.out), (2, vec![]));
    assert_eq!(read(root), before);
    // The access rights too.
    assert_eq!(ThisRegistry.tree(root).unwrap(), whole);

    // Once more, and back from the file this time.
    let fixed = fix(&mut engine, &order, None, &mut |_| {});
    assert_eq!(fixed.became, [Became::Fixed; 3]);
    import(&file);
    assert_eq!(read(root), before);
    // Now each is as it was already: the undo writes nothing, and calls them back.
    let back = work::undo(&mut engine, &ThisRegistry, fixed.run, None);
    assert_eq!((back.back, back.out), (3, vec![]));
    assert_eq!(read(root), before);
}

/// Only what was planted: its name or data says "boat".
fn planted(finding: &Finding) -> bool {
    let text = format!("{} {}", name(&finding.entry), finding.data);
    text.to_lowercase().contains("boat")
}

fn became(b: Became) -> &'static str {
    match b {
        Became::Fixed => "fixed",
        Became::Partly => "partly",
        Became::Gone => "gone",
        Became::Left(Why::Changed) => "changed",
        Became::Left(Why::NoWayBack) => "no way back",
        Became::Left(_) => "left",
        Became::NotReached => "not reached",
    }
}

#[test]
#[ignore = "takes entries out of the account's own registry: only in a test machine"]
fn vm_fixes_what_was_planted() {
    in_a_test_machine();
    let folder = std::env::var_os("MCL_FIX_DIR").expect("a folder for the journal");
    let folder = PathBuf::from(folder);
    let what = std::env::var("MCL_FIX_DO").expect("what to do");
    let mut engine = open(&folder).expect("without administrator rights");
    let newest = work::past(&engine, &|_| Moment::default())
        .first()
        .map(|p| p.clean);
    match what.as_str() {
        "fix" | "again" => {
            let report = scan(&ThisRegistry, &Check::ALL, &mut |_| true);
            let (order, everyones) = Order::of(report.findings.into_iter().filter(planted));
            println!("EVERYONES\t{everyones}");
            let file = back_up(&folder, &order);
            println!("FILE\t{}", file.display());
            // What a program does between the scan and the fix.
            let mut meddle = what == "fix";
            let mut on = |_| {
                if std::mem::take(&mut meddle) {
                    std::fs::write(folder.join("back.exe"), b"boat").unwrap();
                    let run = RegKey::new(RegRoot::CurrentUser, &format!(r"{CV}\Run"));
                    let text = RegValue::sz(r"C:\Program Files\Paper Boat\other.exe");
                    let mut sys = Win32System::new();
                    sys.reg_set_value(&run, "Paper Boat Changed", &text)
                        .unwrap();
                }
            };
            let name_of = file.file_name().unwrap().to_str();
            let fixed = fix(&mut engine, &order, name_of, &mut on);
            for (f, b) in order.entries().iter().zip(&fixed.became) {
                println!("ENTRY\t{}\t{}", became(*b), name(&f.entry));
            }
            println!("RUN\t{}\t{:?}", fixed.run, fixed.ended);
        }
        "one" | "all" => {
            let run = newest.expect("a fix");
            let only: Option<&[usize]> = (what == "one").then_some(&[0]);
            let back = work::undo(&mut engine, &ThisRegistry, run, only);
            println!("BACK\t{}\t{}", run, back.back);
            for (name, why) in back.out {
                println!("OUT\t{why:?}\t{name}");
            }
        }
        "list" => {}
        other => panic!("{other}?"),
    }
    for p in work::past(&engine, &|_| Moment::default()) {
        println!("PAST\t{}\t{}\t{:?}", p.clean, p.registry, p.state);
        for f in work::entries(&engine, p.clean) {
            let fate = match f.fate {
                Fate::Kept => "kept",
                Fate::Deleted => "deleted",
                Fate::Back => "back",
                other => panic!("{other:?}: no fate of a fix"),
            };
            println!("HELD\t{}\t{fate}\t{}\t{:?}", p.clean, f.path, f.value);
        }
    }
    println!("END");
}
