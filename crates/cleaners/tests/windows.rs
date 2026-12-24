//! Our own definitions for the Windows tab ([`mcl_cleaners::windows`]) on a made-up profile in a
//! temporary folder: what each takes, and what lies beside it and stays.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use mcl_cleaners::{
    Analysis, Env, HardLinks, ItemKind, Links, MemoryRegistry, Options, OwnFolders, RegKey, Target,
    definitions, kinds, real_path,
};

struct OneName;

impl HardLinks for OneName {
    fn of(&self, _: &Path) -> Links {
        Links::One
    }
}

struct Pc {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    env: Env,
}

fn pc() -> Pc {
    let tmp = tempfile::tempdir().unwrap();
    let root = real_path(tmp.path()).unwrap();
    let at = |rel: &str| root.join(rel).display().to_string();
    let env = Env::new()
        .with("SystemDrive", root.display().to_string())
        .with("WinDir", at("Windows"))
        .with("ProgramData", at("ProgramData"))
        .with("Public", at(r"Users\Public"))
        .with("UserProfile", at(r"Users\tester"))
        .with("AppData", at(r"Users\tester\AppData\Roaming"))
        .with("LocalAppData", at(r"Users\tester\AppData\Local"));
    Pc {
        _tmp: tmp,
        root,
        env,
    }
}

impl Pc {
    fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    }

    fn files(&self, rels: &[&str]) -> Vec<PathBuf> {
        let mut all: Vec<PathBuf> = rels.iter().map(|r| self.file(r, b"12345")).collect();
        all.sort();
        all
    }

    /// Analyze of one of the definitions, two months from now: nothing is too recent.
    fn analyze(&self, id: &str, registry: &MemoryRegistry) -> Analysis {
        self.analyze_at(id, registry, SystemTime::now() + 2 * kinds::UNUSED)
    }

    fn analyze_at(&self, id: &str, registry: &MemoryRegistry, now: SystemTime) -> Analysis {
        let id = format!("own/windows/{id}");
        let item = definitions().get(&id).unwrap_or_else(|| panic!("{id}"));
        let own = self.root.join("Mister Cleaner");
        let own = OwnFolders::new(&own, None, [], Arc::new(OneName)).unwrap();
        let options = Options {
            now: Some(now),
            ..Options::default()
        };
        mcl_cleaners::analyze(&[item], &self.env, registry, &own, &options).unwrap()
    }

    fn listed(&self, id: &str) -> Vec<PathBuf> {
        paths(&self.analyze(id, &MemoryRegistry::default()).items[0].targets)
    }
}

/// The files listed; anything else fails.
fn paths(targets: &[Target]) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = targets
        .iter()
        .map(|t| match t {
            Target::File { path, .. } => path.clone(),
            t => panic!("{t:?}"),
        })
        .collect();
    all.sort();
    all
}

#[test]
fn memory_dumps() {
    let pc = pc();
    let takes = pc.files(&[
        r"Windows\MEMORY.DMP",
        r"Windows\Minidump\122426-01.dmp",
        r"Windows\LiveKernelReports\a.dmp",
        r"Windows\LiveKernelReports\WATCHDOG\b.dmp",
    ]);
    pc.files(&[
        r"Windows\other.dmp",
        r"Windows\Minidump\notes.txt",
        r"Users\tester\AppData\Local\CrashDumps\app.exe.1.dmp",
    ]);
    assert_eq!(pc.listed("memory_dumps"), takes);
}

#[test]
fn chkdsk_fragments() {
    let pc = pc();
    let takes = pc.files(&[
        r"FOUND.000\FILE0000.CHK",
        r"found.001\file0001.chk",
        r"FOUND.001\FILE00000002.CHK",
    ]);
    pc.files(&[
        // A folder the disk check saved, with the person's files in it.
        r"FOUND.000\DIR0000.CHK\letter.docx",
        r"FOUND.000\FILE0000.CHK.docx",
        r"FOUND.000\FILEa000.CHK",
        r"FOUND.old\FILE0000.CHK",
        r"FOUND.0000\FILE0000.CHK",
        r"Users\tester\FOUND.000\FILE0000.CHK",
        "FILE0000.CHK",
    ]);
    assert_eq!(pc.listed("chkdsk_fragments"), takes);
}

#[test]
fn old_prefetch_data() {
    let pc = pc();
    let pf = pc.files(&[r"Windows\Prefetch\OLD.EXE-12345678.pf"]);
    pc.files(&[
        r"Windows\Prefetch\Layout.ini",
        r"Windows\Prefetch\AgGlGlobalHistory.db",
        r"Windows\Prefetch\ReadyBoot\Trace1.fx",
        r"Windows\Prefetch\ReadyBoot\Trace1.pf",
    ]);
    let item = definitions().get("own/windows/old_prefetch").unwrap();
    assert_eq!(item.kind, ItemKind::Safe);
    assert!(item.note().is_some());
    let at = |days: u64| {
        let now = SystemTime::now() + Duration::from_secs(days * 24 * 60 * 60);
        let found = pc.analyze_at("old_prefetch", &MemoryRegistry::default(), now);
        (
            paths(&found.items[0].targets),
            found.items[0].skipped.recent,
        )
    };
    assert_eq!(at(29), (vec![], 1));
    assert_eq!(at(31), (pf, 0));
}

#[test]
fn iis_logs() {
    let pc = pc();
    let takes = pc.files(&[
        r"inetpub\logs\LogFiles\W3SVC1\u_ex261224.log",
        r"Windows\System32\LogFiles\HTTPERR\httperr1.log",
    ]);
    pc.files(&[
        r"inetpub\logs\FailedReqLogFiles\W3SVC1\fr000001.xml",
        r"inetpub\wwwroot\site.log",
        r"Windows\System32\LogFiles\WMI\x.log",
    ]);
    assert_eq!(pc.listed("iis_logs"), takes);
}

/// The registry items take their own keys and nothing beside them.
#[test]
fn registry_keys() {
    let pc = pc();
    let explorer = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer";
    let classes = r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\Shell";
    let key = |text: &str| RegKey::parse(text).unwrap();
    let all = [
        ("menu_order", vec![format!(r"{explorer}\MenuOrder")]),
        (
            "folder_windows",
            vec![format!(r"{classes}\BagMRU"), format!(r"{classes}\Bags")],
        ),
        (
            "user_assist",
            [
                "CEBFF5CD-ACE2-4F4F-9178-9926F41749EA",
                "F4E57C4B-2036-45F0-A9AB-443BCFE33D9F",
            ]
            .map(|id| format!(r"{explorer}\UserAssist\{{{id}}}\Count"))
            .into(),
        ),
    ];
    let mut registry = MemoryRegistry::default();
    for id in all.iter().map(|(id, _)| id) {
        assert!(
            pc.analyze(id, &registry).items[0].targets.is_empty(),
            "{id}"
        );
    }
    for path in all.iter().flat_map(|(_, keys)| keys) {
        registry.add_value(&key(path), "a");
    }
    // The places of the desktop's icons, and lists of other items.
    registry.add_value(
        &key(r"HKCU\Software\Microsoft\Windows\Shell\Bags\1\Desktop"),
        "a",
    );
    registry.add_value(&key(&format!(r"{explorer}\RunMRU")), "a");
    for (id, keys) in &all {
        let found = pc.analyze(id, &registry);
        let want: Vec<Target> = keys
            .iter()
            .map(|k| Target::RegistryKey { key: key(k) })
            .collect();
        assert_eq!(found.items[0].targets, want, "{id}");
        assert!(found.items[0].unresolved.is_empty(), "{id}");
        assert_eq!(found.plan(&registry).unwrap().targets, want, "{id}");
    }
}

/// A shortcut to `target` on a fixed drive, in the documented form ([MS-SHLLINK]).
fn shortcut(target: &Path) -> Vec<u8> {
    let mut b = vec![0u8; 0x4C];
    b[0] = 0x4C;
    b[4..20].copy_from_slice(&[1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    b[0x14] = 2;
    let wide = |s: &str| -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    let base = wide(&target.display().to_string());
    let (volume, texts) = (0x24u32, 0x24 + 0x11u32);
    let rest = texts + 1 + base.len() as u32;
    let size = rest + 2;
    for n in [size, 0x24, 1, volume, texts, 0, texts, texts + 1, rest] {
        b.extend(n.to_le_bytes());
    }
    for n in [0x11u32, 3, 7, 0x10] {
        b.extend(n.to_le_bytes());
    }
    b.extend([0, 0]);
    b.extend(base);
    b.extend([0, 0]);
    b
}

#[test]
fn shortcuts_that_lead_nowhere() {
    let pc = pc();
    let gone = shortcut(&pc.root.join(r"Programs\Gone\gone.exe"));
    let there = shortcut(&pc.file(r"Programs\There\there.exe", b"x"));
    let system = shortcut(&pc.root.join(r"Windows\System32\gone.exe"));
    for (id, takes, beside) in [
        (
            "start_menu_shortcuts",
            [
                r"Users\tester\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Old\Old.lnk",
                r"ProgramData\Microsoft\Windows\Start Menu\Programs\Old.lnk",
            ],
            r"ProgramData\Microsoft\Windows\Start Menu\Programs",
        ),
        (
            "desktop_shortcuts",
            [
                r"Users\Public\Desktop\Old.lnk",
                r"Users\tester\Desktop\Old.lnk",
            ],
            r"Users\tester\Desktop",
        ),
    ] {
        let mut dead: Vec<PathBuf> = takes.iter().map(|t| pc.file(t, &gone)).collect();
        dead.sort();
        for (name, bytes) in [
            ("There.lnk", &there[..]),
            ("Windows.lnk", &system),
            ("Broken.lnk", b"x"),
            ("Empty.lnk", b""),
            ("Site.url", &gone),
            ("Letter.docx", &gone),
        ] {
            pc.file(&format!(r"{beside}\{name}"), bytes);
        }
        pc.file(r"Users\tester\Desktop\My folder\Old.lnk", &gone);
        assert_eq!(pc.listed(id), dead, "{id}");
    }

    // The program came back after Analyze: its shortcuts aren't cleaned.
    let registry = MemoryRegistry::default();
    let found = pc.analyze("desktop_shortcuts", &registry);
    assert_eq!(found.plan(&registry).unwrap().targets.len(), 2);
    pc.file(r"Programs\Gone\gone.exe", b"x");
    let plan = found.plan(&registry).unwrap();
    assert!(plan.targets.is_empty(), "{:?}", plan.targets);
    assert_eq!(plan.left_out.len(), 2);
}

/// Plants a junction (`mklink /J`, which needs no privilege), with no console window.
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
}

/// A folder that is a link to a drive that is away: what a shortcut names behind it may only be away
/// too. It isn't listed, and one listed before the link was there isn't cleaned.
#[cfg(windows)]
#[test]
fn a_link_that_leads_nowhere_makes_no_shortcut_dead() {
    let pc = pc();
    let away = pc.root.join("away");
    fs::create_dir(&away).unwrap();
    junction(&pc.root.join("Games"), &away);
    fs::remove_dir(&away).unwrap();
    let behind = shortcut(&pc.root.join(r"Games\x\x.exe"));
    pc.file(r"Users\tester\Desktop\Behind.lnk", &behind);
    assert_eq!(pc.listed("desktop_shortcuts"), Vec::<PathBuf>::new());

    let later = shortcut(&pc.root.join(r"Later\x\x.exe"));
    let dead = pc.file(r"Users\tester\Desktop\Later.lnk", &later);
    let registry = MemoryRegistry::default();
    let found = pc.analyze("desktop_shortcuts", &registry);
    assert_eq!(paths(&found.items[0].targets), [dead]);
    junction(&pc.root.join("Later"), &away);
    let plan = found.plan(&registry).unwrap();
    assert!(plan.targets.is_empty(), "{:?}", plan.targets);
    assert_eq!(plan.left_out.len(), 1);
}

/// The `Path` entry behind such a link stays too.
#[cfg(windows)]
#[test]
fn a_link_that_leads_nowhere_takes_nothing_from_the_path() {
    let pc = pc();
    junction(&pc.root.join("Tools"), &pc.root.join("away"));
    let root = pc.root.display();
    let text = format!(r"{root}\Tools;{root}\Tools\bin;{root}\Gone");
    let list = mcl_cleaners::steps::without_missing(&text, &pc.env);
    assert_eq!(list.gone, [format!(r"{root}\Gone")]);
}
