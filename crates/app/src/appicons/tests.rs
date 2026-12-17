use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A made-up PC: its variables, files, folders, App Paths entries and programs.
#[derive(Default)]
struct Fake {
    env: HashMap<String, String>,
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
    app_paths: HashMap<String, String>,
    exes: HashMap<PathBuf, Vec<(PathBuf, u64)>>,
}

impl System for Fake {
    fn env(&self, name: &str) -> Option<String> {
        // Windows' variables are found in any case.
        self.env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }
    fn is_file(&self, p: &Path) -> bool {
        self.files.iter().any(|f| f == p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.dirs.iter().any(|d| d == p)
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        self.app_paths.get(&exe.to_lowercase()).cloned()
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        self.exes.get(dir).cloned().unwrap_or_default()
    }
}

fn env(name: &str) -> Option<String> {
    match name.to_ascii_lowercase().as_str() {
        "programfiles" => Some(r"C:\Program Files".into()),
        "systemroot" => Some(r"C:\Windows".into()),
        _ => None,
    }
}

fn loc(s: &str) -> Option<(PathBuf, i32)> {
    parse_icon_location(s, &env)
}

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

#[test]
fn display_icon_values_are_read_as_windows_writes_them() {
    assert_eq!(loc(r"C:\App\app.exe"), Some((p(r"C:\App\app.exe"), 0)));
    assert_eq!(loc(r"C:\App\app.exe,0"), Some((p(r"C:\App\app.exe"), 0)));
    assert_eq!(loc(r"C:\App\app.exe,2"), Some((p(r"C:\App\app.exe"), 2)));
    // Quoted, with or without an index, with spaces around.
    assert_eq!(
        loc(r#""C:\Program Files\App\app.exe",1"#),
        Some((p(r"C:\Program Files\App\app.exe"), 1))
    );
    assert_eq!(
        loc(r#"  "C:\Program Files\App\app.exe"  "#),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r#""C:\Program Files\App\app.exe" , 3"#),
        Some((p(r"C:\Program Files\App\app.exe"), 3))
    );
    // Negative: a resource id.
    assert_eq!(
        loc(r"%SystemRoot%\System32\setupapi.dll,-53"),
        Some((p(r"C:\Windows\System32\setupapi.dll"), -53))
    );
    // Quotes around the path only, then the index (some installers write that).
    assert_eq!(
        loc(r#""C:\App\app.ico",-101"#),
        Some((p(r"C:\App\app.ico"), -101))
    );
    // A comma in a folder's name isn't an index.
    assert_eq!(
        loc(r"C:\Apps, Tools\app.exe"),
        Some((p(r"C:\Apps, Tools\app.exe"), 0))
    );
    // A quote never closed: the rest is the path.
    assert_eq!(loc(r#""C:\App\app.exe"#), Some((p(r"C:\App\app.exe"), 0)));
}

#[test]
fn display_icon_variables_expand_in_any_case_and_unknown_ones_stay() {
    assert_eq!(
        loc(r"%ProgramFiles%\App\app.exe,0"),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r"%PROGRAMFILES%\App\app.exe"),
        Some((p(r"C:\Program Files\App\app.exe"), 0))
    );
    assert_eq!(
        loc(r"%NoSuchVariable%\app.exe"),
        Some((p(r"%NoSuchVariable%\app.exe"), 0))
    );
    assert_eq!(expand("100% sure", &env), "100% sure");
    assert_eq!(expand("%%", &env), "%%");
    assert_eq!(expand("a%systemroot%b", &env), r"aC:\Windowsb");
}

#[test]
fn display_icon_values_without_a_file_give_nothing() {
    assert_eq!(loc(""), None);
    assert_eq!(loc("   "), None);
    assert_eq!(loc(r#""""#), None);
    // An indirect string (packaged apps write them) names no file.
    assert_eq!(
        loc("@{Microsoft.App_1.0_x64__8wekyb3d8bbwe?ms-resource://x}"),
        None
    );
}

#[test]
fn a_missing_display_icon_file_passes_to_the_next_source() {
    let fake = Fake {
        files: vec![p(r"C:\App\app.exe")],
        dirs: vec![p(r"C:\App")],
        exes: HashMap::from([(p(r"C:\App"), vec![(p(r"C:\App\app.exe"), 10)])]),
        ..Default::default()
    };
    let k = Known {
        name: "App",
        display_icon: Some(r"C:\Gone\gone.exe,0"),
        install_location: Some(r"C:\App"),
        ..Default::default()
    };
    assert_eq!(
        resolve(&k, &fake),
        [
            Source::File {
                path: p(r"C:\App\app.exe"),
                index: 0
            },
            Source::Bundled(Kind::App)
        ]
    );
}
