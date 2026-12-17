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
