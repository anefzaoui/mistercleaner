//! A made-up PC for tests, pictures and test copies: a `debug` or `dev` build never scans the PC
//! it runs on by itself. `MCL_REGISTRY_REAL=1` makes it, for a test machine; a copy on a test
//! profile (`MCL_TEST_PROFILE`) and the app's own tests don't even then.
//!
//! `MCL_REGISTRY_DEMO=1` opens the page with the scan of the made-up PC done; `none`, `scanning`,
//! `stopped`, `late`, `failed` and `unread` show its other states.

use mcl_registry::fake::{FakePc, hkcu, hklm};

use mcl_changes::{RegKey, RegValue, RegView};

/// The made-up state asked for; empty: a made-up PC, not scanned yet. None: the real one.
pub fn asked_for() -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let real = set("MCL_REGISTRY_REAL").is_some_and(|v| v == "1");
    let own = !cfg!(test) && crate::cleaning::account::current_is_own();
    set("MCL_REGISTRY_DEMO").or_else(|| (!(real && own)).then(String::new))
}

fn current(name: &str) -> String {
    format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\{name}")
}

/// A PC with leftovers of programs that don't exist, some of each check, and what must not be
/// listed among them.
pub fn pc() -> FakePc {
    let mut pc = FakePc::default();
    let text = RegValue::sz;
    let dlls = hklm(&current("SharedDLLs"));
    for path in [
        r"C:\Program Files\Common Files\Paper Boat\sail.dll",
        r"C:\Program Files\Common Files\Paper Boat\anchor.dll",
        r"C:\Windows\Microsoft.NET\Framework\v0.9\example.tlb",
        r"E:\Tools\Example\helper.dll",
    ] {
        pc.value(&dlls, path, RegValue::dword(1));
    }
    let old = r"C:\Program Files (x86)\Common Files\Old Printer\spool.dll";
    let dlls = dlls.in_view(RegView::Bits32);
    pc.value(&dlls, old, RegValue::dword(2));
    // This one is there.
    let used = r"C:\Program Files\Example Chat\chat.dll";
    pc.put(used);
    pc.value(&dlls, used, RegValue::dword(1));

    let classes = |name: &str| hkcu(r"Software\Classes").child(name);
    for (ext, class) in [
        (".boat", "PaperBoat.Drawing"),
        (".sketch", "ExampleSketch.File"),
    ] {
        pc.value(&classes(ext), "", text(class));
    }

    let everyones = hklm(r"Software\Classes");
    let id = "{0B0A7000-1111-4222-8333-000000000001}";
    let class = everyones.child("CLSID").child(id).child("InprocServer32");
    let part = r"C:\Program Files\Paper Boat\preview.dll";
    pc.value(&class, "", text(part));
    pc.value(&class, "ThreadingModel", text("Apartment"));
    let library = everyones.child("TypeLib").child(id).child(r"1.0\0\win64");
    let file = r"C:\Program Files\Paper Boat\boat.tlb";
    pc.value(&library, "", text(file));
    let fonts = hklm(r"Software\Microsoft\Windows NT\CurrentVersion\Fonts");
    let font = r"C:\Program Files\Paper Boat\harbour.ttf";
    pc.value(&fonts, "Harbour (TrueType)", text(font));
    // Windows' own, by its bare name: not judged.
    pc.value(&fonts, "Example (TrueType)", text("example.ttf"));
    let help = hklm(r"Software\Microsoft\Windows\HTML Help");
    pc.value(&help, "boat.chm", text(r"C:\Program Files\Paper Boat"));

    let mut app = |key: RegKey, name: &str, folder: &str| {
        pc.value(&key, "DisplayName", text(name));
        let uninstall = format!("\"{folder}\\uninstall.exe\" /remove");
        pc.value(&key, "UninstallString", text(&uninstall));
        pc.value(&key, "InstallLocation", text(folder));
    };
    let everyone = hklm(&current("Uninstall"));
    let mine = hkcu(&current("Uninstall"));
    let boat = r"C:\Program Files\Paper Boat";
    app(everyone.child("PaperBoat"), "Paper Boat 2.1", boat);
    app(
        everyone.in_view(RegView::Bits32).child("Old Printer"),
        "Old Printer Tools",
        r"C:\Program Files (x86)\Old Printer",
    );
    app(mine.child("Sketch"), "Example Sketch", r"D:\Apps\Sketch");

    let path = hklm(&current("App Paths")).child("boat.exe");
    pc.value(&path, "", text(r"C:\Program Files\Paper Boat\boat.exe"));
    let run = hkcu(&current("Run"));
    let tray = r#""C:\Program Files\Paper Boat\tray.exe" --hidden"#;
    pc.value(&run, "Paper Boat", text(tray));
    let cache = classes(r"Local Settings\Software\Microsoft\Windows\Shell\MuiCache");
    for (name, value) in [
        (r"C:\Users\someone\Downloads\boat-setup.exe", "Boat Setup"),
        (r"C:\Program Files\Paper Boat\boat.exe", "Paper Boat"),
    ] {
        pc.value(&cache, &format!("{name}.FriendlyAppName"), text(value));
    }
    pc
}
