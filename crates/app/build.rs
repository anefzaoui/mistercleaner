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
    // A program may use none of one (a test's, or one Windows 7 doesn't have): no warning.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
    // The linker's helper, and before it our answer to its question (a C name: x86 adds a `_`).
    let x86 = of("CARGO_CFG_TARGET_ARCH") == "x86";
    let prefix = if x86 { "_" } else { "" };
    println!("cargo:rustc-link-arg=/INCLUDE:{prefix}__pfnDliNotifyHook2");
    println!("cargo:rustc-link-arg=delayimp.lib");
}
