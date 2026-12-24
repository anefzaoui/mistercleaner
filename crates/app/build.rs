//! Embeds the program's icon (Explorer, the taskbar before the window sets its own), from the
//! icon tools/icon/build_icon.py builds, and its version info (Properties' Details, Task
//! Manager), from mcl-version: the version's one source.

/// Windows' own libraries, loaded at first use by full path (win32/first.rs), in every build.
/// tests/start.rs fails when the program needs one that is neither here nor in its own list.
const LATE: [&str; 16] = [
    "advapi32",
    "bcrypt",
    "bcryptprimitives",
    "combase",
    "crypt32",
    "dbghelp",
    "dwmapi",
    "iphlpapi",
    "opengl32",
    "pdh",
    "powrprof",
    "uiautomationcore",
    "uxtheme",
    "version",
    "winhttp",
    "wtsapi32",
];

fn main() {
    // A Windows program only (`embed` checks the target too: not one built on Windows for
    // another system). Without the resource compiler it warns, and the program still runs; the
    // window sets its own icon at start.
    #[cfg(windows)]
    mcl_version::winres::embed("assets/icons/app/mcl.ico", "Mister Cleaner");
    // The linker's own manifest (run as the user started it), in the program itself, so Windows
    // never looks for one beside it (#124). The tests' program too: they check it.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        libraries();
    }
}

/// Where the program's imports come from: LOAD_LIBRARY_SEARCH_SYSTEM32 (0x800), and the late ones.
/// The tests' programs too: they check it.
fn libraries() {
    let of = |key: &str| std::env::var(key).unwrap_or_default();
    println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
    for name in LATE {
        println!("cargo:rustc-link-arg=/DELAYLOAD:{name}.dll");
    }
    #[cfg(windows)]
    one_spelling::libraries(&LATE);
    // Elsewhere it is only checked, never linked: a linker would stop at this name.
    #[cfg(not(windows))]
    println!("cargo:rustc-link-arg=linked-on-windows-only.lib");
    // For tests/late/mod.rs. The Windows 7 build must not know Windows 8's random numbers, and
    // neither may its tests: tools/ci/win7_imports.py looks for that name.
    let win7 = of("CARGO_CFG_TARGET_VENDOR") == "win7";
    let mut told = LATE.to_vec();
    told.retain(|n| !win7 || *n != "bcryptprimitives");
    println!("cargo:rustc-env=MCL_LATE={}", told.join(" "));
    // A program may use none of one (a test's, or one Windows 7 doesn't have): no warning.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
    // The linker's helper, and before it our answer to its question (a C name: x86 adds a `_`).
    let x86 = of("CARGO_CFG_TARGET_ARCH") == "x86";
    let prefix = if x86 { "_" } else { "" };
    println!("cargo:rustc-link-arg=/INCLUDE:{prefix}__pfnDliNotifyHook2");
    println!("cargo:rustc-link-arg=delayimp.lib");
}

/// Microsoft's import libraries spell some of these names in capitals (`ADVAPI32.dll`), the ones
/// rustc makes for `raw-dylib` in small letters. The linker then takes one library for two: it lays
/// out two tables of first uses and describes only one of them, so a function of the other is looked
/// up in the wrong place, and the program ends at its first use. Whether a program needs a function
/// from each differs from build to build. So each of Microsoft's is copied with the name spelled as
/// in `LATE`, into a folder the linker looks in first: then there is one name, and one table.
/// tests/late/mod.rs checks what came out.
#[cfg(windows)]
mod one_spelling {
    use std::ffi::OsString;
    use std::ops::Range;
    use std::path::{Path, PathBuf};

    /// Microsoft has no import library for these: what is used of them comes from rustc's alone.
    const NOT_MICROSOFTS: [&str; 2] = ["bcryptprimitives", "combase"];

    pub fn libraries(names: &[&str]) {
        let to = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("late");
        std::fs::create_dir_all(&to).unwrap();
        let folders = folders();
        println!("cargo:rustc-link-search=native={}", to.display());
        let arm64 = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64";
        for name in names {
            let file = format!("{name}.lib");
            let Some(from) = folders.iter().map(|f| f.join(&file)).find(|f| f.is_file()) else {
                let known = NOT_MICROSOFTS.contains(name);
                let sdk = folders.iter().any(|f| f.join("kernel32.lib").is_file());
                assert!(
                    known || sdk,
                    "\n\nNo Windows SDK was found: install it with the Visual Studio Installer, for \
                     example with \"Desktop development with C++\". Looked in {folders:?}.\n"
                );
                if !known {
                    stop(name, &format!("no {file} found in {folders:?}"));
                }
                continue;
            };
            let copy = to.join(&file);
            copied(&from, &copy, name, arm64).unwrap_or_else(|e| {
                stop(
                    name,
                    &format!("{} (SDK {}): {e}", from.display(), sdk(&from)),
                )
            });
            // By its path too: a copy that is gone (a build folder kept in part) stops the linker,
            // which would else take Microsoft's.
            println!("cargo:rustc-link-arg={}", copy.display());
        }
    }

    /// Ends the build with what someone with another Windows SDK needs to know and to report.
    fn stop(name: &str, found: &str) -> ! {
        panic!(
            "\n\nMister Cleaner's build checks Microsoft's import library of {name}.dll before it \
             links with a copy of it, and this one is not as the check expects:\n  {found}\n\
             This is a check of ours, most likely not a mistake of yours: your Windows SDK may be another \
             version than the ones we know. Please report this message in an issue. Why the check \
             is there: docs/ARCHITECTURE.md, \"one spelling\".\n"
        )
    }

    /// The version of the Windows SDK, from its folder: `Lib\<version>\um\x64\name.lib`.
    fn sdk(library: &Path) -> String {
        let folder = library.ancestors().nth(3).and_then(Path::file_name);
        folder.map_or_else(|| "unknown".into(), |f| f.to_string_lossy().into_owned())
    }

    /// Where the linker finds Microsoft's import libraries: rustc asks the same crate.
    fn folders() -> Vec<PathBuf> {
        let target = std::env::var("TARGET").unwrap();
        let linker = find_msvc_tools::find_tool(&target, "link.exe");
        let found = linker.and_then(|l| {
            let mut set = l.env().into_iter().filter(|(key, _)| key == "LIB");
            set.next().map(|(_, folders)| folders.clone())
        });
        let set: Option<OsString> = found.or_else(|| std::env::var_os("LIB"));
        std::env::split_paths(&set.unwrap_or_default()).collect()
    }

    fn copied(from: &Path, to: &Path, name: &str, arm64: bool) -> Result<(), String> {
        let mut library = std::fs::read(from).map_err(|e| e.to_string())?;
        respell(&mut library, name, arm64)?;
        std::fs::write(to, library).map_err(|e| e.to_string())
    }

    /// Spells the library's name as `name` wherever the linker reads it. An import library has two
    /// indexes, three members for the table (its description, the end of all descriptions, its end)
    /// and one member for each function; one built up in another way is an error. Those for ARM64 have
    /// a third index, for the functions as programs for x64 call them.
    fn respell(library: &mut [u8], name: &str, arm64: bool) -> Result<(), String> {
        let dll = format!("{name}.dll");
        let mut functions = 0;
        for member in members(library).ok_or("not an import library")? {
            let data = &library[member];
            if !data.starts_with(&[0, 0, 0xff, 0xff]) {
                continue;
            }
            // A function's: 20 bytes, its name, its library's.
            let its = data.get(20..).and_then(|d| d.split(|b| *b == 0).nth(1));
            let its = its.unwrap_or_default();
            if !its.eq_ignore_ascii_case(dll.as_bytes()) {
                let its = String::from_utf8_lossy(its);
                return Err(format!("a function of {its:?}, not of {dll}"));
            }
            functions += 1;
        }
        // The name: in each function's member, once in two of the table's and twice in the
        // description. It also is each member's own name; a long one is in a list, once for all.
        let short = dll.len() < 16;
        let awaited = functions + 4 + if short { functions + 3 } else { 1 };
        let names = spelled(library, &dll);
        // The symbols that begin and end the table: in each index and where they are defined,
        // the end also where the description asks for it.
        let begin = spelled(library, &format!("__IMPORT_DESCRIPTOR_{name}\0"));
        let end = spelled(library, &format!("\x7f{name}_NULL_THUNK_DATA\0"));
        let indexes = 2 + usize::from(arm64);
        let (begins, ends) = (indexes + 1, indexes + 2);
        if functions == 0 || (names, begin, end) != (awaited, begins, ends) {
            return Err(format!(
                "with its {functions} functions, expected {dll} {awaited} times, the table's begin \
                 {begins} times and its end {ends} times; found them {names}, {begin} and {end} times"
            ));
        }
        Ok(())
    }

    /// Where the data of each member is.
    fn members(library: &[u8]) -> Option<Vec<Range<usize>>> {
        let mut at = library.starts_with(b"!<arch>\n").then_some(8)?;
        let mut all = Vec::new();
        while at < library.len() {
            let header = library.get(at..at + 60)?.strip_suffix(b"`\n")?;
            let long: usize = std::str::from_utf8(&header[48..])
                .ok()?
                .trim()
                .parse()
                .ok()?;
            let data = at + 60..at + 60 + long;
            library.get(data.clone())?;
            at = data.end + long % 2;
            all.push(data);
        }
        Some(all)
    }

    /// Writes `text` over each place that has it in any spelling, and says how many there are.
    fn spelled(data: &mut [u8], text: &str) -> usize {
        let text = text.as_bytes();
        let mut count = 0;
        for at in 0..(data.len() + 1).saturating_sub(text.len()) {
            let here = &mut data[at..at + text.len()];
            if here.eq_ignore_ascii_case(text) {
                here.copy_from_slice(text);
                count += 1;
            }
        }
        count
    }
}
