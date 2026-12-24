//! Fonts and help files on a made-up PC: the dead ones, and more that must stay.

use mcl_changes::{Change, RegKey, RegValue, RegView};

use crate::fake::{FakePc, hkcu, hklm};
use crate::{Again, Check, Doubt, Finding, again, scan};

const GONE: &str = r"C:\Program Files\Gone\gone.ttf";
const OWN: &str = r"C:\Users\someone\AppData\Local\Microsoft\Windows\Fonts\gone.ttf";

fn found(pc: &FakePc, check: Check) -> Vec<Finding> {
    let report = scan(pc, &[check], &mut |_| true);
    assert!(report.unread.is_empty(), "{:?}", report.unread);
    report.findings
}

/// The doubt about the one finding, which names `data`.
fn doubt(findings: &[Finding], data: &str) -> Option<Doubt> {
    assert_eq!(findings.len(), 1, "{data}: {findings:?}");
    assert_eq!(findings[0].data, data);
    findings[0].doubt
}

fn fonts(root: fn(&str) -> RegKey) -> RegKey {
    root(r"Software\Microsoft\Windows NT\CurrentVersion\Fonts")
}

fn with_font(root: fn(&str) -> RegKey, value: RegValue) -> FakePc {
    let mut pc = FakePc::default();
    pc.variable("LocalAppData", r"C:\Users\someone\AppData\Local");
    pc.put(r"C:\Windows\Fonts\here.ttf");
    pc.put(r"C:\Program Files\Here\here.ttf");
    pc.value(&fonts(root), "Gone (TrueType)", value);
    pc
}

#[test]
fn a_font_whose_file_is_gone() {
    for path in [
        GONE,
        r"C:\Program Files\Gone\gone.OTF",
        r"C:\Gone Fonts\gone.ttc",
        r"C:\Gone\gone.fon",
    ] {
        for root in [hklm, hkcu] {
            let mut pc = with_font(root, RegValue::sz(path));
            let findings = found(&pc, Check::Fonts);
            assert_eq!(doubt(&findings, path), None);
            let change = Change::DeleteValue {
                key: fonts(root),
                name: "Gone (TrueType)".into(),
            };
            assert_eq!(findings[0].change(), change);
            pc.put(path);
            assert_eq!(again(&pc, &findings[0]), Again::Changed);
        }
    }
    // An account's own fonts, which look like Windows' own.
    let mine = with_font(hkcu, RegValue::sz(OWN));
    let findings = found(&mine, Check::Fonts);
    assert_eq!(doubt(&findings, OWN), Some(Doubt::Windows));

    let mut pc = with_font(hkcu, RegValue::sz(GONE));
    pc.roams = true;
    let findings = found(&pc, Check::Fonts);
    assert_eq!(doubt(&findings, GONE), Some(Doubt::Roaming));
}

#[test]
fn a_font_that_stays() {
    for (path, why) in [
        (r"C:\Program Files\Here\here.ttf", "it is there"),
        ("here.ttf", "in Windows' folder"),
        ("gone.ttf", "an optional one of Windows' own"),
        (r"C:\Windows\Fonts\gone.ttf", "the same, by its whole path"),
        (r"%SystemRoot%\Fonts\gone.ttf", "the same, by a variable"),
        (r"C:\Program Files\Microsoft Office\gone.ttf", "Microsoft's"),
        (r"C:\Program Files\WindowsApps\Gone\gone.ttf", "the Store's"),
        (r"D:\Fonts\gone.ttf", "another drive"),
        (r"C:\GONE~1\gone.ttf", "a short name"),
        (r"\\server\fonts\gone.ttf", "another PC"),
        (r"%NOBODY%\gone.ttf", "unknown variable"),
        (r"C:\Gone\gone.pfm|C:\Gone\gone.pfb", "two files"),
        (r"C:\Gone\gone", "no font's ending"),
        ("", "no path"),
        (OWN, "an account's folder in everyone's entry"),
    ] {
        let pc = with_font(hklm, RegValue::sz(path));
        assert_eq!(found(&pc, Check::Fonts), [], "{path}: {why}");
    }
    let mut pc = with_font(hkcu, RegValue::sz(OWN));
    pc.put(OWN);
    assert_eq!(found(&pc, Check::Fonts), [], "the account's own, there");
    let number = with_font(hklm, RegValue::dword(1));
    assert_eq!(found(&number, Check::Fonts), [], "no text");
}

fn help_keys() -> [RegKey; 4] {
    let one = hklm(r"Software\Microsoft\Windows\HTML Help");
    let old = hklm(r"Software\Microsoft\Windows\Help");
    let wide = |key: &RegKey| key.clone().in_view(RegView::Bits32);
    [wide(&one), wide(&old), one, old]
}

fn with_help(name: &str, folder: &str) -> FakePc {
    let mut pc = FakePc::default();
    pc.put(r"C:\Program Files\Here\here.chm");
    pc.value(&help_keys()[2], name, RegValue::sz(folder));
    pc
}

#[test]
fn a_help_file_that_is_gone() {
    let file = r"C:\Program Files\Gone\gone.chm";
    for folder in [r"C:\Program Files\Gone", r"C:\Program Files\Gone\", file] {
        let findings = found(&with_help("gone.chm", folder), Check::HelpFiles);
        assert_eq!(doubt(&findings, file), None, "{folder}");
    }
    for key in help_keys() {
        let mut pc = FakePc::default();
        let folder = RegValue::sz(r"C:\Gone");
        pc.value(&key, "gone.hlp", folder);
        let findings = found(&pc, Check::HelpFiles);
        assert_eq!(doubt(&findings, r"C:\Gone\gone.hlp"), None, "{key}");
        assert_eq!(findings[0].entry.key(), &key);
    }
    // Its folder is still there.
    let here = with_help("gone.chm", r"C:\Program Files\Here");
    let findings = found(&here, Check::HelpFiles);
    let file = r"C:\Program Files\Here\gone.chm";
    assert_eq!(doubt(&findings, file), Some(Doubt::InUse));
}

#[test]
fn a_help_file_that_stays() {
    for (name, folder, why) in [
        ("here.chm", r"C:\Program Files\Here", "it is there"),
        ("here.chm", r"C:\Program Files\Here\", "it is there"),
        (
            "here.chm",
            r"C:\Program Files\Here\here.chm",
            "its whole path",
        ),
        ("gone.chm", r"C:\Windows\Help", "Windows' own"),
        ("gone.chm", r"%SystemRoot%\Help", "the same, by a variable"),
        (
            "gone.chm",
            r"C:\Program Files\Common Files\Microsoft Shared\Help",
            "Microsoft's",
        ),
        ("gone.chm", r"D:\Gone", "another drive"),
        ("gone.chm", r"C:\GONE~1", "a short name"),
        ("gone.chm", r"\\server\help", "another PC"),
        ("gone.chm", r"%NOBODY%\help", "unknown variable"),
        ("gone.chm", "help", "no whole path"),
        ("gone.chm", "", "no folder"),
        ("gone.chm", r"C:\Gone;C:\Program Files\Here", "two folders"),
        ("gone", r"C:\Gone", "no help file's ending"),
        (r"sub\gone.chm", r"C:\Gone", "no plain name"),
    ] {
        let pc = with_help(name, folder);
        assert_eq!(found(&pc, Check::HelpFiles), [], "{name}, {folder}: {why}");
    }
}
