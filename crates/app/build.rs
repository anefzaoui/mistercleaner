//! Embeds the program's icon (Explorer, the taskbar before the window sets its own), from the
//! icon tools/icon/build_icon.py builds.

fn main() {
    println!("cargo:rerun-if-changed=assets/icons/app/mcl.ico");
    // A Windows program only (not one built on Windows for another system).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/icons/app/mcl.ico");
            if let Err(e) = res.compile() {
                // Without the icon the program still runs; the window sets its own at start.
                println!("cargo:warning=program icon not embedded: {e}");
            }
        }
    }
}
