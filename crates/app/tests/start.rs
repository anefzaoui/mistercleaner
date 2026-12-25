//! The built program, started from a folder that also holds files with the names of the libraries it
//! needs: it starts as it does without them, since it takes Windows' own from Windows' folder.
#![cfg(windows)]

mod late;

use std::collections::BTreeMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Libraries the program uses, in one build or another, itself or through Windows' own.
const NAMES: [&str; 19] = [
    "advapi32.dll",
    "bcrypt.dll",
    "combase.dll",
    "crypt32.dll",
    "cryptbase.dll",
    "dbghelp.dll",
    "dwmapi.dll",
    "dxcore.dll",
    "iphlpapi.dll",
    "kernelbase.dll",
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

/// The random numbers' library since Windows 8. The Windows 7 build must not know it, and neither may
/// its tests (tools/ci/win7_imports.py).
#[cfg(not(target_vendor = "win7"))]
const RANDOM: Option<&str> = Some("bcryptprimitives.dll");
#[cfg(target_vendor = "win7")]
const RANDOM: Option<&str> = None;

/// The C runtime is in the program when it is built for other people. A plain build takes the one
/// installed on the computer it was built on, by these names.
const RUNTIME: [&str; 2] = ["vcruntime140.dll", "vcruntime140_1.dll"];

/// The only libraries the built program may need before its first line runs: Windows 7 keeps each
/// of them loaded or in its own list. Every other one is loaded at first use (build.rs, `LATE`).
const FROM_THE_START: [&str; 11] = [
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

/// Where Windows' own libraries may pass the start's functions on to: the ones above, and this one,
/// which kernel32 needs itself.
const PASSED_ON: &str = "kernelbase.dll";

/// A program or library file.
struct Pe(Vec<u8>);

/// A function of a library, as a program asks for it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Function {
    Name(String),
    Number(usize),
}

impl Pe {
    fn read(path: &Path) -> Pe {
        Pe(std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
    }

    fn u16_at(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes([self.0[at], self.0[at + 1]]))
    }

    fn u32_at(&self, at: usize) -> usize {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap()) as usize
    }

    /// Its second header, and whether it is a 64-bit file.
    fn header(&self) -> (usize, bool) {
        let at = self.u32_at(0x3c) + 24;
        (at, self.u16_at(at) == 0x20b)
    }

    /// Where a place in the loaded file is in the file.
    fn at(&self, place: usize) -> usize {
        let (header, _) = self.header();
        let first = header + self.u16_at(header - 4);
        (0..self.u16_at(header - 18))
            .map(|i| first + 40 * i)
            .find_map(|s| {
                let size = self.u32_at(s + 8).max(self.u32_at(s + 16));
                let from = self.u32_at(s + 12);
                (from..from + size)
                    .contains(&place)
                    .then(|| place - from + self.u32_at(s + 20))
            })
            .unwrap()
    }

    fn text(&self, place: usize) -> String {
        let text = self.0[self.at(place)..].split(|b| *b == 0).next().unwrap();
        String::from_utf8_lossy(text).into_owned()
    }

    /// Table `n`: its place and its length.
    fn table(&self, n: usize) -> (usize, usize) {
        let (header, wide) = self.header();
        let at = header + if wide { 112 } else { 96 } + 8 * n;
        (self.u32_at(at), self.u32_at(at + 4))
    }

    /// The rows of table `n`, each `row` long, with its library's name, whose place is at `name`.
    fn rows(&self, n: usize, row: usize, name: usize) -> Vec<(usize, String)> {
        let (start, _) = self.table(n);
        if start == 0 {
            return Vec::new();
        }
        (self.at(start)..)
            .step_by(row)
            .take_while(|r| self.u32_at(r + name) != 0)
            .map(|r| (r, self.text(self.u32_at(r + name)).to_lowercase()))
            .collect()
    }

    /// The functions the program needs before its first line, by library.
    fn start(&self) -> Vec<(String, Vec<Function>)> {
        let wide = self.header().1;
        let functions = |row: usize| {
            let names = match self.u32_at(row) {
                0 => self.u32_at(row + 16),
                names => names,
            };
            (self.at(names)..)
                .step_by(if wide { 8 } else { 4 })
                .map(|at| {
                    // The highest bit says that it is a number.
                    let high = if wide { self.u32_at(at + 4) } else { 0 };
                    (self.u32_at(at), high)
                })
                .take_while(|(low, high)| low | high != 0)
                .map(|(low, high)| {
                    let top = if wide { high } else { low };
                    if top >> 31 == 0 {
                        Function::Name(self.text(low + 2))
                    } else {
                        Function::Number(low & 0xffff)
                    }
                })
                .collect()
        };
        let rows = self.rows(1, 20, 12).into_iter();
        rows.map(|(row, name)| (name, functions(row))).collect()
    }

    /// The libraries of its first uses.
    fn later(&self) -> Vec<String> {
        let rows = self.rows(13, 32, 4).into_iter();
        rows.map(|(_, name)| name).collect()
    }

    /// A library's functions: none for one of its own, or the library and the function it passes
    /// the caller on to.
    fn functions(&self) -> BTreeMap<Function, Option<(String, Function)>> {
        let (start, size) = self.table(0);
        let table = self.at(start);
        let first = self.u32_at(table + 16);
        let list = |field: usize| self.at(self.u32_at(table + field));
        let passed = |place: usize| {
            (start..start + size).contains(&place).then(|| {
                let text = self.text(place);
                let (library, name) = text.rsplit_once('.').unwrap();
                let function = match name.strip_prefix('#') {
                    Some(number) => Function::Number(number.parse().unwrap()),
                    None => Function::Name(name.into()),
                };
                (format!("{}.dll", library.to_lowercase()), function)
            })
        };
        let numbers: Vec<_> = (0..self.u32_at(table + 20))
            .map(|i| passed(self.u32_at(list(28) + 4 * i)))
            .collect();
        let named = (0..self.u32_at(table + 24)).map(|i| {
            let name = self.text(self.u32_at(list(32) + 4 * i));
            let number = self.u16_at(list(36) + 2 * i);
            (Function::Name(name), numbers[number].clone())
        });
        let mut all: BTreeMap<_, _> = named.collect();
        let numbered = numbers.into_iter().enumerate();
        all.extend(numbered.map(|(i, to)| (Function::Number(first + i), to)));
        all
    }
}

/// A name Windows 8 and later answer themselves, with a library of their own folder: no file.
fn no_file(name: &str) -> bool {
    name.starts_with("api-ms-") || name.starts_with("ext-ms-")
}

fn windows_file(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join(name)
}

#[test]
fn the_program_needs_few_libraries_from_the_start() {
    let program = Pe::read(Path::new(env!("CARGO_BIN_EXE_mistercleaner")));
    let start: Vec<String> = program.start().into_iter().map(|(name, _)| name).collect();
    let later = program.later();
    assert!(start.iter().any(|n| n == "kernel32.dll"), "{start:?}");
    // Windows 7's build has none.
    let no_file = |n: &str| !cfg!(target_vendor = "win7") && no_file(n);
    let plain = |n: &str| !cfg!(target_feature = "crt-static") && RUNTIME.contains(&n);
    let more: Vec<&String> = start
        .iter()
        .filter(|n| !FROM_THE_START.contains(&n.as_str()) && !no_file(n) && !plain(n))
        .collect();
    assert!(more.is_empty(), "not in build.rs' LATE: {more:?}");
    assert!(later.iter().any(|n| n == "opengl32.dll"), "{later:?}");
}

/// A function left for its first use is looked up where the linker says: a wrong place there ends
/// the program, at a use no other test may come to.
#[test]
fn every_first_use_finds_its_function() {
    let (functions, wrong) = late::functions(Path::new(env!("CARGO_BIN_EXE_mistercleaner")));
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(functions > 20, "only {functions}");
    // This program is linked the same way, and so is every other test's.
    let (functions, wrong) = late::functions(&std::env::current_exe().unwrap());
    assert!(wrong.is_empty(), "this test's: {wrong:#?}");
    // Rust's own library uses two on Windows 7 and one on a newer Windows.
    let least = if cfg!(target_vendor = "win7") { 2 } else { 1 };
    assert!(functions >= least, "this test's: only {functions}");
}

/// Windows' own libraries pass some functions on to another library, which Windows then loads before
/// the program's first line too. Which ones differs by Windows: this is about the one it runs on.
#[test]
fn what_windows_passes_the_start_on_to_is_known_too() {
    let program = Pe::read(Path::new(env!("CARGO_BIN_EXE_mistercleaner")));
    let mut read = BTreeMap::new();
    let (mut followed, mut more) = (0, Vec::new());
    for (library, functions) in program.start() {
        if no_file(&library) || RUNTIME.contains(&library.as_str()) {
            continue;
        }
        for function in functions {
            let (mut at, mut asked) = (library.clone(), function.clone());
            loop {
                let known = read
                    .entry(at.clone())
                    .or_insert_with(|| Pe::read(&windows_file(&at)).functions());
                let to = known
                    .get(&asked)
                    .unwrap_or_else(|| panic!("{at} has no {asked:?}"));
                let Some((next, name)) = to.clone() else {
                    break;
                };
                followed += 1;
                if no_file(&next) {
                    break;
                }
                if !FROM_THE_START.contains(&next.as_str()) && next != PASSED_ON {
                    more.push(format!("{library} {function:?}: {next}"));
                    break;
                }
                (at, asked) = (next, name);
            }
        }
    }
    assert!(more.is_empty(), "needed before the first line: {more:?}");
    // Every Windows from 7 on has kernel32 pass its heap's functions on to ntdll.
    assert!(followed > 0, "nothing was followed");
}

/// How the program ends when it is started with this one word: at once, without a window.
fn ends(exe: &Path, role: &str, set: &[(&str, &str)]) -> Option<i32> {
    let mut child = Command::new(exe)
        .arg(role)
        .env_remove("MCL_FIRST_STEP")
        .envs(set.iter().copied())
        .current_dir(exe.parent().unwrap())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    // A limit against a hang, not a wait: only a program that never ends reaches it. A start of any
    // program can take most of a minute on a computer that is busy with other things.
    let limit = Instant::now() + Duration::from_secs(600);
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

/// A program that can't start ends without Windows' message on the screen: the setting is passed on
/// to the programs started from here.
fn quiet() {
    #[allow(unsafe_code)]
    // SAFETY: a setting of this process, no pointers.
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
        };
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
}

/// The helpers' words, without what has to come after them: exit code 2, their own answer.
const HELPERS: [&str; 2] = ["--crash-monitor", "--restore-point"];

/// A helper's own answer comes only after the first step was taken: a `main` without it ends the
/// program with exit code 1.
#[test]
fn every_start_takes_the_first_step() {
    quiet();
    let exe = Path::new(env!("CARGO_BIN_EXE_mistercleaner"));
    for role in HELPERS {
        assert_eq!(ends(exe, role, &[]), Some(2), "{role}");
    }
}

/// An administrator's copy on a Windows 7 without the update ends before it is anything, a helper
/// too: it doesn't even look at what else it was told.
#[cfg(debug_assertions)]
#[test]
fn a_start_that_may_not_go_on_ends_first() {
    quiet();
    let exe = Path::new(env!("CARGO_BIN_EXE_mistercleaner"));
    for role in HELPERS {
        let set = [("MCL_FIRST_STEP", "update")];
        assert_eq!(ends(exe, role, &set), Some(1), "{role}");
    }
}

#[test]
fn files_beside_the_program_don_t_change_its_start() {
    quiet();
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("app.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_mistercleaner"), &exe).unwrap();
    assert_eq!(ends(&exe, HELPERS[0], &[]), Some(2));
    // Windows' own, harmless, and without the functions the program needs of the others.
    let harmless = windows_file("lz32.dll");
    let plain = |n: &str| !cfg!(target_feature = "crt-static") && RUNTIME.contains(&n);
    for name in NAMES.into_iter().chain(RANDOM).filter(|n| !plain(n)) {
        std::fs::copy(&harmless, dir.path().join(name)).unwrap();
    }
    assert_eq!(ends(&exe, HELPERS[0], &[]), Some(2));
}
