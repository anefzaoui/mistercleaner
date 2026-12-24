//! Every rule on a made-up PC: what is listed, and every known false alarm that must not be.

use mcl_changes::{Change, RegKey, RegValue, RegView};

use crate::fake::{FakePc, hkcu, hklm};
use crate::{Again, Check, Doubt, Finding, Pc, Report, Unread, again, real_key, scan};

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
    pc.windows = None;
    pc.value(&dlls(), r"C:\Gone\a.dll", RegValue::dword(1));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::Windows), "not known");

    // Windows can be in a folder of any name.
    let mut pc = FakePc::default();
    pc.windows = Some(r"C:\WINNT".to_owned());
    pc.value(&dlls(), r"C:\WINNT\a.dll", RegValue::dword(1));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::Windows), "its own folder");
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
    let folder = RegValue::sz(r"C:\Program Files\Gone");
    pc.value(&app(), "InstallLocation", folder);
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
        ("DisplayIcon", text(&format!("{there},0"))),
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
        ("DropTarget", "{0}", Some(Doubt::NotUnderstood)),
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
        ("", "empty"),
    ] {
        assert_eq!(with_value(&run, "A", RegValue::sz(command)), [], "{why}");
    }
    let once = hkcu(&current("RunOnce"));
    let value = RegValue::sz(GONE);
    assert_eq!(with_value(&once, "A", value), [], "RunOnce is never read");
}

/// Windows can start `sync.cmd` for `sync`, which isn't asked for.
#[test]
fn a_program_without_its_ending_isnt_ticked() {
    for path in [r"C:\Tools\sync", r"C:\Tools\sync.v2", r"C:\Tools.exe\sync"] {
        for written in [path.to_owned(), format!("\"{path}\"")] {
            let run = with_value(&hkcu(&current("Run")), "A", RegValue::sz(&written));
            assert_eq!(doubt(&run), Some(Doubt::NotUnderstood), "{written}");
            let name = app_paths(hklm, &written);
            assert_eq!(doubt(&name), Some(Doubt::NotUnderstood), "{written}");
        }
    }
    for end in ["exe", "COM", "bat", "cmd", "scr", "pif", "lnk", "msc"] {
        let path = format!(r"C:\Tools\sync.{end}");
        let run = with_value(&hkcu(&current("Run")), "A", RegValue::sz(&path));
        assert_eq!(doubt(&run), None, "{path}");
        assert_eq!(doubt(&app_paths(hklm, &path)), None, "{path}");
    }
}

/// Without quotes a program can end at every blank, and Windows tries more than `.exe` there.
#[test]
fn a_blank_can_be_the_end_of_a_program_without_its_ending() {
    let command = r"C:\Tools\sync job.exe";
    let doubts = |there: Option<String>, command: &str| {
        let mut pc = FakePc::default();
        there.iter().for_each(|file| pc.put(file));
        pc.value(&hkcu(&current("Run")), "A", RegValue::sz(command));
        let name = hklm(&current("App Paths")).child("a.exe");
        pc.value(&name, "", RegValue::sz(command));
        let doubts: Vec<_> = found(&pc).iter().map(|f| (f.check, f.doubt)).collect();
        doubts
    };
    let both = |doubt| vec![(Check::AppPaths, doubt), (Check::Startup, doubt)];
    for end in ["com", "bat", "cmd", "lnk", "pif"] {
        let there = Some(format!(r"C:\Tools\sync.{end}"));
        let unclear = both(Some(Doubt::NotUnderstood));
        assert_eq!(doubts(there, command), unclear, "sync.{end}");
    }
    // A blank alone is no doubt.
    for (there, command) in [
        (None, command),
        (Some(r"C:\Tools\other.cmd".to_owned()), command),
        (None, r"C:\Program Files\Gone Away\gone.exe"),
    ] {
        assert_eq!(doubts(there, command), both(None), "{command}");
    }
    let run = with_value(
        &hkcu(&current("Run")),
        "A",
        RegValue::sz(r"C:\Program Files\Gone\gone.exe /quiet"),
    );
    assert_eq!(doubt(&run), None, "arguments");
}

/// This program knows such a variable as it was at its start; Windows may have another by now.
#[test]
fn a_path_with_another_variable_isnt_ticked() {
    let run = hkcu(&current("Run"));
    let expand = |text: &str| RegValue {
        kind: RegValue::EXPAND_SZ,
        ..RegValue::sz(text)
    };
    for (path, why) in [
        (r"%TOOLS%\a.exe", Some(Doubt::NotUnderstood)),
        (r"%ProgramFiles%\%TOOL%\a.exe", Some(Doubt::NotUnderstood)),
        (r"%ProgramFiles%\Gone\a.exe", None),
        (r"%programdata%\Gone\a.exe", None),
    ] {
        let mut pc = FakePc::default();
        pc.variable("TOOLS", r"C:\Old Tools");
        pc.variable("TOOL", "Tool");
        pc.variable("ProgramData", r"C:\ProgramData");
        pc.value(&run, "A", expand(path));
        assert_eq!(doubt(&found(&pc)), why, "{path}");
    }
}

/// An entry that goes with the account to other PCs can lead to a program there. The kept names
/// don't go with it, and everyone's entries are this PC's.
#[test]
fn with_a_roaming_profile_the_accounts_own_entries_arent_ticked() {
    let cache = hkcu(r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache");
    let mut pc = with_app();
    let gone = RegValue::sz(GONE);
    for root in [hkcu, hklm] {
        pc.value(&root(&current("Run")), "Gone", gone.clone());
        let name = root(&current("App Paths")).child("gone.exe");
        pc.value(&name, "", gone.clone());
    }
    let mine = hkcu(&current("Uninstall")).child("Mine");
    let folder = RegValue::sz(r"C:\Program Files\Gone");
    pc.value(&mine, "DisplayName", RegValue::sz("Mine"));
    pc.value(&mine, "UninstallString", gone.clone());
    pc.value(&mine, "InstallLocation", folder);
    pc.value(&cache, GONE, RegValue::sz("Gone"));
    let findings = found(&pc);
    assert_eq!(findings.len(), 7, "{findings:?}");
    assert!(findings.iter().all(Finding::proven), "{findings:?}");

    pc.roams = true;
    let findings = found(&pc);
    assert_eq!(findings.len(), 7);
    for f in &findings {
        let goes_along = !f.everyones() && f.check != Check::MuiCache;
        let want = goes_along.then_some(Doubt::Roaming);
        assert_eq!(f.doubt, want, "{f:?}");
    }
}

/// `HKCU\Software\Classes` is a link on every Windows, and no link is followed: what is in it is
/// read under its own name, and found, told and fixed under the one people know.
#[test]
fn the_accounts_classes_are_read_past_windows_own_link() {
    let mut pc = FakePc::default();
    let ext = hkcu(r"Software\Classes\.gone");
    pc.value(&ext, "", RegValue::sz("Gone.File"));
    assert_eq!(pc.tree(&ext), Err(Unread), "as Windows' link is refused");
    assert_eq!(pc.key_exists(&hkcu(r"software\classes")), Err(Unread));

    let findings = found(&pc);
    assert_eq!(doubt(&findings), Some(Doubt::Harmless));
    assert_eq!(findings[0].entry.key(), &ext);
    assert_eq!(findings[0].change(), Change::DeleteKey { key: ext.clone() });
    assert_eq!(again(&pc, &findings[0]), Again::Same);
    pc.remove(&ext);
    assert_eq!(again(&pc, &findings[0]), Again::Gone);

    let classes = pc.account_classes().unwrap();
    for (key, real) in [
        (hkcu(r"Software\Classes"), classes.clone()),
        (hkcu(r"SOFTWARE\classes\.a\b"), classes.child(r".a\b")),
        (hkcu(r"Software\Classes2"), hkcu(r"Software\Classes2")),
        (hkcu("Software"), hkcu("Software")),
        (hklm(r"Software\Classes\.a"), hklm(r"Software\Classes\.a")),
    ] {
        assert_eq!(real_key(&pc, &key), Ok(real), "{key}");
    }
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

/// An uninstall entry of `values` alone, on a PC with `there`.
fn entry(values: &[(&str, RegValue)], there: &[&str]) -> Vec<Finding> {
    let mut pc = FakePc::default();
    there.iter().for_each(|path| pc.put(path));
    pc.value(&app(), "DisplayName", RegValue::sz("Gone"));
    for (name, value) in values {
        pc.value(&app(), name, value.clone());
    }
    found(&pc)
}

/// A proven entry with `value` added.
fn proven_and(name: &str, value: RegValue, there: &[&str]) -> Vec<Finding> {
    let gone = RegValue::sz(r"C:\Program Files\Gone\uninst.exe");
    let folder = RegValue::sz(r"C:\Program Files\Gone");
    let values = [("UninstallString", gone), ("InstallLocation", folder)];
    assert_eq!(doubt(&entry(&values, &[])), None, "proven without it");
    let [uninstaller, folder] = values;
    entry(&[uninstaller, folder, (name, value)], there)
}

fn app_paths(root: fn(&str) -> RegKey, path: &str) -> Vec<Finding> {
    let key = root(&current("App Paths")).child("a.exe");
    with_value(&key, "", RegValue::sz(path))
}

/// What a variable of the account that scans says about everyone's entry says nothing about the
/// other accounts: the program can be there for them.
#[test]
fn everyones_entry_with_an_accounts_variable_isnt_judged() {
    let base = || {
        let mut pc = FakePc::default();
        pc.variable("LocalAppData", r"C:\Users\someone\AppData\Local");
        pc.variable("ProgramData", r"C:\ProgramData");
        pc
    };
    let entries = |root: fn(&str) -> RegKey, folder: &str| {
        let text = RegValue::sz(&format!("\"{folder}\\App\\a.exe\""));
        let mut pc = base();
        pc.value(&root(&current("Run")), "A", text.clone());
        let name = root(&current("App Paths")).child("a.exe");
        pc.value(&name, "", text.clone());
        let app = root(&current("Uninstall")).child("A");
        pc.value(&app, "DisplayName", RegValue::sz("A"));
        pc.value(&app, "UninstallString", text);
        found(&pc)
    };
    assert_eq!(entries(hklm, "%LocalAppData%"), []);
    assert_eq!(entries(hklm, "%programdata%").len(), 3, "the same for all");
    assert_eq!(entries(hkcu, "%LocalAppData%").len(), 3, "its own");

    let mut pc = base();
    pc.value(&dlls(), r"%LocalAppData%\A\a.dll", RegValue::dword(1));
    assert_eq!(found(&pc), []);

    // One such path in an entry that is gone otherwise leaves it too.
    let mut pc = with_app();
    pc.variable("LocalAppData", r"C:\Users\someone\AppData\Local");
    let icon = RegValue::sz(r"%LocalAppData%\Gone\a.ico");
    pc.value(&app(), "DisplayIcon", icon);
    assert_eq!(found(&pc), []);
}

/// Parts of Windows can be removed and come back: their entries are never ticked.
#[test]
fn what_can_be_windows_own_isnt_ticked() {
    for path in [
        r"%ProgramFiles%\Windows NT\Accessories\WORDPAD.EXE",
        r"C:\Program Files (x86)\Windows Media Player\wmplayer.exe",
        r"C:\Program Files\Windows Mail\wab.exe",
        r"C:\Program Files\Internet Explorer\IEXPLORE.EXE",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Common Files\System\wab32.exe",
        r"C:\Program Files\Common Files\Services\a.exe",
        r"C:\Program Files\DVD Maker\DVDMaker.exe",
        r"C:\Program Files\Hyper-V\a.exe",
        r"C:\Program Files\MSBuild\a.exe",
        r"C:\Program Files\Reference Assemblies\a.exe",
        r"C:\Program Files\ModifiableWindowsApps\a.exe",
        r"C:\Program Files\Uninstall Information\a.exe",
        r"C:\Program Files\IIS\a.exe",
        r"C:\Program Files\RUXIM\a.exe",
        r"C:\Program Files\Common Files\Designer\a.exe",
        r"C:\Program Files\Common Files\ODBC\a.exe",
        r"C:\Program Files (x86)\Common Files\SpeechEngines\a.exe",
        r"C:\ProgramData\Microsoft\Windows Defender\a.exe",
        r"C:\Users\someone\AppData\Local\Microsoft\WindowsApps\a.exe",
        r"C:\Users\someone\AppData\Local\Packages\A\a.exe",
    ] {
        let findings = app_paths(hklm, path);
        assert_eq!(doubt(&findings), Some(Doubt::Windows), "{path}");
    }
    for path in [
        r"C:\Program Files\Winner\a.exe",
        r"C:\Program Files\IIS Tools\a.exe",
        r"C:\Program Files\Common Files\Gone\a.exe",
        r"C:\Users\someone\AppData\Local\Gone\a.exe",
    ] {
        assert_eq!(doubt(&app_paths(hklm, path)), None, "{path}");
    }
}

/// The folder is the uninstaller's as it is written: a 32-bit program means another by it.
#[test]
fn the_uninstallers_folder_in_both_places() {
    let uninstaller = RegValue::sz(r"%ProgramFiles%\Gone\unins000.exe");
    let uninstaller = || ("UninstallString", uninstaller.clone());
    let there = r"C:\Program Files (x86)\Gone\data.txt";
    assert_eq!(entry(&[uninstaller()], &[there]), []);
    assert_eq!(entry(&[uninstaller()], &[]).len(), 1);
    // Both are asked for: the folder it names and the uninstaller's.
    let old = ("InstallLocation", RegValue::sz(r"C:\Old"));
    let data = r"C:\Program Files\Gone\data.txt";
    assert_eq!(entry(&[uninstaller(), old], &[data]), []);
}

/// Setup may have run from Temp and written its own place down: that says nothing of the program's.
#[test]
fn an_uninstall_entry_that_names_only_temp_isnt_ticked() {
    let temp = r"C:\Users\someone\AppData\Local\Temp\is-1";
    // The account's: in everyone's entry %TEMP% says nothing.
    let own = hkcu(&current("Uninstall")).child("Gone");
    let elsewhere = r"C:\Program Files\Gone";
    for (uninstaller, location, why) in [
        (temp, temp, Some(Doubt::NoFolder)),
        (r"%TEMP%\is-1", r"%ProgramFiles%\Tmp", Some(Doubt::NoFolder)),
        (elsewhere, temp, Some(Doubt::NoFolder)),
        (temp, elsewhere, None),
        (elsewhere, r"C:\Program Files\Temperature", None),
    ] {
        let mut pc = FakePc::default();
        pc.variable("TEMP", r"C:\Users\someone\AppData\Local\Temp");
        pc.value(&own, "DisplayName", RegValue::sz("Gone"));
        let expand = |text: &str| RegValue {
            kind: RegValue::EXPAND_SZ,
            ..RegValue::sz(text)
        };
        let command = format!("\"{uninstaller}\\unins000.exe\"");
        pc.value(&own, "UninstallString", expand(&command));
        pc.value(&own, "InstallLocation", expand(location));
        assert_eq!(doubt(&found(&pc)), why, "{uninstaller} {location}");
    }
}

/// The uninstaller's folder is asked for whatever the uninstaller's ending is, or without one.
#[test]
fn the_folder_of_an_uninstaller_with_any_ending() {
    for uninstaller in [
        r"C:\Apps\Tool\unins.vbs",
        r"C:\Apps\Tool\unins",
        r#""C:\Apps\Tool\unins" /S"#,
        r"C:\Apps\Tool\unins.exe /S",
    ] {
        let values = || {
            let old = ("InstallLocation", RegValue::sz(r"C:\Old"));
            [("UninstallString", RegValue::sz(uninstaller)), old]
        };
        let tool = [r"C:\Apps\Tool\tool.exe"];
        assert_eq!(entry(&values(), &tool), [], "{uninstaller}");
        assert_eq!(entry(&values(), &[]).len(), 1, "{uninstaller}");
    }
}

/// An installer keeps its uninstaller in a folder of its own, which says nothing about where the
/// program is.
#[test]
fn an_entry_that_names_no_folder_is_never_ticked() {
    for path in [
        r"C:\Program Files (x86)\InstallShield Installation Information\{1}\setup.exe",
        r"C:\ProgramData\Package Cache\{1}\setup.exe",
        r"C:\Program Files\Gone\uninst.exe",
    ] {
        for location in [RegValue::sz(""), RegValue::dword(1)] {
            let uninstaller = ("UninstallString", RegValue::sz(path));
            let findings = entry(&[uninstaller, ("InstallLocation", location)], &[]);
            assert_eq!(doubt(&findings), Some(Doubt::NoFolder), "{path}");
        }
    }
}

#[test]
fn any_file_an_uninstall_entry_names_leaves_it() {
    for (name, text) in [
        ("Inno Setup: App Path", r"C:\Apps\Gone"),
        ("InstallDir", r#""C:\Apps\Gone\""#),
        ("Readme", r"\\server\share\readme.txt"),
        ("BundleCachePath", r"C:\Apps\Gone\gone.exe /x"),
        ("Icons", r"C:\Apps\Gone\gone.exe,1"),
        ("Icons", r"C:\Apps\Gone\gone.ico,-1"),
        ("Folders", r"C:\Gone;C:\Apps\Gone"),
        ("Home", r"%NOBODY%\Gone"),
        ("Other", r"C:\Apps\Gone\gone.ico -x"),
    ] {
        let there = [r"C:\Apps\Gone\gone.exe", r"C:\Apps\Gone\gone.ico"];
        assert_eq!(proven_and(name, RegValue::sz(text), &there), [], "{text}");
    }
}

/// A tick needs every value of the entry understood, whatever its name: this is the rule that
/// catches what no other rule thought of.
#[test]
fn a_value_that_isnt_understood_unticks_a_proven_entry() {
    let text = RegValue::sz;
    let raw = |kind: u32, data: &[u8]| RegValue {
        kind,
        data: data.to_vec(),
    };
    for value in [
        raw(3, b"\x01"),                                // bytes
        raw(7, b"a\0\0\0"),                             // a list
        raw(1, b"\x00\xD8"),                            // half a character
        raw(1, b"a\0\0\0b\0"),                          // text behind its end
        text("gone.exe"),                               // a name without a folder
        text(r"Gone\data"),                             // a part of a path
        text("{00000000-0000-0000-0000-00000000000A}"), // the name of something else
        text(r"file:///C:/Gone"),
        text("x:gone"),
        text("100%"),
        text(r"C:\Gone\a -x"),
        text(r"C:/Gone/a"),
        text(r#""C:\Gone\a.exe" "C:\Gone\b""#),
        text(r#""C:\Gone\a.exe" /log=C:\b"#),
        text(r#""C:\Gone\a.exe" b.ini"#),
        text(r#""C:\Gone\a.exe"b"#),
        text(r#""C:\Gone\a.exe"#),
        text(r"C:\Gone\a|b"),
        text(r"C:\Gone\a.txt:b"),
        text(r"%ProgramFiles%\Gone\a.txt"), // plain text: Windows may not fill it in
    ] {
        let findings = proven_and("Something New", value.clone(), &[]);
        let why = doubt(&findings);
        assert_eq!(why, Some(Doubt::NotUnderstood), "{value:?}");
    }
    let findings = proven_and(r"C:\Gone\a", text("1"), &[]);
    assert_eq!(doubt(&findings), Some(Doubt::NotUnderstood), "in a name");
    // A command without quotes could be a shorter one with an argument.
    let findings = proven_and("Tool", text(r"C:\Apps\tool x"), &[r"C:\Apps\tool.exe"]);
    assert_eq!(doubt(&findings), Some(Doubt::NotUnderstood));

    for value in [
        RegValue::dword(7),
        raw(11, &[0; 8]),
        raw(3, &[]),
        text(""),
        text("Example Works, Inc."),
        text("6.2.0-beta 3"),
        text("https://example.com/gone?a=b"),
        text(r"C:\Program Files\Gone\Gone App"),
        text(r"C:\Program Files (x86)\Gone\"),
        text(r#""C:\Program Files\Gone\uninst.exe" /S --quiet -x=1"#),
        text(r"C:\Program Files\Gone\uninst.exe /S"),
        text(r"C:\Program Files\Gone\gone.exe,0"),
        text(r#""C:\Program Files\Gone\a.ico",-101"#),
        text(r"C:\Gone;C:\Program Files\Gone;"),
    ] {
        let findings = proven_and("Something New", value.clone(), &[]);
        assert_eq!(doubt(&findings), None, "{value:?}");
    }
}

/// Every path that was asked for can be on a drive that is another disk today.
#[test]
fn a_path_on_another_drive_is_seen_wherever_it_is() {
    for name in ["DisplayIcon", "QuietUninstallString", "ModifyPath", "Other"] {
        let findings = proven_and(name, RegValue::sz(r"D:\Games\Gone\gone.exe"), &[]);
        assert_eq!(doubt(&findings), Some(Doubt::OtherDrive), "{name}");
    }
    let mut pc = FakePc::default();
    let key = hklm(&current("App Paths")).child("gone.exe");
    pc.value(&key, "", RegValue::sz(GONE));
    pc.value(&key, "Path", RegValue::sz(r"C:\Gone;D:\Gone"));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::OtherDrive));
}

#[test]
fn a_program_name_with_more_behind_its_path() {
    let key = hklm(&current("App Paths")).child("app.exe");
    let there = r"C:\Program Files\App\app.exe";
    for more in [" /x", ",0", ";"] {
        let mut pc = FakePc::default();
        pc.put(there);
        let text = RegValue::sz(&format!("{there}{more}"));
        pc.value(&key, "", text.clone());
        assert_eq!(found(&pc), [], "{more}: it is there");
        let gone = with_value(&key, "", text);
        assert_eq!(doubt(&gone), Some(Doubt::NotUnderstood), "{more}");
    }
}

/// `Sysnative` is how a 32-bit program names the real System32.
#[test]
fn sysnative_is_system32() {
    let mut pc = FakePc::default();
    let name = r"C:\Windows\Sysnative\a.dll";
    pc.value(&dlls(), name, RegValue::dword(1));
    assert_eq!(doubt(&found(&pc)), Some(Doubt::Windows));
    pc.put(r"C:\Windows\System32\a.dll");
    assert_eq!(found(&pc), []);
}

/// Without quotes the program's path can end in more than one place.
#[test]
fn a_command_with_two_possible_programs() {
    let command = RegValue::sz(r"C:\Apps\Foo.exe Tools\unins.exe");
    let location = RegValue::sz(r"C:\Old");
    let values = [
        ("UninstallString", command.clone()),
        ("InstallLocation", location),
    ];
    assert_eq!(doubt(&entry(&values, &[])), Some(Doubt::OddPath));
    let data = r"C:\Apps\Foo.exe Tools\data.txt";
    assert_eq!(entry(&values, &[data]), [], "the longer one's folder");
    let run = hkcu(&current("Run"));
    let findings = with_value(&run, "Foo", command);
    assert_eq!(doubt(&findings), Some(Doubt::OddPath));
}

/// An uninstaller that another program starts is that program: it is there.
#[test]
fn an_uninstaller_given_to_rundll32_is_left() {
    for host in [
        r"C:\Windows\System32\rundll32.exe",
        "rundll32.exe",
        "RunDll32",
    ] {
        let command = RegValue::sz(&format!(r"{host} C:\Gone\a.dll,Remove"));
        let location = RegValue::sz(r"C:\Program Files\Gone");
        let values = [("UninstallString", command), ("InstallLocation", location)];
        assert_eq!(entry(&values, &[]), [], "{host}");
    }
}

/// A command at sign-in is ticked only when all of it is understood.
#[test]
fn a_startup_command_with_more_in_it() {
    let run = hkcu(&current("Run"));
    for (more, why) in [
        (" --hidden", None),
        (r" --config C:\Gone\a.ini", Some(Doubt::NotUnderstood)),
    ] {
        let command = RegValue::sz(&format!("\"{GONE}\"{more}"));
        assert_eq!(doubt(&with_value(&run, "A", command)), why, "{more}");
    }
    let library = RegValue::sz(r"C:\Windows\System32\rundll32.exe C:\Gone\a.dll,Start");
    assert!(!with_value(&run, "A", library)[0].proven());
}

#[test]
fn every_doubt_has_its_reason() {
    let reasons: std::collections::BTreeSet<_> = Doubt::ALL.iter().map(|d| d.reason()).collect();
    assert_eq!(reasons.len(), Doubt::ALL.len());
}
