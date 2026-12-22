//! Embeds the program's icon (Explorer, the taskbar before the window sets its own), from the
//! icon tools/icon/build_icon.py builds, and its version info (Properties' Details, Task
//! Manager), from mcl-version: the version's one source.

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
    }
}
