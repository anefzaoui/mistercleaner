//! The built program, started from a folder that also holds files with the names of the libraries it
//! needs: it starts as it does without them, since it takes Windows' own from Windows' folder.
#![cfg(windows)]

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Libraries the program uses, in one build or another.
const NAMES: [&str; 16] = [
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "combase.dll",
    "crypt32.dll",
    "dbghelp.dll",
    "dwmapi.dll",
    "iphlpapi.dll",
    "opengl32.dll",
    "pdh.dll",
    "powrprof.dll",
    "uiautomationcore.dll",
    "uxtheme.dll",
    "vcruntime140.dll",
    "version.dll",
    "winhttp.dll",
    "wtsapi32.dll",
];

/// The C runtime is in the program when it is built for other people. A plain build takes the one
/// installed on the computer it was built on, by these names.
const RUNTIME: [&str; 2] = ["vcruntime140.dll", "vcruntime140_1.dll"];

/// The only libraries the built program may need before its first line runs: Windows 7 keeps each
/// of them loaded or in its own list. Every other one is loaded at first use (build.rs, `LATE`).
const FROM_THE_START: [&str; 12] = [
    "advapi32.dll",
    "gdi32.dll",
    "imm32.dll",
    "kernel32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "setupapi.dll",
    "shell32.dll",
    "shlwapi.dll",
    "user32.dll",
    "ws2_32.dll",
];

/// The libraries a program file names: those Windows loads before it starts, and those of its first
/// uses.
fn libraries(exe: &Path) -> (Vec<String>, Vec<String>) {
    let file = std::fs::read(exe).unwrap();
    let u16_at = |at: usize| usize::from(u16::from_le_bytes([file[at], file[at + 1]]));
    let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let pe = u32_at(0x3c);
    let (sections, optional) = (u16_at(pe + 6), pe + 24);
    let tables = optional + if u16_at(optional) == 0x20b { 112 } else { 96 };
    let first = optional + u16_at(pe + 20);
    // Where a place in the loaded program is in the file.
    let at = |place: usize| {
        (0..sections)
            .map(|i| first + 40 * i)
            .find_map(|s| {
                let (size, from) = (u32_at(s + 8).max(u32_at(s + 16)), u32_at(s + 12));
                (from..from + size)
                    .contains(&place)
                    .then(|| place - from + u32_at(s + 20))
            })
            .unwrap()
    };
    // The rows of a table are `row` long, each with the place of its library's name at `name`.
    let names = |table: usize, row: usize, name: usize| -> Vec<String> {
        let start = u32_at(tables + 8 * table);
        if start == 0 {
            return Vec::new();
        }
        (at(start)..)
            .step_by(row)
            .map(|r| u32_at(r + name))
            .take_while(|n| *n != 0)
            .map(|n| {
                let text = file[at(n)..].split(|b| *b == 0).next().unwrap();
                String::from_utf8_lossy(text).to_lowercase()
            })
            .collect()
    };
    (names(1, 20, 12), names(13, 32, 4))
}

#[test]
fn the_program_needs_few_libraries_from_the_start() {
    let (start, later) = libraries(Path::new(env!("CARGO_BIN_EXE_mistercleaner")));
    assert!(start.iter().any(|n| n == "kernel32.dll"), "{start:?}");
    // Names that Windows 8 and later answer themselves: no files. Windows 7's build has none.
    let no_file = |n: &str| !cfg!(target_vendor = "win7") && n.starts_with("api-ms-win-");
    let plain = |n: &str| !cfg!(target_feature = "crt-static") && RUNTIME.contains(&n);
    let more: Vec<&String> = start
        .iter()
        .filter(|n| !FROM_THE_START.contains(&n.as_str()) && !no_file(n) && !plain(n))
        .collect();
    assert!(more.is_empty(), "not in build.rs' LATE: {more:?}");
    assert!(later.iter().any(|n| n == "opengl32.dll"), "{later:?}");
}

/// How the program ends as a crash monitor told nothing: at once, without a window.
fn ends(exe: &Path) -> Option<i32> {
    let mut child = Command::new(exe)
        .arg("--crash-monitor")
        .current_dir(exe.parent().unwrap())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > limit {
            let _ = child.kill();
            break child.wait().ok().and(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    status.and_then(|s| s.code())
}

#[test]
fn files_beside_the_program_don_t_change_its_start() {
    // A program that can't start ends without Windows' message on the screen: the setting is passed
    // on to the programs started from here.
    #[allow(unsafe_code)]
    // SAFETY: a setting of this process, no pointers.
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        };
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("app.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_mistercleaner"), &exe).unwrap();
    let alone = ends(&exe);
    assert!(
        alone.is_some_and(|code| (0..256).contains(&code)),
        "{alone:?}"
    );
    // Windows' own, harmless, and without the functions the program needs of the others.
    let harmless = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("lz32.dll");
    let plain = |n: &str| !cfg!(target_feature = "crt-static") && RUNTIME.contains(&n);
    for name in NAMES.into_iter().filter(|n| !plain(n)) {
        std::fs::copy(&harmless, dir.path().join(name)).unwrap();
    }
    assert_eq!(ends(&exe), alone);
}
