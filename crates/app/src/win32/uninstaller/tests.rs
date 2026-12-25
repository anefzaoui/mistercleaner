//! What can be checked of this without starting anything. The start itself runs in a test machine
//! only (`vm_...`), on a made-up uninstaller put there for it.

use super::super::{in_a_virtual_machine, tests::scratch};
use super::*;

/// Not opened, as for every test: only a test build that was asked to, and only in a virtual machine:
/// somebody's work machine may be one too. A release doesn't even ask.
#[test]
fn it_is_closed_outside_a_test_build_asked_to_in_a_virtual_machine() {
    for (opened, test_build, asked, machine, may) in [
        (false, false, true, true, false),
        (false, true, false, true, false),
        (false, true, true, false, false),
        (false, true, true, true, true),
        (true, false, false, false, true),
    ] {
        let may_it = may_start(opened, test_build, &|| asked, &|| machine);
        assert_eq!(may_it, may, "{opened} {test_build} {asked} {machine}");
    }
    let nothing = || panic!("a release asks nothing");
    may_start(false, false, &nothing, &nothing);
}

#[test]
fn only_a_plain_yes_asks_for_it() {
    assert!(is_yes(Some(OsStr::new("1"))));
    for no in [None, Some(""), Some("0"), Some("yes"), Some(" 1")] {
        assert!(!is_yes(no.map(OsStr::new)), "{no:?}");
    }
}

/// This very build, the tests' own, on the PC it runs on: closed although the constant is open, and as
/// nobody asked, a Hyper-V machine is closed as well.
#[test]
fn this_pc_starts_none() {
    assert!(!is_open());
}

/// The real starter refuses by itself, whatever page or rule asked it. The program doesn't exist, so
/// one that forgot to refuse says so.
#[test]
fn a_closed_starter_starts_nothing() {
    let what = Start {
        file: r"C:\No such folder of Mister Cleaner\un.exe".into(),
        arguments: String::new(),
        folder: r"C:\No such folder of Mister Cleaner".into(),
        product: None,
    };
    let said = Windows.start(&what).err().unwrap();
    assert_eq!(said, Not::Closed);
}

/// With an administrator's rights a program isn't "opened": what that starts, the account's
/// programs can change.
#[test]
fn more_rights_go_by_the_path_alone() {
    assert_eq!((way(true), way(false)), (Way::Path, Way::Shell));
}

/// Each step to the program is judged: a link anywhere, a file or its folder that can be changed at
/// all, a folder above that can be replaced, and one that can't be looked at.
#[test]
fn every_step_to_the_program_counts() {
    const SAFE: Seen = Seen {
        link: false,
        whole: true,
        stays: true,
    };
    // A folder above may get new entries, as `C:\` does.
    const ABOVE: Seen = Seen {
        whole: false,
        ..SAFE
    };
    let file = Path::new(r"C:\Programs\Example\un.exe");
    let steps: Vec<&Path> = file.ancestors().collect();
    assert_eq!(steps.len(), 4);
    let with = |n: usize, odd: Option<Seen>| {
        all_kept(file, &|at| {
            let up = steps.iter().position(|s| *s == at).unwrap();
            match up == n {
                true => odd,
                false if up < 2 => Some(SAFE),
                false => Some(ABOVE),
            }
        })
    };
    assert!(with(9, None));
    for n in 0..4 {
        assert!(!with(n, Some(Seen { link: true, ..SAFE })), "link at {n}");
        assert!(!with(n, None), "not known at {n}");
        let loose = Seen {
            whole: false,
            stays: false,
            ..SAFE
        };
        assert!(!with(n, Some(loose)), "can be replaced at {n}");
        assert_eq!(with(n, Some(ABOVE)), n >= 2, "new entries at {n}");
    }
}

/// Windows' own programs are out of the account's reach, what is in its folders isn't; and a link is
/// seen as one.
#[test]
fn what_only_administrators_change() {
    let windows = super::super::system_dir().unwrap();
    let own = windows.join("System32").join("msiexec.exe");
    assert!(only_administrators_change(&own));
    assert!(!only_administrators_change(&windows.join("no such file")));
    let scratch = scratch();
    let file = scratch.path().join("un.exe");
    std::fs::write(&file, "made up").unwrap();
    assert!(!only_administrators_change(&file));
    let link = scratch.path().join("link");
    let target = scratch.path().join("target");
    std::fs::create_dir(&target).unwrap();
    super::super::tests::junction(&link, &target);
    assert!(seen(&link).unwrap().link && !seen(&target).unwrap().link);
}

/// Every source of the workspace's app but the tests: its path and text.
fn sources() -> Vec<(String, String)> {
    fn into(dir: &Path, found: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, name) = (entry.path(), entry.file_name());
            if path.is_dir() && name != "tests" {
                into(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") && name != "tests.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                found.push((path.to_string_lossy().replace('\\', "/"), text));
            }
        }
    }
    let mut found = Vec::new();
    into(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert!(found.len() > 50, "{} files", found.len());
    found
}

/// One place starts uninstallers, one place gives it the person's yes, and Windows' command for
/// silent uninstalls is read nowhere.
#[test]
fn one_place_starts_and_one_place_says_yes() {
    let all = sources();
    let only = |what: &str| -> Vec<&str> {
        let have = all.iter().filter(|(_, text)| text.contains(what));
        let names = have.map(|(path, _)| path.rsplit_once("/src/").unwrap().1);
        names.collect()
    };
    let (starter, page) = ("win32/uninstaller.rs", "pages/tools/uninstall/asking.rs");
    assert_eq!(only("ShellExecuteExW"), [starter]);
    assert_eq!(only("impl Starter for"), [starter]);
    assert_eq!(only("uninstaller::go("), [page]);
    assert_eq!(only("run::go("), [starter]);
    assert_eq!(only("question.yes()"), [page]);
    assert_eq!(only(".yes()"), [page]);
    assert_eq!(only("QuietUninstallString"), [""; 0]);
    let text = |name| &all.iter().find(|(p, _)| p.ends_with(name)).unwrap().1;
    assert_eq!(text(page).matches(".yes()").count(), 1);
    // The constant is asked where the start is, not only at the button.
    let packed: String = text(starter).split_whitespace().collect();
    let asks = "may_start(opened,test_build,";
    assert_eq!(packed.matches(asks).count(), 1);
    let opened = "letopened=crate::abilities::UNINSTALL&&!cfg!(test);";
    assert_eq!(packed.matches(opened).count(), 1);
    assert_eq!(text(starter).matches("may_start(").count(), 2);
    assert_eq!(text(starter).matches("by_the_shell(").count(), 2);
    assert_eq!(text(starter).matches("by_its_path(").count(), 2);
}

/// Whatever starts a program stands in a file that is named here with why; the tests may start some.
#[test]
fn what_starts_a_program_is_known() {
    let ways = [
        "Command::new(",
        "CreateProcess",
        "ShellExecute",
        "ShellRun",
        "IShellDispatch",
        "WinExec(",
        "Win32_Process",
    ];
    let all = sources();
    let known: Vec<&str> = all
        .iter()
        .filter(|(_, text)| {
            // Without its tests, which end where a line is their closing brace alone.
            let tests = ["\nmod tests {", "\npub(crate) mod tests {"];
            let (own, after) = match tests.iter().find_map(|t| text.split_once(t)) {
                Some((own, rest)) => (own, rest.split_once("\n}").map_or("", |r| r.1)),
                None => (text.as_str(), ""),
            };
            let own = [own, after].concat();
            let code = own.lines().map(|l| l.split("//").next().unwrap());
            code.into_iter().any(|l| ways.iter().any(|w| l.contains(w)))
        })
        .map(|(path, _)| path.rsplit_once("/src/").unwrap().1)
        .collect();
    let mut known = known;
    known.sort_unstable();
    assert_eq!(
        known,
        [
            // Web pages and folders, by the desktop's own shell.
            "win32.rs",
            // Mister Cleaner itself: its helper for restore points.
            "win32/changes/start.rs",
            // A program's own uninstaller, after the question.
            "win32/uninstaller.rs",
        ],
        "a new place that starts a program: say here what it starts, and why it needs no question"
    );
}

/// How a process stands: this one runs, and so the wait gives up; and there is one that Windows gave
/// none for.
#[test]
fn a_running_process_is_open_and_none_is_unseen() {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    let rights = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: a plain call for this process.
    let own = unsafe { OpenProcess(rights, 0, std::process::id()) };
    assert!(!own.is_null());
    // SAFETY: just opened, and owned once.
    let mut own = Process(Some(unsafe { OwnedHandle::from_raw_handle(own as _) }));
    assert_eq!(own.wait(Duration::from_millis(20)), Stands::Open);
    assert_eq!(Process(None).wait(Duration::MAX), Stands::Unseen);
}

/// This test program itself, asked only for one test's name: it ends, and its code is told.
#[test]
fn a_process_that_ended_is_closed_with_its_code() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for (argument, code) in [("--list", 0), ("--no-such-option", 101)] {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["no_test_has_this_name", argument])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut it = Process(Some(child.into()));
        let ended = it.wait(Duration::from_secs(60));
        assert_eq!(ended, Stands::Closed(code), "{argument}");
    }
}

/// In a test machine: every entry whose name starts with `MCL_VM_NAME` is asked for and started
/// with the real way, one after the other, and what is told is printed for the script that put
/// the made-up uninstallers there. `MCL_VM_ANSWER=no` only prints what would be started.
#[test]
#[ignore = "starts uninstallers: only in a test machine"]
fn vm_made_up_uninstallers() {
    use crate::tools::uninstall::programs;
    use crate::tools::uninstall::run::Question;
    assert!(in_a_virtual_machine(), "only in a test machine");
    assert!(is_open(), "only where the script asked for it");
    let starts = std::env::var("MCL_VM_NAME").expect("what the made-up programs' names start with");
    assert!(
        starts.starts_with("Mister Cleaner Test"),
        "made-up ones only"
    );
    let yes = std::env::var("MCL_VM_ANSWER").as_deref() == Ok("yes");
    // The name of the test may stand on this line already.
    println!();
    println!(
        "RAISED\t{}\tMORE\t{}",
        super::super::is_elevated() == Some(true),
        has_more_rights()
    );
    for program in programs(&ThisPc).programs {
        if !program.name.starts_with(&starts) {
            continue;
        }
        let name = program.name.clone();
        let start = match look(&program) {
            Ok(start) => start,
            Err(why) => {
                println!("NOT\t{name}\t{why:?}");
                continue;
            }
        };
        println!("ASKS\t{name}\t{}", start.command());
        if !yes {
            continue;
        }
        let looks = std::cell::Cell::new(0);
        go(Question { program, start }.yes(), &|news| {
            if news != News::Looking {
                println!("TOLD\t{name}\t{news:?}");
            }
            // Ten looks, 20 seconds, are enough for the made-up ones.
            looks.set(looks.get() + usize::from(news == News::Looking));
            looks.get() < 10
        });
    }
}
