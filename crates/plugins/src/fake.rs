//! A made-up PC for tests. A path may start with `%local%` or `%roaming%`: the made-up account's
//! two data folders, which [`env`] names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mcl_cleaners::Env;

use crate::{File, Hive, Pc};

#[derive(Default)]
pub struct FakePc {
    files: BTreeMap<String, File>,
    elsewhere: Vec<String>,
    keys: BTreeSet<(Hive, String)>,
    texts: BTreeMap<(Hive, String, String), String>,
    numbers: BTreeMap<(Hive, String, String), u32>,
    companies: BTreeMap<String, String>,
}

/// The made-up account's folders.
pub fn env() -> Env {
    Env::new()
        .with("LocalAppData", "%local%")
        .with("AppData", "%roaming%")
}

fn low(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

impl FakePc {
    pub fn new() -> FakePc {
        FakePc::default()
    }

    fn put(mut self, path: &str, file: File) -> FakePc {
        // The spelling is kept in the folders' names below.
        self.files.retain(|p, _| !p.eq_ignore_ascii_case(path));
        self.files.insert(path.to_string(), file);
        self
    }

    pub fn file(self, path: &str, bytes: &[u8]) -> FakePc {
        self.put(path, File::Whole(bytes.to_vec()))
    }

    pub fn closed(self, path: &str) -> FakePc {
        self.put(path, File::Closed)
    }

    pub fn huge(self, path: &str) -> FakePc {
        self.put(path, File::TooLarge)
    }

    /// A folder that isn't on this PC's drives, with all below it.
    pub fn elsewhere(mut self, path: &str) -> FakePc {
        self.elsewhere.push(path.to_lowercase());
        self
    }

    pub fn key(mut self, hive: Hive, key: &str) -> FakePc {
        self.keys.insert((hive, key.to_string()));
        self
    }

    pub fn text(mut self, hive: Hive, key: &str, value: &str, text: &str) -> FakePc {
        let at = (hive, key.to_lowercase(), value.to_string());
        self.texts.insert(at, text.into());
        self.key(hive, key)
    }

    pub fn number(mut self, hive: Hive, key: &str, value: &str, n: u32) -> FakePc {
        let at = (hive, key.to_lowercase(), value.to_string());
        self.numbers.insert(at, n);
        self.key(hive, key)
    }

    pub fn company(mut self, path: &str, company: &str) -> FakePc {
        self.companies.insert(path.to_lowercase(), company.into());
        self
    }

    /// The part after `dir` of everything below it.
    fn below<'a>(all: impl Iterator<Item = &'a str>, dir: &str) -> Vec<&'a str> {
        let dir = format!("{}\\", dir.to_lowercase());
        all.filter(|p| p.to_lowercase().starts_with(&dir))
            .map(|p| &p[dir.len()..])
            .collect()
    }
}

impl Pc for FakePc {
    fn folder(&self, path: &Path) -> Option<PathBuf> {
        let at = low(path);
        let away = self.elsewhere.iter().any(|e| at.starts_with(e.as_str()));
        let there = !FakePc::below(self.files.keys().map(String::as_str), &at).is_empty();
        (there && !away).then(|| path.to_path_buf())
    }

    fn folders(&self, dir: &Path) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for rest in FakePc::below(self.files.keys().map(String::as_str), &low(dir)) {
            if let Some((name, _)) = rest.split_once('\\')
                && !out.iter().any(|o| o.eq_ignore_ascii_case(name))
            {
                out.push(name.to_string());
            }
        }
        Some(out)
    }

    fn read(&self, path: &Path, most: u64) -> File {
        let at = low(path);
        let file = self.files.iter().find(|(p, _)| p.to_lowercase() == at);
        match file {
            None => File::Nothing,
            Some((_, File::Whole(b))) if b.len() as u64 > most => File::TooLarge,
            Some((_, f)) => f.clone(),
        }
    }

    fn keys(&self, hive: Hive, key: &str) -> Vec<String> {
        let of_hive = self.keys.iter().filter(|(h, _)| *h == hive);
        let mut out: Vec<String> = FakePc::below(of_hive.map(|(_, k)| k.as_str()), key)
            .into_iter()
            .map(|rest| rest.split('\\').next().unwrap_or_default().to_string())
            .collect();
        out.dedup();
        out
    }

    fn values(&self, hive: Hive, key: &str) -> Vec<String> {
        let key = key.to_lowercase();
        let texts = self
            .texts
            .keys()
            .filter(|(h, k, _)| *h == hive && *k == key);
        texts.map(|(_, _, v)| v.clone()).collect()
    }

    fn text(&self, hive: Hive, key: &str, value: &str) -> Option<String> {
        let at = (hive, key.to_lowercase(), value.to_string());
        self.texts.get(&at).cloned()
    }

    fn number(&self, hive: Hive, key: &str, value: &str) -> Option<u32> {
        let at = (hive, key.to_lowercase(), value.to_string());
        self.numbers.get(&at).copied()
    }

    fn expand(&self, s: &str) -> String {
        s.to_string()
    }

    fn company(&self, path: &Path) -> Option<String> {
        self.companies.get(&low(path)).cloned()
    }
}
