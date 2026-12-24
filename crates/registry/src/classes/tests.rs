//! Classes and type libraries on a made-up PC: the dead ones, and more that must stay.

use mcl_changes::{Change, RegKey, RegValue, RegView};

use crate::fake::{FakePc, hkcu, hklm};
use crate::{Again, Check, Doubt, Finding, Pc, Report, Unread, again, real_key, scan};

const ID: &str = "{0B0A7000-1111-4222-8333-000000000001}";
const GONE: &str = r"C:\Program Files\Gone\gone.dll";
const HERE: &str = r"C:\Program Files\Here\here.dll";

type Step<'a> = &'a dyn Fn(&mut FakePc);

fn look(pc: &FakePc, check: Check) -> Report {
    scan(pc, &[check], &mut |_| true)
}

fn found(pc: &FakePc, check: Check) -> Vec<Finding> {
    let report = look(pc, check);
    assert!(report.unread.is_empty(), "{:?}", report.unread);
    report.findings
}

/// The one finding names `data`, and isn't ticked.
fn only(findings: &[Finding], data: &str, why: &str) {
    assert_eq!(findings.len(), 1, "{why}: {findings:?}");
    assert_eq!(findings[0].data, data, "{why}");
    assert_eq!(findings[0].doubt, Some(Doubt::Shared), "{why}");
}

fn sz(text: &str) -> RegValue {
    RegValue::sz(text)
}

fn class_in(root: fn(&str) -> RegKey) -> RegKey {
    root(r"Software\Classes\CLSID").child(ID)
}

/// A PC with one class, made by `server` as the key `kind` names it.
fn with_class(kind: &str, server: &str) -> FakePc {
    let mut pc = FakePc::default();
    let class = class_in(hklm);
    pc.put(HERE);
    pc.value(&class, "", sz("Gone Class"));
    pc.value(&class.child(kind), "", sz(server));
    pc
}

#[test]
fn a_class_whose_file_is_gone() {
    for (kind, server) in [
        ("InprocServer32", GONE),
        ("inprocserver32", r#""C:\Program Files\Gone\gone.dll""#),
        ("InprocServer32", r"C:\Program Files\Gone\gone"),
        ("LocalServer32", r#""C:\Program Files\Gone\gone.exe" -x"#),
        (
            "LocalServer32",
            r"C:\Program Files\Gone\gone.exe /Automation",
        ),
        ("InprocHandler32", GONE),
    ] {
        only(
            &found(&with_class(kind, server), Check::Classes),
            server,
            kind,
        );
    }
}

#[test]
fn a_class_written_with_a_variable_of_windows() {
    let path = r"%ProgramFiles%\Gone\gone.dll";
    let mut pc = with_class("InprocServer32", GONE);
    let server = class_in(hklm).child("InprocServer32");
    let filled_in = RegValue {
        kind: RegValue::EXPAND_SZ,
        ..sz(path)
    };
    pc.value(&server, "", filled_in);
    only(&found(&pc, Check::Classes), path, "Windows fills it in");
    pc.value(&server, "", sz(path));
    assert_eq!(found(&pc, Check::Classes), [], "Windows doesn't");
}

/// Windows' own links are asked for by the keys they lead to. The 32-bit programs' classes were
/// asked for through one, which no reader follows: the place couldn't be read on any 64-bit PC.
#[test]
fn the_classes_of_32_bit_programs_are_read_past_windows_own_link() {
    let mut pc = FakePc::default();
    let wide = |key: RegKey| key.in_view(RegView::Bits32);
    let class = wide(class_in(hklm));
    pc.value(&class.child("InprocServer32"), "", sz(GONE));
    assert_eq!(pc.tree(&class), Err(Unread), "as Windows' link is refused");
    let findings = found(&pc, Check::Classes);
    only(&findings, GONE, "behind the link");
    assert_eq!(findings[0].entry.key(), &class, "the name people know");

    let mine = pc.account_classes().unwrap();
    for (key, real) in [
        (class, hklm(r"Software\Classes\Wow6432Node\CLSID").child(ID)),
        (
            wide(class_in(hkcu)),
            mine.child(r"Wow6432Node\CLSID").child(ID),
        ),
        (
            wide(hklm(r"software\classes\media type\a")),
            hklm(r"Software\Classes\Wow6432Node\media type\a"),
        ),
        // Both views share these.
        (
            wide(hklm(r"Software\Classes\TypeLib")),
            hklm(r"Software\Classes\TypeLib"),
        ),
        (class_in(hklm), class_in(hklm)),
        (wide(hklm(r"Software\Gone")), wide(hklm(r"Software\Gone"))),
    ] {
        assert_eq!(real_key(&pc, &key), Ok(real), "{key}");
    }
}

/// Each account's classes and everyone's, those of 32-bit programs apart.
#[test]
fn a_class_is_looked_for_in_four_places() {
    for root in [hkcu, hklm] {
        for view in [RegView::Native, RegView::Bits32] {
            let class = class_in(root).in_view(view);
            let mut pc = FakePc::default();
            pc.value(&class.child("InprocServer32"), "", sz(GONE));
            let findings = found(&pc, Check::Classes);
            only(&findings, GONE, "one place");
            assert_eq!(findings[0].change(), Change::DeleteKey { key: class });
            assert_eq!(again(&pc, &findings[0]), Again::Same);
            pc.put(GONE);
            assert_eq!(again(&pc, &findings[0]), Again::Changed);
        }
    }
    let mut pc = FakePc::default();
    let wide = class_in(hklm).in_view(RegView::Bits32);
    pc.value(&wide.child("InprocServer32"), "", sz(GONE));
    pc.one_view = true;
    assert_eq!(
        found(&pc, Check::Classes),
        [],
        "32-bit Windows has one view"
    );
}

/// What only describes the class changes nothing.
#[test]
fn a_dead_class_with_its_details() {
    let mut pc = with_class("InprocServer32", GONE);
    let class = class_in(hklm);
    pc.value(&class.child("InprocServer32"), "ThreadingModel", sz("Both"));
    pc.value(&class.child("ProgID"), "", sz("Gone.Doc"));
    pc.value(&class.child("TypeLib"), "", sz(ID));
    pc.value(&class.child("DefaultIcon"), "", sz(&format!("{GONE},101")));
    pc.value(&class.child(r"MiscStatus\1"), "", sz("131473"));
    pc.key(&class.child(r"Implemented Categories\{1}"));
    pc.value(&class, "AppID", sz(ID));
    let app = hklm(r"Software\Classes\AppID").child(ID);
    pc.value(&app, "DllSurrogate", sz(""));
    only(&found(&pc, Check::Classes), GONE, "details");
}

#[test]
fn a_class_whose_server_isnt_surely_gone() {
    for (kind, server, why) in [
        ("InprocServer32", HERE, "it is there"),
        (
            "InprocServer32",
            r"C:\Program Files\Here\here",
            "Windows adds .dll",
        ),
        ("InprocServer32", "gone.dll", "Windows looks for it"),
        ("InprocServer32", "mscoree.dll", ".NET"),
        ("InprocServer32", "", "no path"),
        ("InprocServer32", r"\\server\share\gone.dll", "another PC"),
        ("InprocServer32", r"%NOBODY%\gone.dll", "unknown variable"),
        ("InprocServer32", r"D:\Gone\gone.dll", "another drive"),
        ("InprocServer32", r"C:\GONE~1\gone.dll", "a short name"),
        ("InprocServer32", r"C:\Gone\..\gone.dll", "another place"),
        (
            "InprocServer32",
            r"C:\Windows\System32\gone.dll",
            "Windows' own",
        ),
        (
            "InprocServer32",
            r"C:\Program Files\Common Files\Microsoft Shared\gone.dll",
            "Microsoft's",
        ),
        (
            "InprocServer32",
            r"C:\Program Files\WindowsApps\Gone\gone.dll",
            "a Store package",
        ),
        ("InprocHandler32", "ole32.dll", "Windows' handler"),
        (
            "LocalServer32",
            r"C:\Windows\System32\rundll32.exe C:\Program Files\Here\here.dll,x",
            "it starts something",
        ),
        ("LocalServer32", "gone.exe /x", "Windows looks for it"),
        ("LocalServer", r"C:\Gone\gone.exe", "a 16-bit program"),
        ("ProgID", "Gone.Class", "no server at all"),
    ] {
        let pc = with_class(kind, server);
        assert_eq!(found(&pc, Check::Classes), [], "{kind}: {why}");
    }
    let mut pc = with_class("InprocServer32", r"E:\Gone\gone.dll");
    pc.cant_look("E:");
    assert_eq!(found(&pc, Check::Classes), [], "not plugged in");
}

#[test]
fn a_class_that_something_else_stands_in_for() {
    let class = class_in(hklm);
    let server = class.child("InprocServer32");
    let app = hklm(r"Software\Classes\AppID").child(ID);
    let mine = hkcu(r"Software\Classes\AppID").child(ID);
    let steps: [(&str, Step); 16] = [
        ("its other server is there", &|pc| {
            pc.value(&class.child("LocalServer32"), "", sz(HERE))
        }),
        ("its handler is Windows'", &|pc| {
            pc.value(&class.child("InprocHandler32"), "", sz("ole32.dll"))
        }),
        ("the program really started is there", &|pc| {
            pc.value(&class.child("LocalServer32"), "", sz(GONE));
            pc.value(&class.child("LocalServer32"), "ServerExecutable", sz(HERE));
        }),
        ("the program really started has a bare name", &|pc| {
            pc.value(&class.child("LocalServer32"), "", sz(GONE));
            pc.value(
                &class.child("LocalServer32"),
                "ServerExecutable",
                sz("here.exe"),
            );
        }),
        ("something in it isn't understood", &|pc| {
            pc.value(&server, "Extra", sz("here.dll"))
        }),
        ("its icon is in a file without a place", &|pc| {
            pc.value(&class.child("DefaultIcon"), "", sz("shell32.dll,3"))
        }),
        ("its icon is there", &|pc| {
            pc.value(&class.child("DefaultIcon"), "", sz(HERE))
        }),
        ("another class acts for it", &|pc| {
            pc.value(&class.child("TreatAs"), "", sz(ID))
        }),
        ("its documents go to another class", &|pc| {
            pc.value(&class.child("AutoConvertTo"), "", sz(ID))
        }),
        ("a folder of the shell", &|pc| {
            pc.key(&class.child("ShellFolder"))
        }),
        ("a key nobody knows", &|pc| pc.key(&class.child("Extra"))),
        ("Windows Installer puts it back", &|pc| {
            let list = RegValue {
                kind: RegValue::MULTI_SZ,
                ..sz("made up>list")
            };
            pc.value(&server, "InprocServer32", list);
        }),
        ("a service makes it", &|pc| {
            pc.value(&class, "AppID", sz(ID));
            pc.value(&app, "LocalService", sz("Gone"));
        }),
        ("a service, said in the account's part", &|pc| {
            pc.value(&class, "appid", sz(ID));
            pc.value(&mine, "localservice", sz("Gone"));
        }),
        ("another computer makes it", &|pc| {
            pc.value(&class, "AppID", sz(ID));
            pc.value(&app, "RemoteServerName", sz("server"));
        }),
        ("an AppID that isn't one", &|pc| {
            pc.value(&class, "AppID", sz("gone.exe"))
        }),
    ];
    only(
        &found(&with_class("InprocServer32", GONE), Check::Classes),
        GONE,
        "without them",
    );
    for (why, step) in steps {
        let mut pc = with_class("InprocServer32", GONE);
        step(&mut pc);
        assert_eq!(found(&pc, Check::Classes), [], "{why}");
    }
    let mut pc = FakePc::default();
    let other = hklm(r"Software\Classes\CLSID\CLSID");
    pc.value(&other.child("InprocServer32"), "", sz(GONE));
    assert_eq!(found(&pc, Check::Classes), [], "no number");
}

/// An AppID that can't be read whole may name a service.
#[test]
fn a_class_whose_appid_cant_be_read_isnt_judged() {
    let app = hklm(r"Software\Classes\AppID").child(ID);
    let steps: [Step; 3] = [&|pc| pc.cant_read(&app), &|pc| pc.odd_name(&app), &|pc| {
        pc.too_many(&app)
    }];
    for step in steps {
        let mut pc = with_class("InprocServer32", GONE);
        pc.value(&class_in(hklm), "AppID", sz(ID));
        pc.key(&app);
        step(&mut pc);
        let report = look(&pc, Check::Classes);
        assert_eq!(report.findings, []);
        assert_eq!(report.unread, [class_in(hklm)]);
    }
}

fn library() -> RegKey {
    hklm(r"Software\Classes\TypeLib").child(ID)
}

/// A PC with one type library, version 1.0, whose file is `path`.
fn with_library(path: &str) -> FakePc {
    let mut pc = FakePc::default();
    pc.put(HERE);
    let version = library().child("1.0");
    pc.value(&version, "", sz("Gone 1.0 Type Library"));
    pc.value(&version.child(r"0\win32"), "", sz(path));
    pc.value(&version.child("FLAGS"), "", sz("0"));
    pc
}

#[test]
fn a_type_library_with_no_file_left() {
    for (path, file) in [
        (GONE, GONE),
        (r"C:\Program Files\Gone\gone.dll\3", GONE),
        (
            r"C:\Program Files\Gone\gone.tlb",
            r"C:\Program Files\Gone\gone.tlb",
        ),
        (r#""C:\Program Files\Gone\gone.dll""#, GONE),
    ] {
        only(
            &found(&with_library(path), Check::TypeLibraries),
            file,
            path,
        );
    }

    // More versions, languages and kinds of program, all gone, and a help folder that is gone.
    let mut pc = with_library(GONE);
    pc.value(&library().child(r"1.0\0\win64"), "", sz(GONE));
    pc.value(&library().child(r"1.0\409\win32"), "", sz(GONE));
    pc.value(&library().child(r"2.a\0\win16"), "", sz(GONE));
    let help = library().child(r"1.0\HELPDIR");
    pc.value(&help, "", sz(r"C:\Program Files\Gone\"));
    let findings = found(&pc, Check::TypeLibraries);
    only(&findings, GONE, "all gone");
    assert_eq!(findings[0].change(), Change::DeleteKey { key: library() });

    let mut pc = FakePc::default();
    let mine = hkcu(r"Software\Classes\TypeLib").child(ID);
    pc.value(&mine.child(r"1.0\0\win32"), "", sz(GONE));
    only(&found(&pc, Check::TypeLibraries), GONE, "the account's");
}

#[test]
fn a_type_library_that_stays() {
    for (path, why) in [
        (HERE, "it is there"),
        (
            r"C:\Program Files\Here\here.dll\2",
            "the second one in a file that is there",
        ),
        ("gone.tlb", "Windows looks for it"),
        ("", "no path"),
        (r"\\server\share\gone.tlb", "another PC"),
        (r"%NOBODY%\gone.tlb", "unknown variable"),
        (r"D:\Gone\gone.tlb", "another drive"),
        (r"C:\GONE~1\gone.tlb", "a short name"),
        (r"C:\Windows\System32\gone.tlb", "Windows' own"),
        (r"C:\Windows\System32\gone.dll\2", "Windows' own, by number"),
        (r"C:\Program Files\Microsoft Office\gone.olb", "Microsoft's"),
    ] {
        let pc = with_library(path);
        assert_eq!(found(&pc, Check::TypeLibraries), [], "{why}");
    }

    let steps: [(&str, Step); 8] = [
        ("another kind of program has it", &|pc| {
            pc.value(&library().child(r"1.0\0\win64"), "", sz(HERE))
        }),
        ("another version has it", &|pc| {
            pc.value(&library().child(r"2.0\0\win32"), "", sz(HERE))
        }),
        ("a version that names no file", &|pc| {
            pc.key(&library().child("2.0"))
        }),
        (".NET uses an assembly for it", &|pc| {
            let name = "PrimaryInteropAssemblyName";
            pc.value(&library().child("1.0"), name, sz("Gone"));
        }),
        ("its help folder is there", &|pc| {
            let help = library().child(r"1.0\HELPDIR");
            pc.value(&help, "", sz(r"C:\Program Files\Here"));
        }),
        ("its help folder isn't understood", &|pc| {
            let help = library().child(r"1.0\HELPDIR");
            pc.value(&help, "", sz("help.dir"));
        }),
        ("a kind of program nobody knows", &|pc| {
            pc.value(&library().child(r"1.0\0\other"), "", sz(GONE))
        }),
        ("a key nobody knows", &|pc| {
            pc.key(&library().child(r"1.0\Extra"))
        }),
    ];
    for (why, step) in steps {
        let mut pc = with_library(GONE);
        step(&mut pc);
        assert_eq!(found(&pc, Check::TypeLibraries), [], "{why}");
    }
    let mut pc = FakePc::default();
    pc.key(&library());
    assert_eq!(found(&pc, Check::TypeLibraries), [], "nothing in it");
    let other = hklm(r"Software\Classes\TypeLib\Gone");
    pc.value(&other.child(r"1.0\0\win32"), "", sz(GONE));
    assert_eq!(found(&pc, Check::TypeLibraries), [], "no number");
}
