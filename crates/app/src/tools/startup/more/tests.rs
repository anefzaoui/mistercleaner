//! The three lists on a made-up PC: the crates' rules are tested there; here, that each entry's
//! files are judged as every other path is, and that Windows' own is told by what was found.

use std::cell::RefCell;

use mcl_startup::services::Settings;

use super::*;
use crate::tools::fake::FakePc;

const ID: &str = "{0F87369F-A4E5-4CFC-BD3E-73E6154572DD}";
const MS: &str = "Microsoft Corporation";

fn pc() -> FakePc {
    FakePc::new()
        .program(r"C:\Windows\System32\own.exe", MS)
        .program(r"C:\Windows\System32\own.dll", MS)
        .program(r"C:\Windows\System32\cmd.exe", MS)
        .program(r"C:\Windows\System32\svchost.exe", MS)
        .program(r"C:\Program Files\App\app.exe", "Example Ltd")
        .program(r"C:\Program Files\App\menu.dll", "Example Ltd")
        .link(r"C:\Far", r"\\server\share")
}

/// What Windows would answer of a made-up PC.
#[derive(Default)]
struct Answers {
    tasks: tasks::Found,
    services: services::Found,
    packages: Packages,
}

impl Answers {
    /// The rows of `which`, each with what its files tell.
    fn rows(&self, which: List, pc: &FakePc) -> Vec<(Row, Looked)> {
        let listed = list(
            which,
            &Sources {
                pc,
                load: &|_, _| None,
                tasks: &|| Ok(self.tasks.clone()),
                services: &|| Ok(self.services.clone()),
                packages: &|| self.packages.clone(),
            },
        );
        let rows = listed.unwrap().rows.into_iter();
        rows.map(|r| (r.clone(), look(&r, pc))).collect()
    }
}

fn task(path: &str, command: &str, arguments: &str) -> tasks::Given {
    tasks::Given {
        path: path.into(),
        enabled: Some(true),
        xml: Some(format!(
            "<Task><Actions><Exec><Command>{command}</Command><Arguments>{arguments}</Arguments>\
             </Exec></Actions></Task>"
        )),
    }
}

fn service(key: &str, path: &str, library: Option<&str>) -> services::Given {
    services::Given {
        key: key.into(),
        display: Some(key.into()),
        kind: 0x10,
        settings: Settings::Are {
            start: 2,
            delayed: Some(false),
            triggered: Some(false),
            path: path.into(),
            library: Ok(library.map(Into::into)),
        },
        deleted: Some(false),
        parameters: Some(Vec::new()),
        ..services::Given::default()
    }
}

#[test]
fn only_windows_own_tasks_are_told_as_its_own() {
    let pc = pc();
    let answers = Answers {
        tasks: tasks::Found {
            tasks: vec![
                task(
                    r"\Microsoft\Windows\A\own",
                    r"%windir%\system32\own.exe",
                    "",
                ),
                task(
                    r"\Microsoft\Windows\A\hidden",
                    r"%ProgramFiles%\App\app.exe",
                    "",
                ),
                task(r"\Microsoft\Windows\A\told", "cmd.exe", r"/c C:\x.cmd"),
                task(
                    r"\Microsoft\Windows\A\gone",
                    r"C:\Windows\System32\gone.exe",
                    "",
                ),
                task(r"\mine", r"%windir%\system32\own.exe", "/x"),
            ],
            ..tasks::Found::default()
        },
        ..Answers::default()
    };
    let rows = answers.rows(List::Tasks, &pc);
    let own: Vec<_> = rows
        .iter()
        .filter(|(_, l)| l.own)
        .map(|(r, _)| r.name.as_str())
        .collect();
    assert_eq!(own, ["own"]);
    let of = |name: &str| &rows.iter().find(|(r, _)| r.name == name).unwrap().1.details;
    assert_eq!(of("hidden").publisher.as_deref(), Some("Example Ltd"));
    assert_eq!(of("gone").why, Some("file not found"));
    assert_eq!(of("mine").file, r"%windir%\system32\own.exe /x");
    pc.only_local_paths_were_asked();
}

/// Microsoft's programs in the Windows folder can be told to run somebody else's file.
#[test]
fn an_entry_that_hands_over_somebody_elses_file_is_shown() {
    let pc = pc();
    let own = r"%windir%\system32\own.exe";
    let mut handed = service("P", own, None);
    handed.parameters = Some(vec![r"%ProgramFiles%\App\app.exe".into()]);
    let mut unknown = service("Q", own, None);
    unknown.parameters = None;
    let started_in = |name: &str, folder: &str| {
        let mut task = task(name, own, "a.dll");
        let folder = format!("<WorkingDirectory>{folder}</WorkingDirectory></Exec>");
        task.xml = task.xml.map(|x| x.replace("</Exec>", &folder));
        task
    };
    let answers = Answers {
        tasks: tasks::Found {
            tasks: vec![
                started_in(r"\Microsoft\Windows\c", r"C:\App"),
                started_in(r"\Microsoft\Windows\d", r"%windir%\system32"),
                task(r"\Microsoft\Windows\a", own, r"%windir%\b.dll,Entry /x"),
                task(r"\Microsoft\Windows\b", own, r"%ProgramFiles%\App\menu.dll"),
            ],
            ..tasks::Found::default()
        },
        services: services::Found {
            services: vec![
                service("M", &format!(r"{own} -k"), None),
                service(
                    "N",
                    &format!(r#""{own}" "C:\Program Files\App\app.exe""#),
                    None,
                ),
                handed,
                unknown,
            ],
            cut: false,
        },
        ..Answers::default()
    };
    let told = |which| -> Vec<(String, bool)> {
        let rows = answers.rows(which, &pc).into_iter();
        rows.map(|(r, l)| (r.name, l.own)).collect()
    };
    let want = |of: &[(&str, bool)]| -> Vec<(String, bool)> {
        of.iter().map(|(n, own)| (n.to_string(), *own)).collect()
    };
    assert_eq!(
        told(List::Tasks),
        want(&[("a", true), ("b", false), ("c", false), ("d", true)])
    );
    assert_eq!(
        told(List::Services),
        want(&[("M", true), ("N", false), ("P", false), ("Q", false)])
    );
    pc.only_local_paths_were_asked();
}

#[test]
fn a_service_goes_by_the_file_that_does_its_work() {
    let pc = pc();
    let host = r"%SystemRoot%\system32\svchost.exe -k netsvcs";
    let answers = Answers {
        services: services::Found {
            services: vec![
                service("A", host, Some(r"%SystemRoot%\system32\own.dll")),
                service("B", host, Some(r"%ProgramFiles%\App\menu.dll")),
                service("C", host, None),
                service("D", r"\\server\share\app.exe", None),
                service("E", r"\??\C:\Program Files\App\app.exe -k", None),
            ],
            cut: false,
        },
        ..Answers::default()
    };
    let rows = answers.rows(List::Services, &pc);
    let told: Vec<_> = rows
        .iter()
        .map(|(r, l)| (r.name.as_str(), l.own, l.details.publisher.as_deref()))
        .collect();
    assert_eq!(
        told,
        [
            ("A", true, Some(MS)),
            ("B", false, Some("Example Ltd")),
            ("C", false, Some(MS)),
            ("D", false, None),
            ("E", false, Some("Example Ltd")),
        ]
    );
    assert_eq!(
        rows[3].1.details.why,
        Some("not on this PC's drives, not looked at")
    );
    pc.only_local_paths_were_asked();
}

#[test]
fn a_menu_entry_is_read_from_the_registry_with_its_icon() {
    let shell = r"Software\Classes\Directory\shell\app";
    let handler = r"Software\Classes\*\shellex\ContextMenuHandlers\Example";
    let class = format!(r"Software\Classes\CLSID\{ID}\InprocServer32");
    let pc = pc()
        .text(Hive::Account, shell, "", "&Open in App")
        .text(
            Hive::Account,
            shell,
            "Icon",
            r"%ProgramFiles%\App\app.exe,-7",
        )
        .text(
            Hive::Account,
            &format!(r"{shell}\command"),
            "",
            r#""C:\Program Files\App\app.exe" "%1""#,
        )
        .text(Hive::Machine, handler, "", ID)
        .text(
            Hive::Machine32,
            &class,
            "",
            r"C:\Program Files\App\menu.dll",
        );
    let rows = Answers::default().rows(List::Menus, &pc);
    let (app, looked) = rows.iter().find(|(r, _)| r.name == "Open in App").unwrap();
    assert_eq!((app.starts.as_str(), app.on), ("Folders", Some(true)));
    let exe = std::path::PathBuf::from(r"C:\Program Files\App\app.exe");
    assert_eq!(
        looked.details.icon.files,
        [(exe.clone(), -7), (exe, 0)],
        "its own icon, then its program's"
    );
    let (_, looked) = rows.iter().find(|(r, _)| r.name == "Example").unwrap();
    assert_eq!(looked.details.publisher.as_deref(), Some("Example Ltd"));
    assert_eq!(rows.len(), 2);
    pc.only_local_paths_were_asked();
}

/// A name can point into a file on another computer: it isn't opened, and the key stands instead.
#[test]
fn no_text_is_loaded_from_another_computer() {
    let asked = RefCell::new(Vec::new());
    let pc = pc()
        .text(
            Hive::Machine,
            r"Software\Classes\Drive\shell\far",
            "",
            r"@\\server\share\a.dll,-1",
        )
        .text(
            Hive::Machine,
            r"Software\Classes\Drive\shell\linked",
            "",
            r"@C:\Far\a.dll,-1",
        )
        .text(
            Hive::Machine,
            r"Software\Classes\Drive\shell\near",
            "",
            "@own.dll,-5",
        );
    let load = |p: &Path, id| {
        asked.borrow_mut().push(p.to_path_buf());
        Some(format!("Text {id}"))
    };
    let from = Sources {
        pc: &pc,
        load: &load,
        tasks: &|| Err("not asked".into()),
        services: &|| Err("not asked".into()),
        packages: &Packages::default,
    };
    let rows = list(List::Menus, &from).unwrap().rows;
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["far", "linked", "Text 5"]);
    assert_eq!(
        *asked.borrow(),
        [std::path::PathBuf::from(r"C:\Windows\System32\own.dll")]
    );
    pc.only_local_paths_were_asked();
    assert!(list(List::Tasks, &from).is_err());
}

#[test]
fn what_a_program_wrote_is_one_readable_line() {
    let pc = pc().text(
        Hive::Machine,
        r"Software\Classes\Drive\shell\odd",
        "",
        "a\u{202e}b\r\nc",
    );
    let rows = Answers::default().rows(List::Menus, &pc);
    assert_eq!(rows[0].0.name, "ab c");
}

#[test]
fn a_packages_file_stays_in_its_folder() {
    let of = |file: &str| {
        find(
            &Runs::InPackage {
                folder: r"C:\Program Files\App".into(),
                file: file.into(),
            },
            &pc(),
        )
    };
    assert_eq!(
        of("menu.dll"),
        Found::File(r"C:\Program Files\App\menu.dll".into())
    );
    assert_eq!(of(r"..\..\Windows\System32\own.dll"), Found::NoFile);
    assert_eq!(of(r"\\server\share\a.dll"), Found::NoFile);
}
