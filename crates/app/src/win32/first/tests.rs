//! Each test starts this test program anew, from a folder of the test's own that also holds copies
//! of one of Windows' libraries under other names, and has it say where it loads from.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::super::quiet_errors;
use super::super::tests::{Scratch, scratch};
use super::*;

/// What the line of a started program begins with.
const SAID: &str = "said: ";
/// A name Windows' folder doesn't have.
const NOT_WINDOWS: &str = "mcl-not-windows-first.dll";

#[link(name = "opengl32")]
unsafe extern "system" {
    /// Any function of the library, called as the window's code does.
    fn wglGetCurrentContext() -> isize;
}

fn system_dll(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join(name)
}

/// This test program in a folder of its own, with a harmless library under each name.
fn copied(names: &[&str]) -> (Scratch, PathBuf) {
    let dir = scratch();
    let exe = dir.path().join("app.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    for name in names {
        std::fs::copy(system_dll("version.dll"), dir.path().join(name)).unwrap();
    }
    (dir, exe)
}

/// What the stand-in `name`, run from `exe`, says.
fn says(exe: &Path, name: &str, set: &[(&str, &str)]) -> String {
    let out = Command::new(exe)
        .args([
            "--exact",
            name,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_remove("MCL_FIRST_STEP")
        .envs(set.iter().copied())
        .current_dir(exe.parent().unwrap())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{:?}: {text}", out.status);
    let (_, said) = text.split_once(SAID).expect("nothing said");
    said.lines().next().unwrap().to_owned()
}

/// Where the loaded library `name` came from.
fn from(name: &str) -> &'static str {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let wide = super::super::wide(name);
    let mut path = [0u16; 1024];
    // SAFETY: a NUL-terminated name; `path` holds its length.
    let n = unsafe {
        let module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            return "nowhere";
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32)
    };
    let path = PathBuf::from(String::from_utf16_lossy(&path[..n as usize]));
    let own = std::env::current_exe().unwrap();
    // Windows writes one folder now `System32`, now `SYSTEM32`.
    let folder = path.parent().unwrap().as_os_str();
    if folder.eq_ignore_ascii_case(own.parent().unwrap()) {
        "the program's folder"
    } else if folder.eq_ignore_ascii_case(system_dll("x").parent().unwrap()) {
        "Windows"
    } else {
        "another folder"
    }
}

/// Asks for the library `name` as code that knows its name only does.
fn by_name(name: &str) -> HMODULE {
    let name = super::super::wide(name);
    // SAFETY: a NUL-terminated name.
    unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(name.as_ptr()) }
}

#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_by_name() {
    quiet_errors();
    let search = step();
    by_name(NOT_WINDOWS);
    println!("{SAID}{search:?}, {}", from(NOT_WINDOWS));
}

#[test]
fn a_name_is_looked_for_in_windows_folder_only() {
    let (_dir, exe) = copied(&[NOT_WINDOWS]);
    let name = "win32::first::tests::stand_in_by_name";
    assert_eq!(says(&exe, name, &[]), "Windows, nowhere");
    // The comparison copy: as it was before there was a first step.
    assert_eq!(
        says(&exe, name, &[("MCL_FIRST_STEP", "off")]),
        "LeftOut, the program's folder"
    );
}

#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_opengl_name() {
    step();
    println!("{SAID}{:?}", std::env::var_os(OPENGL_NAME));
}

#[test]
fn another_opengl_isn_t_taken_from_the_environment() {
    let exe = std::env::current_exe().unwrap();
    let name = "win32::first::tests::stand_in_opengl_name";
    assert_eq!(says(&exe, name, &[(OPENGL_NAME, "other.dll")]), "None");
}

/// The first step as `MCL_TEST_WINDOWS` has it: a Windows that has the setting, one without it
/// ("lacks"), or no first step yet ("before").
fn step_as_told() -> Option<Search> {
    match std::env::var("MCL_TEST_WINDOWS").as_deref() {
        Ok("lacks") => Some(step_with(|_| None)),
        Ok("before") => None,
        _ => Some(step()),
    }
}

/// A library left for its first use.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_late() {
    quiet_errors();
    let search = step_as_told();
    let before = from("opengl32.dll");
    // SAFETY: it only reads the thread's state.
    let context = unsafe { wglGetCurrentContext() };
    println!(
        "{SAID}{search:?}: {before}, then {}, {context}",
        from("opengl32.dll")
    );
}

#[test]
fn a_late_library_comes_from_windows_folder() {
    let (_dir, exe) = copied(&["opengl32.dll"]);
    let name = "win32::first::tests::stand_in_late";
    for (windows, search) in [
        ("has it", "Some(Windows)"),
        ("lacks", "Some(AsBefore)"),
        ("before", "None"),
    ] {
        assert_eq!(
            says(&exe, name, &[("MCL_TEST_WINDOWS", windows)]),
            format!("{search}: nowhere, then Windows, 0")
        );
    }
}

/// The library picked before the window is the one code that knows only its name gets.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_picked() {
    quiet_errors();
    step_as_told();
    let own = std::env::current_exe().unwrap();
    let folder = std::env::var_os("MCL_TEST_PICKED").map(|_| own.parent().unwrap());
    let picked = opengl(folder);
    let named = by_name("opengl32.dll");
    println!(
        "{SAID}{picked:?}, {}, the same: {}",
        from("opengl32.dll"),
        named as usize == OPENGL.get().copied().unwrap_or_default()
    );
}

#[test]
fn the_opengl_picked_is_the_one_used() {
    let (_dir, exe) = copied(&["opengl32.dll"]);
    let name = "win32::first::tests::stand_in_picked";
    for windows in ["has it", "lacks"] {
        let windows = ("MCL_TEST_WINDOWS", windows);
        assert_eq!(
            says(&exe, name, &[windows]),
            "Ok(()), Windows, the same: true",
            "{windows:?}"
        );
        assert_eq!(
            says(&exe, name, &[windows, ("MCL_TEST_PICKED", "1")]),
            "Ok(()), the program's folder, the same: true",
            "{windows:?}"
        );
    }
}

#[test]
fn an_opengl_that_isn_t_there_is_an_error() {
    let dir = scratch();
    assert!(opengl(Some(dir.path())).is_err());
    assert!(opengl(Some(Path::new("relative"))).is_err());
    assert!(OPENGL.get().is_none(), "nothing is picked");
}

/// Only a copy with administrator rights, or one that can't tell, waits for the update.
#[test]
fn a_copy_with_rights_needs_the_setting() {
    use Search::{AsBefore, LeftOut, Windows};
    let opens = |search| [Some(false), Some(true), None].map(|e| may_open(search, e).is_ok());
    assert_eq!(opens(Windows), [true; 3]);
    assert_eq!(opens(LeftOut), [true; 3]);
    assert_eq!(opens(AsBefore), [true, false, false]);
    let no = may_open(AsBefore, Some(true)).unwrap_err();
    assert_eq!(no.cause, Cause::Update);
}

/// What code that knows only a name gets, on a Windows without the setting too.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_ahead() {
    quiet_errors();
    let search = step_as_told();
    let got = BY_NAME.map(|name| {
        by_name(name);
        from(name)
    });
    println!("{SAID}{search:?}: {got:?}");
}

#[test]
fn a_library_asked_for_by_name_is_windows_own() {
    let (_dir, exe) = copied(&BY_NAME);
    let name = "win32::first::tests::stand_in_ahead";
    for (windows, search) in [("has it", "Windows"), ("lacks", "AsBefore")] {
        assert_eq!(
            says(&exe, name, &[("MCL_TEST_WINDOWS", windows)]),
            format!("Some({search}): {:?}", ["Windows"; BY_NAME.len()])
        );
    }
}

/// A made-up program of somebody else's: it has no first step, and says where a library comes from
/// that it knows by name only.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_another() {
    quiet_errors();
    by_name(NOT_WINDOWS);
    println!("{SAID}{}", from(NOT_WINDOWS));
}

/// Starts that program with its library in the working folder, plainly and by [`starting_another`].
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_starts_another() {
    step_as_told();
    let folder = PathBuf::from(std::env::var_os("MCL_TEST_FOLDER").unwrap());
    let start = || {
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "win32::first::tests::stand_in_another"])
            .args(["--ignored", "--nocapture", "--test-threads=1"])
            .current_dir(&folder)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let (_, said) = text.split_once(SAID).expect("nothing said");
        said.lines().next().unwrap().to_owned()
    };
    println!("{SAID}{}; {}", start(), starting_another(start));
}

/// A program folder and, in it, a working folder with a harmless library under each name.
fn with_work(names: &[&str]) -> (Scratch, PathBuf, PathBuf) {
    let (dir, exe) = copied(&[]);
    let folder = dir.path().join("work");
    std::fs::create_dir(&folder).unwrap();
    for name in names {
        std::fs::copy(system_dll("version.dll"), folder.join(name)).unwrap();
    }
    (dir, exe, folder)
}

#[test]
fn another_program_finds_its_libraries_as_ever() {
    let (_dir, exe, folder) = with_work(&[NOT_WINDOWS]);
    let name = "win32::first::tests::stand_in_starts_another";
    for windows in ["before", "has it", "lacks"] {
        let set = [
            ("MCL_TEST_WINDOWS", windows),
            ("MCL_TEST_FOLDER", folder.to_str().unwrap()),
        ];
        let said = says(&exe, name, &set);
        // Whether the plain start is any different is up to Windows: its documentation says so, and
        // Windows 11 doesn't do it.
        let (plain, ours) = said.split_once("; ").unwrap();
        assert_eq!(ours, "another folder", "{windows}");
        if windows != "lacks" {
            assert_eq!(plain, "another folder", "{windows}");
        }
        println!("{windows}: a plain start finds it in {plain}");
    }
}

/// One name for each time a library is asked for: once loaded, it is found wherever it came from.
const THREE: [&str; 3] = [
    "mcl-not-windows-1.dll",
    "mcl-not-windows-2.dll",
    "mcl-not-windows-3.dll",
];

/// Whether this program itself looks in its working folder: before, during and after another start.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_during_another() {
    quiet_errors();
    step_as_told();
    std::env::set_current_dir(std::env::var_os("MCL_TEST_FOLDER").unwrap()).unwrap();
    let look = |name: &str| {
        by_name(name);
        from(name)
    };
    let before = look(THREE[0]);
    let during = starting_another(|| look(THREE[1]));
    println!("{SAID}{before}; {during}; {}", look(THREE[2]));
}

#[test]
fn the_working_folder_counts_only_while_another_starts() {
    let (_dir, exe, folder) = with_work(&THREE);
    let name = "win32::first::tests::stand_in_during_another";
    for (windows, said) in [
        ("lacks", "nowhere; another folder; nowhere"),
        ("has it", "nowhere; nowhere; nowhere"),
    ] {
        let set = [
            ("MCL_TEST_WINDOWS", windows),
            ("MCL_TEST_FOLDER", folder.to_str().unwrap()),
        ];
        assert_eq!(says(&exe, name, &set), said, "{windows}");
    }
}
