//! A made-up PC for the tests, which keeps every path it was asked for.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{Data, Hive, Look, Pc, Value};
use crate::appicons::{System, is_local};

#[derive(Default)]
pub struct FakePc {
    at: BTreeMap<String, Look>,
    bytes: BTreeMap<String, Vec<u8>>,
    companies: BTreeMap<String, String>,
    values: Vec<(Hive, String, Value)>,
    refused: Vec<(Hive, String)>,
    app_paths: BTreeMap<String, String>,
    network: Vec<char>,
    variables: BTreeMap<String, String>,
    pub seven: bool,
    pub only_32_bit: bool,
    /// Keys that went while a test ran.
    gone: RefCell<Vec<(Hive, String)>>,
    asked: RefCell<Vec<PathBuf>>,
    opened: RefCell<Vec<PathBuf>>,
}

fn low(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// What Windows opens for an ordinary path: a dot or a space at the end of each part is dropped.
fn opens(p: &Path) -> String {
    let low = low(p);
    let parts = low.split('\\').map(|n| n.trim_end_matches(['.', ' ']));
    parts.collect::<Vec<_>>().join("\\")
}

impl FakePc {
    pub fn new() -> FakePc {
        FakePc::default()
    }

    fn put(mut self, p: &str, what: Look) -> FakePc {
        for dir in Path::new(p).ancestors().skip(1) {
            self.at.entry(low(dir)).or_insert(Look::Dir);
        }
        self.at.insert(low(Path::new(p)), what);
        self
    }

    pub fn file(self, p: &str) -> FakePc {
        self.put(p, Look::File)
    }

    pub fn dir(self, p: &str) -> FakePc {
        self.put(p, Look::Dir)
    }

    pub fn online(self, p: &str) -> FakePc {
        self.put(p, Look::Online)
    }

    /// Something Windows doesn't let anyone look at.
    pub fn denied(self, p: &str) -> FakePc {
        self.put(p, Look::Unknown)
    }

    pub fn variable(mut self, name: &str, value: &str) -> FakePc {
        self.variables.insert(name.to_lowercase(), value.into());
        self
    }

    pub fn link(self, p: &str, to: &str) -> FakePc {
        self.put(p, Look::Link(to.into()))
    }

    /// A program file that names its company.
    pub fn program(self, p: &str, company: &str) -> FakePc {
        let mut pc = self.file(p);
        pc.companies.insert(low(Path::new(p)), company.into());
        pc
    }

    pub fn holding(self, p: &str, bytes: Vec<u8>) -> FakePc {
        let mut pc = self.file(p);
        pc.bytes.insert(low(Path::new(p)), bytes);
        pc
    }

    pub fn value(mut self, hive: Hive, key: &str, name: &str, data: Data) -> FakePc {
        let name = name.into();
        self.values.push((hive, key.into(), Value { name, data }));
        self
    }

    pub fn text(self, hive: Hive, key: &str, name: &str, text: &str) -> FakePc {
        self.value(hive, key, name, Data::Text(text.into()))
    }

    pub fn refuse(mut self, hive: Hive, key: &str) -> FakePc {
        self.refused.push((hive, key.into()));
        self
    }

    /// The key goes, as when an uninstaller removes it.
    pub fn forget(&self, hive: Hive, key: &str) {
        self.gone.borrow_mut().push((hive, key.into()));
    }

    pub fn app_path_of(mut self, exe: &str, path: &str) -> FakePc {
        self.app_paths.insert(exe.to_lowercase(), path.into());
        self
    }

    pub fn network_drive(mut self, letter: char) -> FakePc {
        self.network.push(letter);
        self
    }

    pub fn asked(&self) -> Vec<PathBuf> {
        self.asked.borrow().clone()
    }

    pub fn opened(&self) -> Vec<PathBuf> {
        self.opened.borrow().clone()
    }

    /// Every path looked at or opened was one of this PC's own.
    pub fn only_local_paths_were_asked(&self) {
        for p in self
            .asked
            .borrow()
            .iter()
            .chain(self.opened.borrow().iter())
        {
            assert!(is_local(p, self), "asked for {}", p.display());
        }
    }

    fn note(&self, p: &Path) {
        self.asked.borrow_mut().push(p.to_path_buf());
    }
}

impl System for FakePc {
    fn env(&self, name: &str) -> Option<String> {
        if let Some(v) = self.variables.get(&name.to_lowercase()) {
            return Some(v.clone());
        }
        Some(
            match name.to_lowercase().as_str() {
                "systemroot" | "windir" => r"C:\Windows",
                "programfiles" => r"C:\Program Files",
                "localappdata" => r"C:\Users\someone\AppData\Local",
                _ => return None,
            }
            .into(),
        )
    }
    fn is_file(&self, p: &Path) -> bool {
        self.look(p) == Look::File
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.look(p) == Look::Dir
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        self.app_paths.get(&exe.to_lowercase()).cloned()
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        let names = self.names_in(dir).unwrap_or_default();
        names
            .into_iter()
            .filter(|n| n.ends_with(".exe"))
            .map(|n| (dir.join(n), 1))
            .collect()
    }
    fn local_drive(&self, letter: char) -> bool {
        letter.is_ascii_alphabetic() && !self.network.contains(&letter)
    }
}

impl Pc for FakePc {
    fn account(&self) -> Option<String> {
        Some("someone".into())
    }
    fn has_32_bit_view(&self) -> bool {
        !self.only_32_bit
    }
    fn windows(&self) -> (u32, u32) {
        if self.seven { (6, 1) } else { (10, 0) }
    }
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String> {
        if self.gone.borrow().contains(&(hive, key.into())) {
            return Ok(Vec::new());
        }
        if self.refused.iter().any(|(h, k)| *h == hive && k == key) {
            return Err("access denied".into());
        }
        let here = |(h, k, _): &&(Hive, String, Value)| *h == hive && k.eq_ignore_ascii_case(key);
        Ok(self
            .values
            .iter()
            .filter(here)
            .map(|v| v.2.clone())
            .collect())
    }
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String> {
        if self.refused.iter().any(|(h, k)| *h == hive && k == key) {
            return Err("access denied".into());
        }
        let under = format!("{}\\", key.to_lowercase());
        let mut out: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (h, k, _) in &self.values {
            if *h == hive && k.to_lowercase().starts_with(&under) {
                let name = k[under.len()..].split('\\').next().unwrap().to_string();
                if seen.insert(name.clone()) {
                    out.push(name);
                }
            }
        }
        Ok(out)
    }
    fn look(&self, path: &Path) -> Look {
        self.note(path);
        self.at.get(&opens(path)).cloned().unwrap_or(Look::Nothing)
    }
    fn look_whole(&self, path: &Path) -> Look {
        self.note(path);
        self.at.get(&low(path)).cloned().unwrap_or(Look::Nothing)
    }
    fn names_in(&self, dir: &Path) -> Result<Vec<String>, String> {
        self.note(dir);
        let under = format!("{}\\", low(dir));
        Ok(self
            .at
            .keys()
            .filter_map(|p| p.strip_prefix(&under))
            .filter(|n| !n.contains('\\'))
            .map(str::to_string)
            .collect())
    }
    fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>> {
        self.opened.borrow_mut().push(path.to_path_buf());
        let bytes = self.bytes.get(&opens(path))?;
        (bytes.len() as u64 <= cap).then(|| bytes.clone())
    }
    fn company(&self, path: &Path) -> Option<String> {
        self.opened.borrow_mut().push(path.to_path_buf());
        self.companies.get(&opens(path)).cloned()
    }
    fn ansi(&self, bytes: &[u8]) -> String {
        bytes.iter().map(|b| *b as char).collect()
    }
}
