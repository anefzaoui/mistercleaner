//! Every rule on a made-up PC: what is listed, and every known false alarm that must not be.

use mcl_changes::{Change, RegKey, RegValue, RegView};

use crate::fake::{FakePc, hkcu, hklm};
use crate::{Again, Check, Doubt, Finding, Report, again, scan};

const GONE: &str = r"C:\Program Files\Gone\gone.exe";

fn current(name: &str) -> String {
    format!(r"Software\Microsoft\Windows\CurrentVersion\{name}")
}

fn all(pc: &FakePc) -> Report {
    scan(pc, &Check::ALL, &mut |_| true)
}

fn found(pc: &FakePc) -> Vec<Finding> {
    let report = all(pc);
    assert!(report.unread.is_empty(), "{:?}", report.unread);
    report.findings
}

/// What is found on a PC with only this value.
fn with_value(key: &RegKey, name: &str, value: RegValue) -> Vec<Finding> {
    let mut pc = FakePc::default();
    pc.value(key, name, value);
    found(&pc)
}

fn dlls() -> RegKey {
    hklm(&current("SharedDLLs"))
}

/// The doubt about the one finding.
fn doubt(findings: &[Finding]) -> Option<Doubt> {
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].proven(), findings[0].doubt.is_none());
    findings[0].doubt
}

#[test]
fn a_clean_pc_has_nothing() {
    let report = all(&FakePc::default());
    assert_eq!(report, Report::default());
}

#[test]
fn a_counter_for_a_library_that_is_gone() {
    let one = || RegValue::dword(1);
    let dll = r"C:\Program Files\Gone\a.dll";
    let findings = with_value(&dlls(), dll, one());
    assert_eq!(doubt(&findings), None);
    assert_eq!(findings[0].check, Check::SharedDlls);
    assert_eq!(findings[0].data, dll);
    assert!(findings[0].everyones());
    let change = Change::DeleteValue {
        key: dlls(),
        name: dll.to_owned(),
    };
    assert_eq!(findings[0].change(), change);

    let wide = dlls().in_view(RegView::Bits32);
    assert_eq!(doubt(&with_value(&wide, dll, one())), None);

    for (name, value, why) in [
        (r"C:\Windows\System32\rundll32.exe", one(), "it is there"),
        ("gone.dll", one(), "no whole path"),
        (r"\\server\share\gone.dll", one(), "another computer"),
        (r"%NOBODY%\gone.dll", one(), "a variable nobody knows"),
        (dll, RegValue::sz("1"), "no counter"),
    ] {
        assert_eq!(with_value(&dlls(), name, value), [], "{why}");
    }
}

#[test]
fn a_file_that_cant_be_looked_at_is_never_missing() {
    let mut pc = FakePc::default();
    pc.cant_look(r"C:\Program Files\Closed");
    pc.cant_look("E:");
    for path in [r"C:\Program Files\Closed\a.exe", r"E:\Gone\a.exe"] {
        pc.value(&dlls(), path, RegValue::dword(1));
        pc.value(&hkcu(&current("Run")), path, RegValue::sz(path));
        let entry = hkcu(&current("App Paths")).child(&path.replace('\\', "_"));
        pc.value(&entry, "", RegValue::sz(path));
        let entry = hkcu(&current("Uninstall")).child(&path.replace('\\', "_"));
        pc.value(&entry, "DisplayName", RegValue::sz("A"));
        pc.value(&entry, "UninstallString", RegValue::sz(path));
    }
    assert_eq!(found(&pc), []);
}

#[test]
fn what_isnt_ticked_at_first() {
    for (path, why) in [
        (r"C:\Windows\System32\gone.dll", Doubt::Windows),
        (r"c:/windows/gone.dll", Doubt::Windows),
        (r"C:\Program Files\WindowsApps\A\a.dll", Doubt::Windows),
        (
            r"C:\Program Files (x86)\Common Files\Microsoft Shared\a.dll",
            Doubt::Windows,
        ),
        (r"D:\Gone\a.dll", Doubt::OtherDrive),
        (r"C:\GONE~1\a.dll", Doubt::OddPath),
        (r"C:\Gone\..\Windows\a.dll", Doubt::OddPath),
    ] {
        let findings = with_value(&dlls(), path, RegValue::dword(1));
        assert_eq!(doubt(&findings), Some(why), "{path}");
    }
    let mut pc = FakePc::default();
    pc.no_windows = true;
    pc.value(&dlls(), r"C:\Gone\a.dll", RegValue::dword(1));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::Windows), "not known");
}

#[test]
fn both_folders_a_32_bit_program_can_mean() {
    let cases = [
        (r"C:\Windows\System32\a.dll", r"C:\Windows\SysWOW64\a.dll"),
        (r"%ProgramFiles%\A\a.dll", r"C:\Program Files (x86)\A\a.dll"),
    ];
    for (written, real) in cases {
        let mut pc = FakePc::default();
        pc.value(&dlls(), written, RegValue::dword(1));
        assert_eq!(found(&pc).len(), 1, "{written}: in neither");
        pc.put(real);
        assert_eq!(found(&pc), [], "{written}: in the other");
        pc.one_view = true;
        assert_eq!(found(&pc).len(), 1, "32-bit Windows has only one");
    }
}

#[test]
fn an_extension_whose_type_is_gone() {
    let classes = r"Software\Classes";
    for (mine, other) in [
        (hkcu(classes), hklm(classes)),
        (hklm(classes), hkcu(classes)),
    ] {
        let ext = mine.child(".gone");
        let base = || {
            let mut pc = FakePc::default();
            pc.value(&ext, "", RegValue::sz("Gone.File"));
            pc
        };
        let findings = found(&base());
        assert_eq!(doubt(&findings), Some(Doubt::Harmless), "never ticked");
        assert_eq!(findings[0].data, ".gone (Gone.File)");
        assert_eq!(findings[0].change(), Change::DeleteKey { key: ext.clone() });

        type Step<'a> = &'a dyn Fn(&mut FakePc);
        let steps: [(&str, Step); 7] = [
            ("the type is there", &|pc| pc.key(&mine.child("Gone.File"))),
            ("it is there for the other", &|pc| {
                pc.key(&other.child("Gone.File"))
            }),
            ("the other has this extension", &|pc| {
                pc.key(&other.child(".gone"))
            }),
            ("it says more", &|pc| {
                pc.value(&ext, "PerceivedType", RegValue::sz("text"))
            }),
            ("something is under it", &|pc| {
                pc.key(&ext.child("OpenWithProgids"))
            }),
            ("no type", &|pc| pc.value(&ext, "", RegValue::sz(""))),
            ("a type with a path", &|pc| {
                pc.value(&ext, "", RegValue::sz(r"A\B"))
            }),
        ];
        for (why, step) in steps {
            let mut pc = base();
            step(&mut pc);
            assert_eq!(found(&pc), [], "{why}");
        }
    }
    let mut pc = FakePc::default();
    pc.value(&hkcu(classes).child("Gone"), "", RegValue::sz("A.B"));
    assert_eq!(found(&pc), [], "no extension");
}

fn app() -> RegKey {
    hklm(&current("Uninstall")).child("Gone")
}

fn with_app() -> FakePc {
    let mut pc = FakePc::default();
    let uninstall = r#""C:\Program Files\Gone\uninst.exe" /S"#;
    pc.value(&app(), "DisplayName", RegValue::sz("Gone 1.0"));
    pc.value(&app(), "UninstallString", RegValue::sz(uninstall));
    pc
}

#[test]
fn an_uninstall_entry_with_nothing_left() {
    let findings = found(&with_app());
    assert_eq!(doubt(&findings), None);
    assert_eq!(findings[0].data, "Gone 1.0");

    // More that is gone, or empty, changes nothing.
    let mut pc = with_app();
    for (name, text) in [
        ("InstallLocation", r#""C:\Program Files\Gone\""#),
        ("DisplayIcon", r"C:\Program Files\Gone\gone.exe,0"),
        (
            "QuietUninstallString",
            r"C:\Program Files\Gone\uninst.exe /S",
        ),
        ("ModifyPath", ""),
    ] {
        pc.value(&app(), name, RegValue::sz(text));
    }
    pc.value(&app(), "SystemComponent", RegValue::dword(0));
    assert_eq!(doubt(&found(&pc)), None);

    pc.key(&app().child("Data"));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::InUse));
}

#[test]
fn an_uninstall_entry_that_stays() {
    let text = RegValue::sz;
    let there = r"C:\Program Files\Here\here.exe";
    for (name, value) in [
        ("SystemComponent", RegValue::dword(1)),
        ("WindowsInstaller", RegValue::dword(1)),
        ("WindowsInstaller", text("yes")),
        ("ParentKeyName", text("Office")),
        ("ParentDisplayName", text("Office")),
        ("ReleaseType", text("Update")),
        ("DisplayName", text("")),
        ("UninstallString", text("")),
        ("UninstallString", text(there)),
        ("uninstallstring", text("MsiExec.exe /X{0}")),
        ("InstallLocation", text(r"C:\Program Files\Here")),
        ("InstallLocation", RegValue::dword(1)),
        ("DisplayIcon", text(&format!("{there},0"))),
        ("DisplayIcon", text("here.exe")),
        ("QuietUninstallString", text(there)),
        ("ModifyPath", text(there)),
    ] {
        let mut pc = with_app();
        pc.put(there);
        // Names are the same in any case.
        let same = ["DisplayName", "UninstallString"]
            .into_iter()
            .find(|n| n.eq_ignore_ascii_case(name));
        pc.value(&app(), same.unwrap_or(name), value.clone());
        assert_eq!(found(&pc), [], "{name}: {value:?}");
    }

    let mut pc = with_app();
    pc.put(r"C:\Program Files\Gone\data.txt");
    assert_eq!(found(&pc), [], "its folder is still there");

    let mut pc = FakePc::default();
    let product = hklm(&current("Uninstall")).child("{00000000-0000-0000-0000-00000000000A}");
    pc.value(&product, "DisplayName", RegValue::sz("A"));
    pc.value(&product, "UninstallString", RegValue::sz(GONE));
    assert_eq!(found(&pc), [], "Windows Installer's own");

    let mut pc = FakePc::default();
    pc.value(&app(), "DisplayName", RegValue::sz("A"));
    pc.value(&app(), "UninstallString", RegValue::sz(r"C:\gone.exe"));
    assert_eq!(found(&pc), [], "no folder to look at");
}

#[test]
fn a_program_name_that_leads_nowhere() {
    let entry = hklm(&current("App Paths")).child("gone.exe");
    for path in [GONE.to_owned(), format!("\"{GONE}\"")] {
        let findings = with_value(&entry, "", RegValue::sz(&path));
        assert_eq!(doubt(&findings), None);
        assert_eq!(findings[0].data, GONE);
    }
    assert_eq!(
        with_value(&entry, "Path", RegValue::sz(r"C:\Gone")),
        [],
        "it only adds a folder"
    );

    let mut pc = FakePc::default();
    let bare = GONE.trim_end_matches(".exe");
    pc.value(&entry, "", RegValue::sz(bare));
    assert_eq!(found(&pc).len(), 1);
    pc.put(GONE);
    assert_eq!(found(&pc), [], "the ending isn't written");

    for (name, value, why) in [
        ("Path", r"C:\Gone;C:\Program Files", Some(Doubt::InUse)),
        ("Path", r"C:\Gone;", None),
        ("DropTarget", "{0}", Some(Doubt::InUse)),
    ] {
        let mut pc = FakePc::default();
        pc.value(&entry, "", RegValue::sz(GONE));
        pc.value(&entry, name, RegValue::sz(value));
        assert_eq!(doubt(&found(&pc)), why, "{name}={value}");
    }
}

#[test]
fn a_program_started_at_sign_in_that_is_gone() {
    let run = hkcu(&current("Run"));
    for command in [
        format!("\"{GONE}\" /quiet"),
        format!("{GONE} /quiet"),
        r"C:\Windows\System32\rundll32.exe C:\Gone\a.dll,Start".to_owned(),
    ] {
        let findings = with_value(&run, "Gone", RegValue::sz(&command));
        assert_eq!(findings.len(), 1, "{command}");
        assert_eq!(findings[0].data, command);
        assert!(!findings[0].everyones());
    }
    let command = format!("\"{GONE}\" /quiet");
    assert_eq!(doubt(&with_value(&run, "", RegValue::sz(&command))), None);

    for (command, why) in [
        (
            r"C:\Windows\System32\rundll32.exe C:\Program Files,x",
            "there",
        ),
        ("gone.exe /x", "Windows would look for it"),
        (r"C:\Gone\a b", "no telling where the program ends"),
        ("", "empty"),
    ] {
        assert_eq!(with_value(&run, "A", RegValue::sz(command)), [], "{why}");
    }
    let once = hkcu(&current("RunOnce"));
    let value = RegValue::sz(GONE);
    assert_eq!(with_value(&once, "A", value), [], "RunOnce is never read");
}

#[test]
fn a_kept_program_name() {
    let cache = hkcu(r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache");
    let name = RegValue::sz("Gone");
    for end in ["", ".FriendlyAppName", ".ApplicationCompany"] {
        let findings = with_value(&cache, &format!("{GONE}{end}"), name.clone());
        assert_eq!(doubt(&findings), None, "{end}");
        assert_eq!(findings[0].data, GONE);
    }
    for other in ["LangID", "@shell32.dll,-1", "@C:\\Gone\\a.dll,-1"] {
        assert_eq!(with_value(&cache, other, name.clone()), [], "{other}");
    }
}

#[test]
fn what_couldnt_be_read_is_said() {
    let mut pc = with_app();
    let run = hkcu(&current("Run"));
    pc.cant_read(&run);
    pc.odd_name(&dlls());
    pc.too_many(&dlls());
    pc.key(&app().child("Closed"));
    pc.cant_read(&app().child("Closed"));
    let report = all(&pc);
    assert_eq!(report.findings, []);
    assert_eq!(report.unread, [app(), run]);
    assert_eq!((report.odd, report.cut), (1, vec![dlls()]));

    // An extension isn't judged when the other place can't be asked.
    let mut pc = FakePc::default();
    let ext = hkcu(r"Software\Classes\.gone");
    pc.value(&ext, "", RegValue::sz("Gone.File"));
    pc.cant_read(&hklm(r"Software\Classes\Gone.File"));
    let report = all(&pc);
    assert_eq!((report.findings, report.unread), (vec![], vec![ext]));
}

#[test]
fn a_scan_says_how_far_it_is_and_stops() {
    let mut pc = FakePc::default();
    for n in 0..5 {
        let dll = format!(r"C:\Gone\{n}.dll");
        pc.value(&dlls(), &dll, RegValue::dword(1));
    }
    let mut heard = Vec::new();
    let report = scan(&pc, &[Check::SharedDlls], &mut |p| {
        heard.push((p.done, p.of));
        p.done < 2
    });
    assert_eq!(heard, [(0, 5), (1, 5), (2, 5)]);
    assert!(report.stopped);
    assert_eq!(report.findings.len(), 2);

    let only = scan(&pc, &[Check::Startup], &mut |_| true);
    assert_eq!(only, Report::default(), "only what was asked for");
}

#[test]
fn a_finding_is_judged_again() {
    let mut pc = with_app();
    pc.value(&dlls(), r"C:\Gone\a.dll", RegValue::dword(1));
    let findings = found(&pc);
    let [dll, entry] = findings.as_slice() else {
        panic!("{findings:?}");
    };
    assert_eq!(again(&pc, dll), Again::Same);
    assert_eq!(again(&pc, entry), Again::Same);

    pc.value(&app(), "Comments", RegValue::sz("new"));
    assert_eq!(again(&pc, entry), Again::Changed, "another content");
    pc.value(&dlls(), r"C:\Gone\a.dll", RegValue::dword(2));
    assert_eq!(again(&pc, dll), Again::Changed, "another count");

    let mut pc = with_app();
    pc.value(&dlls(), r"C:\Gone\a.dll", RegValue::dword(1));
    pc.put(r"C:\Gone\a.dll");
    pc.put(r"C:\Program Files\Gone\uninst.exe");
    assert_eq!(again(&pc, dll), Again::Changed, "the file is back");
    assert_eq!(again(&pc, entry), Again::Changed, "the program is back");

    pc.remove(&app());
    pc.remove(&dlls());
    assert_eq!(again(&pc, entry), Again::Gone);
    assert_eq!(again(&pc, dll), Again::Gone);
    pc.odd_name(&dlls());
    assert_eq!(again(&pc, dll), Again::Unread, "it may be the odd one");
    pc.cant_read(&app());
    assert_eq!(again(&pc, entry), Again::Unread);
}
