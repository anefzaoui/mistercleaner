//! A made-up PC for the tests: files, keys, tasks and services, and what can't be read.

use std::collections::{BTreeMap, BTreeSet};

use mcl_changes::{NamedValue, RegKey, RegRoot, RegValue, StartType};

use crate::path::{low, parent, tidy, within};
use crate::{Item, Kind, Pc, Place, Real, Service, Task, UNINSTALL, Unread};

const PROFILE: &str = r"C:\Users\someone";

/// A 64-bit Windows with its own folders and nothing else on it.
#[derive(Clone)]
pub struct FakePc {
    /// By [`low`]: the path as it is spelled, what it is, its size, and where a link leads.
    files: BTreeMap<String, (String, Kind, u64, Option<String>)>,
    short: Vec<(String, String)>,
    shortcuts: BTreeMap<String, String>,
    /// By the key's identity: the key and its values.
    keys: BTreeMap<String, (RegKey, Vec<NamedValue>)>,
    closed: Vec<String>,
    closed_keys: BTreeSet<String>,
    pub tasks: Result<Vec<Task>, Unread>,
    pub services: Result<Vec<Service>, Unread>,
    pub personal: Result<Vec<String>, Unread>,
    pub places: Vec<(Place, String)>,
    pub one_view: bool,
    pub hides_tasks: bool,
}

impl Default for FakePc {
    fn default() -> FakePc {
        FakePc::new()
    }
}

impl FakePc {
    pub fn new() -> FakePc {
        let data = format!(r"{PROFILE}\AppData");
        let own = |rest: &str| format!(r"{data}\{rest}");
        let menu = r"Microsoft\Windows\Start Menu";
        let places = vec![
            (Place::Windows, r"C:\Windows".to_owned()),
            (Place::Profile, PROFILE.to_owned()),
            (Place::ProgramFiles, r"C:\Program Files".to_owned()),
            (Place::ProgramFiles32, r"C:\Program Files (x86)".to_owned()),
            (Place::ProgramData, r"C:\ProgramData".to_owned()),
            (Place::Roaming, own("Roaming")),
            (Place::Local, own("Local")),
            (Place::LocalLow, own("LocalLow")),
            (Place::StartMenu, own(&format!(r"Roaming\{menu}"))),
            (Place::EveryonesStartMenu, format!(r"C:\ProgramData\{menu}")),
            (Place::Desktop, format!(r"{PROFILE}\Desktop")),
            (
                Place::EveryonesDesktop,
                r"C:\Users\Public\Desktop".to_owned(),
            ),
        ];
        let mut pc = FakePc {
            files: BTreeMap::new(),
            short: Vec::new(),
            shortcuts: BTreeMap::new(),
            keys: BTreeMap::new(),
            closed: Vec::new(),
            closed_keys: BTreeSet::new(),
            tasks: Ok(Vec::new()),
            services: Ok(Vec::new()),
            personal: Ok(vec![format!(r"{PROFILE}\Documents")]),
            places: places.clone(),
            one_view: false,
            hides_tasks: false,
        };
        for (_, path) in &places {
            pc.folder(path);
        }
        pc.file(r"C:\Windows\System32\msiexec.exe", 1);
        pc
    }

    fn put(&mut self, path: &str, kind: Kind, size: u64, to: Option<&str>) {
        // `C:\Windows.\Foo` is a folder in Windows'.
        let path = &tidy(path).unwrap_or_else(|| path.to_owned());
        if let Some(above) = parent(path) {
            if above.len() > 2 {
                if !self.files.contains_key(&low(above)) {
                    self.folder(above);
                }
            } else {
                self.files
                    .insert(low(above), (format!("{above}\\"), Kind::Folder, 0, None));
            }
        }
        let own = (path.to_owned(), kind, size, to.map(str::to_owned));
        self.files.insert(low(path), own);
    }

    pub fn folder(&mut self, path: &str) {
        self.put(path, Kind::Folder, 0, None);
    }

    pub fn file(&mut self, path: &str, size: u64) {
        self.put(path, Kind::File, size, None);
    }

    pub fn online(&mut self, path: &str) {
        self.put(path, Kind::Online, 1, None);
    }

    /// A link at `path` that leads to `to`.
    pub fn link(&mut self, path: &str, to: &str) {
        self.put(path, Kind::Link, 0, Some(to));
    }

    pub fn shortcut(&mut self, path: &str, target: &str) {
        self.file(path, 1_000);
        self.shortcuts.insert(low(path), target.to_owned());
    }

    /// `short` is Windows' short name for the folder `long`.
    pub fn short(&mut self, short: &str, long: &str) {
        self.short.push((low(short), long.to_owned()));
    }

    /// Takes away what is at and under `path`.
    pub fn take(&mut self, path: &str) {
        self.files.retain(|p, _| !within(p, &low(path)));
    }

    /// Nothing is known of what is at and under `path`.
    pub fn cant_look(&mut self, path: &str) {
        self.closed.push(low(path));
    }

    pub fn key(&mut self, key: &RegKey) {
        let mut next = Some(key.clone());
        while let Some(key) = next {
            next = key.parent();
            self.keys.entry(key.id()).or_insert((key, Vec::new()));
        }
    }

    pub fn value(&mut self, key: &RegKey, name: &str, value: RegValue) {
        self.key(key);
        let (_, values) = self.keys.get_mut(&key.id()).expect("just made");
        values.retain(|v| !v.name.eq_ignore_ascii_case(name));
        values.push(NamedValue {
            name: name.to_owned(),
            value,
        });
    }

    pub fn text(&mut self, key: &RegKey, name: &str, text: &str) {
        self.value(key, name, RegValue::sz(text));
    }

    /// Takes a key away with all under it.
    pub fn take_key(&mut self, key: &RegKey) {
        self.keys.retain(|_, (k, _)| !k.is_within(key));
    }

    pub fn cant_read(&mut self, key: &RegKey) {
        self.closed_keys.insert(key.id());
    }

    /// An installed program's entry, everyone's, with these values; gives its key.
    pub fn program(&mut self, entry: &str, values: &[(&str, &str)]) -> RegKey {
        let key = RegKey::new(RegRoot::LocalMachine, UNINSTALL).child(entry);
        self.key(&key);
        for (name, text) in values {
            self.text(&key, name, text);
        }
        key
    }

    pub fn service(&mut self, name: &str, command: &str, driver: bool) {
        let service = Service {
            name: name.to_owned(),
            shown: format!("{name} service"),
            command: command.to_owned(),
            driver,
            start: StartType::Automatic,
        };
        self.services.as_mut().expect("services").push(service);
    }

    pub fn task(&mut self, path: &str, starts: &[&str]) {
        let task = Task {
            path: path.to_owned(),
            on: true,
            starts: starts.iter().map(|s| Some((*s).to_owned())).collect(),
        };
        self.tasks.as_mut().expect("tasks").push(task);
    }

    /// `path` with the first link or short name in it taken for what it stands for.
    fn led(&self, path: &str) -> Option<String> {
        let own = low(path);
        for (short, long) in &self.short {
            if within(&own, short) {
                return Some(format!("{long}{}", &own[short.len()..]));
            }
        }
        self.files.iter().find_map(|(at, (_, _, _, to))| {
            let to = to.as_ref()?;
            within(&own, at).then(|| format!("{to}{}", &own[at.len()..]))
        })
    }
}

impl Pc for FakePc {
    fn two_views(&self) -> bool {
        !self.one_view
    }

    fn place(&self, place: Place) -> Option<String> {
        let mut places = self.places.iter();
        places
            .find(|(p, _)| *p == place)
            .map(|(_, path)| path.clone())
    }

    fn personal(&self) -> Result<Vec<String>, Unread> {
        self.personal.clone()
    }

    fn expand(&self, text: &str) -> String {
        text.replace("%ProgramFiles%", r"C:\Program Files")
    }

    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        if self.closed_keys.contains(&key.id()) {
            return Err(Unread);
        }
        Ok(self.keys.contains_key(&key.id()))
    }

    fn keys(&self, key: &RegKey) -> Result<Vec<String>, Unread> {
        self.key_exists(key)?;
        let under = self
            .keys
            .values()
            .filter(|(k, _)| k.parent().is_some_and(|p| p == *key));
        Ok(under
            .map(|(k, _)| k.path.rsplit('\\').next().unwrap_or_default().to_owned())
            .collect())
    }

    fn values(&self, key: &RegKey) -> Result<Vec<NamedValue>, Unread> {
        self.key_exists(key)?;
        let values = self.keys.get(&key.id()).map(|(_, v)| v.clone());
        Ok(values.unwrap_or_default())
    }

    fn real(&self, path: &str) -> Real {
        let mut path = path.to_owned();
        for _ in 0..8 {
            match self.led(&path) {
                Some(to) => path = to,
                None => break,
            }
        }
        let own = low(&path);
        if self.closed.iter().any(|c| within(&own, c)) {
            return Real::Unknown;
        }
        match self.files.get(&own) {
            Some((path, kind, _, _)) => Real::Is {
                path: path.clone(),
                folder: *kind == Kind::Folder,
            },
            None => Real::Missing,
        }
    }

    fn list(&self, folder: &str) -> Result<Vec<Item>, Unread> {
        let folder = low(folder);
        if self.closed.iter().any(|c| within(&folder, c)) {
            return Err(Unread);
        }
        let inside = self
            .files
            .iter()
            .filter(|(p, _)| parent(p) == Some(folder.as_str()));
        Ok(inside
            .map(|(_, (path, kind, size, _))| Item {
                name: crate::path::last(path).to_owned(),
                kind: *kind,
                size: *size,
            })
            .collect())
    }

    fn shortcut(&self, file: &str) -> Result<Option<String>, Unread> {
        Ok(self.shortcuts.get(&low(file)).cloned())
    }

    fn tasks(&self) -> Result<Vec<Task>, Unread> {
        self.tasks.clone()
    }

    fn sees_all_tasks(&self) -> bool {
        !self.hides_tasks
    }

    fn services(&self) -> Result<Vec<Service>, Unread> {
        self.services.clone()
    }
}
