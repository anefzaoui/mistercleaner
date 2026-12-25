//! A made-up PC for the tests, which keeps every path it was asked for.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::startup::FOLDERS;
use super::startup::exact::{Contents, Reader};
use super::{Data, Hive, Look, Pc, Raw, Stored, Value, is_misread, local_dir};
use crate::appicons::{System, is_local};

#[derive(Default)]
pub struct FakePc {
    at: BTreeMap<String, Look>,
    bytes: BTreeMap<String, Vec<u8>>,
    companies: BTreeMap<String, String>,
    values: Vec<(Hive, String, Raw)>,
    /// Names in a folder that a text can't tell apart, or can't hold.
    names: Vec<(String, Vec<u16>)>,
    refused: Vec<(Hive, String)>,
    unopened: Vec<(Hive, String)>,
    app_paths: BTreeMap<String, String>,
    /// Whole paths with a short name in them, and what they stand for.
    long: BTreeMap<String, PathBuf>,
    network: Vec<char>,
    variables: BTreeMap<String, String>,
    pub seven: bool,
    pub only_32_bit: bool,
    /// Keys that went while a test ran.
    gone: RefCell<Vec<(Hive, String)>>,
    /// Keys that can't be read at the moment.
    locked: RefCell<Vec<(Hive, String)>>,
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

pub fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A name as part of this PC's paths: what isn't valid text in it is written out.
fn part(name: &[u16]) -> String {
    char::decode_utf16(name.iter().copied())
        .map(|c| match c {
            Ok(c) => c.to_string(),
            Err(e) => format!("<{:04x}>", e.unpaired_surrogate()),
        })
        .collect()
}

/// `name` by Windows' rule for letter case: each UTF-16 unit by itself, to its one capital. Not
/// Rust's: `ß` has no single capital, and the Kelvin sign is one already.
fn capitals(name: &[u16]) -> Vec<u16> {
    name.iter()
        .map(|&u| {
            let mut up = char::from_u32(u.into())
                .into_iter()
                .flat_map(char::to_uppercase);
            match (up.next(), up.next()) {
                (Some(c), None) => u16::try_from(u32::from(c)).unwrap_or(u),
                _ => u,
            }
        })
        .collect()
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

    /// A folder another disk is mounted on.
    pub fn volume(self, p: &str) -> FakePc {
        self.put(p, Look::Volume)
    }

    /// The file `long`, which `short` opens too: by a short name, or by another drive's letter.
    pub fn short_name(self, short: &str, long: &str) -> FakePc {
        let mut pc = self.file(long).file(short);
        pc.long.insert(low(Path::new(short)), long.into());
        pc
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

    pub fn value(self, hive: Hive, key: &str, name: &str, data: Data) -> FakePc {
        let whole = |kind, data| Stored::Whole { kind, data };
        let data = match data {
            Data::Text(t) => {
                let units = t.encode_utf16().chain(Some(0));
                whole(Stored::TEXT, units.flat_map(u16::to_le_bytes).collect())
            }
            Data::Bytes(b) => whole(Stored::BINARY, b),
            Data::Number(n) => whole(Stored::NUMBER, n.to_le_bytes().to_vec()),
            Data::TooLong => Stored::TooLong,
            // A number of 64 bits, which no list reads.
            Data::Other => whole(11, vec![0; 8]),
        };
        self.raw(hive, key, &units(name), data)
    }

    /// A value exactly as Windows has it.
    pub fn raw(mut self, hive: Hive, key: &str, name: &[u16], data: Stored) -> FakePc {
        let name = name.to_vec();
        self.values.push((hive, key.into(), Raw { name, data }));
        self
    }

    /// A file whose name a text can't tell from another's, or can't hold.
    pub fn raw_name(mut self, dir: &str, name: &[u16]) -> FakePc {
        self.names.push((low(Path::new(dir)), name.to_vec()));
        self.file(&format!("{dir}\\{}", part(name)))
    }

    /// Everyone's Startup folder, empty.
    pub fn everyone(self, dir: &str) -> FakePc {
        self.text(Hive::Machine, FOLDERS, "Common Startup", dir)
            .dir(dir)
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

    /// A key that went is there again.
    pub fn restore(&self, hive: Hive, key: &str) {
        let mut gone = self.gone.borrow_mut();
        gone.retain(|(h, k)| *h != hive || k != key);
    }

    /// From now on (or no longer) the key can't be read.
    pub fn lock(&self, hive: Hive, key: &str, locked: bool) {
        let mut all = self.locked.borrow_mut();
        all.retain(|(h, k)| *h != hive || k != key);
        if locked {
            all.push((hive, key.into()));
        }
    }

    /// A key that is listed, and that nothing is found by its name.
    pub fn unopened_key(mut self, hive: Hive, key: &str) -> FakePc {
        self.unopened.push((hive, key.into()));
        self
    }

    pub fn app_path_of(mut self, exe: &str, path: &str) -> FakePc {
        self.app_paths.insert(exe.to_lowercase(), path.into());
        self
    }

    pub fn network_drive(mut self, letter: char) -> FakePc {
        self.network.push(letter);
        self
    }

    /// The names of what is in a folder.
    fn names_in(&self, dir: &Path) -> Vec<String> {
        self.note(dir);
        let under = format!("{}\\", low(dir));
        self.at
            .keys()
            .filter_map(|p| p.strip_prefix(&under))
            .filter(|n| !n.contains('\\'))
            .map(str::to_string)
            .collect()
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
        let names = self.names_in(dir);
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

impl Reader for FakePc {
    fn has_32_bit_view(&self) -> bool {
        !self.only_32_bit
    }
    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String> {
        if self.gone.borrow().contains(&(hive, key.into())) {
            return Ok(Vec::new());
        }
        let locked = self.locked.borrow();
        let mut refused = self.refused.iter().chain(locked.iter());
        if refused.any(|(h, k)| *h == hive && k == key) {
            return Err("access denied".into());
        }
        let here = |(h, k, _): &&(Hive, String, Raw)| *h == hive && k.eq_ignore_ascii_case(key);
        Ok(self
            .values
            .iter()
            .filter(here)
            .map(|v| v.2.clone())
            .collect())
    }
    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String> {
        assert!(!name.contains(&0), "Windows would stop at the NUL");
        let values = self.raw_values(hive, key)?;
        let found = values
            .into_iter()
            .find(|v| self.order(&v.name, name).is_eq());
        Ok(found.map(|v| v.data))
    }
    fn everyones_folder(&self) -> Option<PathBuf> {
        let name = units("Common Startup");
        match self.raw_value(Hive::Machine, FOLDERS, &name).ok()??.says() {
            Data::Text(dir) => local_dir(Path::new(&dir), self),
            _ => None,
        }
    }
    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String> {
        let raw = self.names.iter().filter(|(d, _)| *d == low(dir));
        let raw: Vec<Vec<u16>> = raw.map(|(_, n)| n.clone()).collect();
        let written: Vec<String> = raw.iter().map(|n| part(n).to_lowercase()).collect();
        let others = self.names_in(dir).into_iter();
        let others = others.filter(|n| !written.contains(n)).map(|n| units(&n));
        Ok(others.chain(raw.iter().cloned()).collect())
    }
    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf {
        dir.join(part(name))
    }
    fn raw_file(&self, path: &Path, cap: u64) -> Contents {
        if path.file_name().is_some_and(is_misread) {
            return Contents::Unread;
        }
        match self.look(path) {
            Look::File => {}
            Look::Unknown | Look::Online => return Contents::Unread,
            Look::Nothing | Look::Dir | Look::Volume | Look::Link(_) => return Contents::NoFile,
        }
        self.opened.borrow_mut().push(path.to_path_buf());
        match self.bytes.get(&opens(path)) {
            None => Contents::Unread,
            Some(b) if b.len() as u64 > cap => Contents::TooLong,
            Some(b) => Contents::Whole(b.clone()),
        }
    }
    fn order(&self, a: &[u16], b: &[u16]) -> Ordering {
        capitals(a).cmp(&capitals(b))
    }
}

impl Pc for FakePc {
    fn account(&self) -> Option<String> {
        Some("someone".into())
    }
    fn windows(&self) -> (u32, u32) {
        if self.seven { (6, 1) } else { (10, 0) }
    }
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String> {
        let raw = self.raw_values(hive, key)?;
        Ok(raw.into_iter().map(Value::from).collect())
    }
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String> {
        if self.refused.iter().any(|(h, k)| *h == hive && k == key) {
            return Err("access denied".into());
        }
        let under = format!("{}\\", key.to_lowercase());
        let mut out: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let values = self.values.iter().map(|(h, k, _)| (h, k));
        for (h, k) in values.chain(self.unopened.iter().map(|(h, k)| (h, k))) {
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
    fn final_path(&self, path: &Path) -> Option<PathBuf> {
        let short = |name: &str| {
            let mut after = name.split('~').skip(1);
            after.any(|s| s.starts_with(|c: char| c.is_ascii_digit()))
        };
        match self.long.get(&low(path)) {
            Some(real) => Some(real.clone()),
            // A test that means a long name like this says so.
            None if low(path).split('\\').any(short) => None,
            None => Some(path.to_path_buf()),
        }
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
