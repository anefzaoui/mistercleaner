//! Each test starts this test program anew, from a folder of the test's own that also holds copies
//! of one of Windows' libraries under other names, and has it say where it loads from.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::super::quiet_errors;
use super::super::tests::{Scratch, scratch};
use super::*;

#[path = "../../../tests/late/mod.rs"]
mod late;

/// What the line of a started program begins with.
const SAID: &str = "said: ";
/// A name Windows' folder doesn't have.
const NOT_WINDOWS: &str = "mcl-not-windows-first.dll";

#[link(name = "opengl32")]
unsafe extern "system" {
    /// Any function of the library, called as the window's code does.
    fn wglGetCurrentContext() -> isize;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    /// Random numbers, the way Rust's own library asks for them on Windows 7.
    fn SystemFunction036(buffer: *mut u8, length: u32) -> u8;
}

/// This program has the app's own code in it, with functions the app's start doesn't use.
#[test]
fn this_programs_first_uses_find_their_functions() {
    let (functions, wrong) = late::functions(&std::env::current_exe().unwrap());
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(functions > 20, "only {functions}");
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

/// What the stand-in `name`, run from `exe`, says; its working folder is the program's.
fn says(exe: &Path, name: &str, set: &[(&str, &str)]) -> String {
    says_in(exe.parent().unwrap(), exe, name, set)
}

/// [`says`], with this working folder.
fn says_in(folder: &Path, exe: &Path, name: &str, set: &[(&str, &str)]) -> String {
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
        .current_dir(folder)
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
        Ok("lacks") => Some(step_with(|_| None, windows_folder())),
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
    use Search::{AsBefore, LeftOut, Refused, Windows};
    let goes_on =
        |search| [Some(false), Some(true), None].map(|e| allowed(Some(search), &[], e).is_ok());
    assert_eq!(goes_on(Windows), [true; 3]);
    assert_eq!(goes_on(LeftOut), [true; 3]);
    assert_eq!(goes_on(AsBefore), [true, false, false]);
    assert_eq!(goes_on(Refused), [true, false, false]);
    // Only a Windows that lacks the setting is said to lack the update.
    let cause = |search| allowed(search, &[], Some(true)).unwrap_err().cause;
    assert_eq!(cause(Some(AsBefore)), Cause::Update);
    assert_eq!(cause(Some(Refused)), Cause::Libraries);
    assert!(allowed(None, &[], Some(false)).is_err(), "no first step");
}

/// A failed load ahead counts as a refused setting does: also when Windows doesn't say whether the
/// copy has administrator rights.
#[test]
fn a_failed_load_stops_a_copy_that_can_t_tell_its_rights() {
    let failed = [NotAhead {
        name: UNHEEDING,
        why: "a test".into(),
    }];
    let answer = |elevated| allowed(Some(Search::Windows), &failed, elevated);
    assert_eq!(answer(None).unwrap_err().cause, Cause::Libraries);
    assert_eq!(answer(Some(true)).unwrap_err().cause, Cause::Libraries);
    assert!(answer(Some(false)).is_ok());
}

/// A Windows that has the setting and doesn't take it.
#[test]
fn a_refused_setting_is_told_from_a_missing_one() {
    // It takes what the real one takes: in 32 bits, the function called takes its arguments off the stack.
    unsafe extern "system" fn refuses(_flags: u32) -> i32 {
        0
    }
    let refused = |_: &CStr| {
        // SAFETY: a look-up's plain type; `system_dlls_only` gives the function its own back before the call.
        Some(unsafe {
            std::mem::transmute::<
                unsafe extern "system" fn(u32) -> i32,
                unsafe extern "system" fn() -> isize,
            >(refuses)
        })
    };
    assert_eq!(system_dlls_only(refused), Search::Refused);
    assert_eq!(system_dlls_only(|_| None), Search::AsBefore);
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

/// Whether Windows' own [`UNHEEDING`] is in the program now, whichever a name alone finds.
fn own_is_there() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let path = windows_folder().unwrap().join(UNHEEDING);
    let path = super::super::wide(path.to_str().unwrap());
    // SAFETY: a NUL-terminated path.
    !unsafe { GetModuleHandleW(path.as_ptr()) }.is_null()
}

/// The library the setting doesn't cover. `MCL_TEST_BEFORE`: one is loaded before the step already,
/// Windows' own ("Windows") or another ("another").
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_random() {
    quiet_errors();
    match std::env::var("MCL_TEST_BEFORE").as_deref() {
        Ok("Windows") => drop(load(&system_dll(UNHEEDING)).unwrap()),
        Ok("another") => drop(by_name(UNHEEDING)),
        _ => {}
    }
    let before = from(UNHEEDING);
    let search = step_as_told();
    let (there, after) = (own_is_there(), from(UNHEEDING));
    // Asked only where the answer is Windows' own: another can't give any.
    let given = (after != "the program's folder").then(|| {
        let mut numbers = [0; 8];
        // SAFETY: `numbers` holds its length.
        unsafe { SystemFunction036(numbers.as_mut_ptr(), numbers.len() as u32) != 0 }
    });
    println!("{SAID}{before}|{search:?}, there: {there}|{after}, numbers: {given:?}");
}

/// It is there right after the first step, before anything asks for it: only that helps on
/// Windows 7. A Windows, or this test program itself, may have loaded one before the step: then
/// only that Windows' own is there can be checked, not that the step brought it.
#[test]
fn the_library_the_setting_doesn_t_cover_is_loaded_ahead() {
    let (_dir, exe) = copied(&[UNHEEDING]);
    let name = "win32::first::tests::stand_in_random";
    for (windows, search) in [("has it", "Windows"), ("lacks", "AsBefore")] {
        for loaded in ["", "Windows", "another"] {
            let set = [("MCL_TEST_WINDOWS", windows), ("MCL_TEST_BEFORE", loaded)];
            let said = says(&exe, name, &set);
            let [before, step, asked] = said.split('|').collect::<Vec<_>>()[..] else {
                panic!("{said}");
            };
            // Holds whatever was loaded before.
            assert_eq!(step, format!("Some({search}), there: true"), "{said}");
            if before == "the program's folder" {
                eprintln!("{loaded:?}: another was there before the step; not asked for numbers");
                continue;
            }
            if before != "nowhere" {
                eprintln!("{loaded:?}: there before the step; that the step loads it isn't shown");
            }
            assert_eq!(asked, "Windows, numbers: Some(true)", "{said}");
        }
    }
}

/// Windows' folder as `MCL_TEST_FOLDER` has it: what the step came to, whether a copy with and one
/// without administrator rights goes on, and what the log gets.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_folder() {
    #[derive(Clone, Default)]
    struct Log(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Log {
        fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(text)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    quiet_errors();
    let folder = std::env::var_os("MCL_TEST_FOLDER").map(PathBuf::from);
    let search = step_with(super::super::own::kernel32, folder);
    let may = |elevated| match allowed(Some(search), not_ahead(), Some(elevated)) {
        Ok(()) => "goes on".to_owned(),
        Err(no) => format!("stops, {:?}, {}", no.cause, no.why),
    };
    let writer = Log::default();
    let kept = writer.0.clone();
    let _on = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    );
    before_the_window().unwrap();
    let log = String::from_utf8(kept.lock().unwrap().clone()).unwrap();
    let warned = log.lines().filter(|l| l.contains(" WARN ")).count();
    let named = log.contains(UNHEEDING);
    println!(
        "{SAID}{search:?}|{}|{}|warned: {warned}, named: {named}",
        may(true),
        may(false)
    );
}

/// What [`stand_in_folder`] says of a Windows' folder made by `fill`.
fn with_folder(fill: impl FnOnce(&Path)) -> Vec<String> {
    let folder = scratch();
    fill(folder.path());
    let exe = std::env::current_exe().unwrap();
    let name = "win32::first::tests::stand_in_folder";
    let set = [("MCL_TEST_FOLDER", folder.path().to_str().unwrap())];
    let said = says(&exe, name, &set);
    said.split('|').map(str::to_owned).collect()
}

/// A failure isn't silent: with administrator rights the copy ends and says why, without them it
/// goes on and the log says it.
#[test]
fn a_library_that_can_t_be_loaded_ahead_is_told() {
    let said = with_folder(|folder| {
        std::fs::write(folder.join(UNHEEDING), "no library").unwrap();
    });
    assert_eq!(said[0], "Windows");
    let why =
        format!("stops, Libraries, started as administrator, and Windows' own {UNHEEDING} can't");
    assert!(said[1].starts_with(&why), "{said:?}");
    assert_eq!(said[2..], ["goes on", "warned: 1, named: true"]);
}

/// A Windows without the library has nothing that asks for it: no start is stopped, nothing logged.
#[test]
fn a_windows_without_the_library_goes_on() {
    let said = with_folder(|_| ());
    let all = ["Windows", "goes on", "goes on", "warned: 0, named: false"];
    assert_eq!(said, all);
}

/// Windows' folder that isn't known is a failure, not a Windows without the library.
#[test]
fn a_folder_that_isn_t_known_is_an_error() {
    assert!(ahead(None, UNHEEDING).is_err());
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

/// A library that only the working folder has, asked for by its name.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_work() {
    quiet_errors();
    let search = step_as_told();
    by_name(NOT_WINDOWS);
    println!("{SAID}{search:?}: {}", from(NOT_WINDOWS));
}

#[test]
fn the_working_folder_isn_t_looked_in() {
    let (_dir, exe, folder) = with_work(&[NOT_WINDOWS]);
    let name = "win32::first::tests::stand_in_work";
    for (windows, said) in [
        ("before", "None: another folder"),
        ("lacks", "Some(AsBefore): nowhere"),
        ("has it", "Some(Windows): nowhere"),
    ] {
        let set = [("MCL_TEST_WINDOWS", windows)];
        assert_eq!(says_in(&folder, &exe, name, &set), said, "{windows}");
    }
}
