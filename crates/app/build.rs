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
    use std::path::PathBuf;

    pub fn libraries(names: &[&str]) {
        let to = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("late");
        std::fs::create_dir_all(&to).unwrap();
        let folders = folders();
        for name in names {
            let file = format!("{name}.lib");
            // Microsoft has none for some: what is used of those is rustc's alone.
            let Some(from) = folders.iter().map(|f| f.join(&file)).find(|f| f.is_file()) else {
                assert_ne!(*name, "advapi32", "no import libraries in {folders:?}");
                continue;
            };
            let mut library = std::fs::read(&from).unwrap();
            respell(&mut library, name);
            std::fs::write(to.join(&file), library).unwrap();
        }
        println!("cargo:rustc-link-search=native={}", to.display());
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

    /// Spells the library's name as `name`, wherever the linker reads it: in each function's entry,
    /// and in the two symbols that begin and end the library's table.
    fn respell(library: &mut [u8], name: &str) {
        const BEGIN: &[u8] = b"__IMPORT_DESCRIPTOR_";
        const END: &[u8] = b"_NULL_THUNK_DATA";
        let long = name.len();
        for at in 0..library.len().saturating_sub(long) {
            if !library[at..at + long].eq_ignore_ascii_case(name.as_bytes()) {
                continue;
            }
            let (before, after) = (&library[..at], &library[at + long..]);
            let dll = after.len() >= 4 && after[..4].eq_ignore_ascii_case(b".dll");
            if dll {
                library[at + long..at + long + 4].copy_from_slice(b".dll");
            } else if !before.ends_with(BEGIN) && !after.starts_with(END) {
                continue;
            }
            library[at..at + long].copy_from_slice(name.as_bytes());
        }
    }
}
