//! A made-up PC for tests. A path may start with `%local%` or `%roaming%`: the made-up account's
//! two data folders, which [`env`] names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mcl_cleaners::Env;

use crate::{Dir, File, Hive, Names, Pc, Refused};

#[derive(Default)]
pub struct FakePc {
    files: BTreeMap<String, File>,
    elsewhere: Vec<String>,
    shut: Vec<String>,
    /// Each link's path as written, and where it leads.
    links: Vec<(String, String)>,
    denied: Vec<String>,
    refused: Vec<(Hive, String)>,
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

    /// A folder that is there and whose names can't be read.
    pub fn shut(mut self, path: &str) -> FakePc {
        self.shut.push(path.to_lowercase());
        self
    }

    /// A link to a folder.
    pub fn link(mut self, path: &str, to: &str) -> FakePc {
        self.links.push((path.into(), to.into()));
        self
    }

    /// Something in a folder that can't be looked at.
    pub fn denied(mut self, path: &str) -> FakePc {
        self.denied.push(path.into());
        self
    }

    /// A key that is there and can't be read.
    pub fn refuse(mut self, hive: Hive, key: &str) -> FakePc {
        self.refused.push((hive, key.to_lowercase()));
        self
    }

    fn open(&self, hive: Hive, key: &str) -> Result<(), Refused> {
        let at = (hive, key.to_lowercase());
        if self.refused.contains(&at) {
            return Err(Refused);
        }
        Ok(())
    }

    /// `at` with a link on its way followed; none when there is none.
    fn followed(&self, at: &str) -> Option<String> {
        self.links.iter().find_map(|(from, to)| {
            let rest = at.strip_prefix(&from.to_lowercase())?;
            (rest.is_empty() || rest.starts_with('\\')).then(|| format!("{to}{rest}"))
        })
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
    fn folder(&self, path: &Path) -> Dir {
        let (mut path, mut at) = (path.to_path_buf(), low(path));
        if let Some(to) = self.followed(&at) {
            at = to.to_lowercase();
            path = PathBuf::from(to);
        }
        let in_it = |p: &String| at == *p || at.starts_with(&format!("{p}\\"));
        if self.elsewhere.iter().any(in_it) {
            return Dir::Closed;
        }
        if self.denied.iter().any(|p| p.to_lowercase() == at) {
            return Dir::Closed;
        }
        let files = self.files.keys().map(String::as_str);
        let links = self.links.iter().map(|(from, _)| from.as_str());
        let there = !FakePc::below(files.chain(links), &at).is_empty();
        if there || self.shut.contains(&at) {
            Dir::At(path)
        } else {
            Dir::Nothing
        }
    }

    fn folders(&self, dir: &Path) -> Option<Names> {
        let at = low(dir);
        if self.shut.contains(&at) {
            return None;
        }
        let mut folders: Vec<String> = Vec::new();
        for rest in FakePc::below(self.files.keys().map(String::as_str), &at) {
            if let Some((name, _)) = rest.split_once('\\')
                && !folders.iter().any(|o| o.eq_ignore_ascii_case(name))
            {
                folders.push(name.to_string());
            }
        }
        let direct = |all: Vec<&str>| {
            let own = FakePc::below(all.into_iter(), &at).into_iter();
            own.filter(|n| !n.contains('\\'))
                .map(str::to_string)
                .collect()
        };
        Some(Names {
            folders,
            links: direct(self.links.iter().map(|(from, _)| from.as_str()).collect()),
            closed: direct(self.denied.iter().map(String::as_str).collect()),
        })
    }

    fn read(&self, path: &Path, most: u64) -> File {
        let at = low(path);
        if self.followed(&at).is_some() {
            return File::Closed;
        }
        let file = self.files.iter().find(|(p, _)| p.to_lowercase() == at);
        match file {
            None => File::Nothing,
            Some((_, File::Whole(b))) if b.len() as u64 > most => File::TooLarge,
            Some((_, f)) => f.clone(),
        }
    }

    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, Refused> {
        self.open(hive, key)?;
        let of_hive = self.keys.iter().filter(|(h, _)| *h == hive);
        let mut out: Vec<String> = FakePc::below(of_hive.map(|(_, k)| k.as_str()), key)
            .into_iter()
            .map(|rest| rest.split('\\').next().unwrap_or_default().to_string())
            .collect();
        out.dedup();
        Ok(out)
    }

    fn values(&self, hive: Hive, key: &str) -> Result<Vec<String>, Refused> {
        self.open(hive, key)?;
        let key = key.to_lowercase();
        let texts = self
            .texts
            .keys()
            .filter(|(h, k, _)| *h == hive && *k == key);
        Ok(texts.map(|(_, _, v)| v.clone()).collect())
    }

    fn text(&self, hive: Hive, key: &str, value: &str) -> Result<Option<String>, Refused> {
        self.open(hive, key)?;
        let at = (hive, key.to_lowercase(), value.to_string());
        Ok(self.texts.get(&at).cloned())
    }

    fn number(&self, hive: Hive, key: &str, value: &str) -> Result<Option<u32>, Refused> {
        self.open(hive, key)?;
        let at = (hive, key.to_lowercase(), value.to_string());
        Ok(self.numbers.get(&at).copied())
    }

    fn expand(&self, s: &str) -> String {
        s.to_string()
    }

    fn company(&self, path: &Path) -> Option<String> {
        self.companies.get(&low(path)).cloned()
    }
}
