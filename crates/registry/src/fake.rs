//! A made-up PC for the tests: keys, files and folders, and what can't be read.

use std::collections::{BTreeMap, BTreeSet};

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree, RegValue, RegView};

use crate::text::{low, program_paths};
use crate::{Listed, Pc, There, Unread, real_key};

/// The made-up account's classes.
const CLASSES: &str = "S-1-5-21-9-9-9-1001_Classes";

/// A 64-bit Windows with nothing on it but its own folders. As on a real one,
/// `HKCU\Software\Classes` is a link: what is put there is under `HKU\<SID>_Classes`. The classes
/// of 32-bit programs are behind another one. Nothing is read through a link.
pub struct FakePc {
    /// By the real key's identity: its own name, and its values.
    keys: BTreeMap<String, (RegKey, Vec<NamedValue>)>,
    here: BTreeSet<String>,
    unknown: Vec<String>,
    unread: Vec<String>,
    odd: Vec<String>,
    cut: Vec<String>,
    variables: Vec<(String, String)>,
    pub one_view: bool,
    /// The account's settings go with it to other PCs.
    pub roams: bool,
    /// Windows' own folder; none: it isn't known.
    pub windows: Option<String>,
}

impl Default for FakePc {
    fn default() -> Self {
        let variables = [
            ("SystemRoot", r"C:\Windows"),
            ("ProgramFiles", r"C:\Program Files"),
            ("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        ];
        let mut pc = FakePc {
            keys: BTreeMap::new(),
            here: BTreeSet::new(),
            unknown: Vec::new(),
            unread: Vec::new(),
            odd: Vec::new(),
            cut: Vec::new(),
            variables: variables
                .map(|(n, v)| (n.to_owned(), v.to_owned()))
                .to_vec(),
            one_view: false,
            roams: false,
            windows: Some(r"C:\Windows".to_owned()),
        };
        pc.put(r"C:\Windows\System32\rundll32.exe");
        pc.put(r"C:\Windows\SysWOW64\rundll32.exe");
        pc.put(r"C:\Program Files (x86)");
        pc.put(r"C:\Program Files");
        pc
    }
}

impl FakePc {
    /// A file or folder, with the folders above it.
    pub fn put(&mut self, path: &str) {
        let path = low(path);
        for (at, _) in path.match_indices('\\') {
            self.here.insert(path[..at].to_owned());
        }
        self.here.insert(path);
    }

    /// Nothing is known about what is at and under `path`.
    pub fn cant_look(&mut self, path: &str) {
        self.unknown.push(low(path));
    }

    /// What `%name%` stands for.
    pub fn variable(&mut self, name: &str, value: &str) {
        self.variables.push((name.to_owned(), value.to_owned()));
    }

    fn started(&self, command: &str, path: &str) -> There {
        let rest = command.split_once(path).map_or("", |(_, rest)| rest);
        if low(path).ends_with(r"\rundll32.exe") && self.at(path) == There::Here {
            let library = rest.trim_start_matches('"').trim();
            return self.at(library.split(',').next().unwrap_or_default());
        }
        self.at(path)
    }

    /// The key that `key` is, also behind the link.
    fn real(&self, key: &RegKey) -> RegKey {
        real_key(self, key).expect("the account's classes are known")
    }

    /// A key, with the keys above it.
    pub fn key(&mut self, key: &RegKey) {
        let mut key = Some(self.real(key));
        while let Some(k) = key {
            key = k.parent();
            self.keys.entry(k.id()).or_insert((k, Vec::new()));
        }
    }

    pub fn value(&mut self, key: &RegKey, name: &str, value: RegValue) {
        self.key(key);
        let real = self.real(key);
        let (_, values) = self.keys.get_mut(&real.id()).expect("just made");
        values.retain(|v| v.name != name);
        values.push(NamedValue {
            name: name.to_owned(),
            value,
        });
    }

    /// Takes a key away with all under it.
    pub fn remove(&mut self, key: &RegKey) {
        let real = self.real(key);
        self.keys.retain(|_, (k, _)| !k.is_within(&real));
    }

    /// The key can't be read.
    pub fn cant_read(&mut self, key: &RegKey) {
        self.unread.push(self.real(key).id());
    }

    /// One entry of the key has a name that isn't valid Unicode.
    pub fn odd_name(&mut self, key: &RegKey) {
        self.odd.push(self.real(key).id());
    }

    /// The key has more entries than are read.
    pub fn too_many(&mut self, key: &RegKey) {
        self.cut.push(self.real(key).id());
    }

    fn listed<T>(&self, key: &RegKey, items: Vec<T>) -> Result<Listed<T>, Unread> {
        // `Software\Wow6432Node\Classes` is a link of Windows' own too.
        let linked = !self.one_view
            && key.view == RegView::Bits32
            && key.is_within(&hklm(r"Software\Classes").in_view(RegView::Bits32));
        if linked || self.real(key) != *key || self.unread.contains(&key.id()) {
            return Err(Unread);
        }
        Ok(Listed {
            items,
            odd: usize::from(self.odd.contains(&key.id())),
            cut: self.cut.contains(&key.id()),
        })
    }

    fn under(&self, key: &RegKey) -> Vec<RegKey> {
        let mut under: Vec<RegKey> = self
            .keys
            .values()
            .filter(|(k, _)| k.parent().is_some_and(|p| p == *key))
            .map(|(k, _)| k.clone())
            .collect();
        under.sort_by_key(RegKey::id);
        under
    }
}

fn own_name(key: &RegKey) -> String {
    key.path.rsplit('\\').next().unwrap_or_default().to_owned()
}

impl Pc for FakePc {
    fn two_views(&self) -> bool {
        !self.one_view
    }

    fn windows(&self) -> Option<String> {
        self.windows.clone()
    }

    fn expand(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for (name, value) in &self.variables {
            let name = format!("%{}%", name.to_lowercase());
            while let Some(at) = text.to_ascii_lowercase().find(&name) {
                text.replace_range(at..at + name.len(), value);
            }
        }
        text
    }

    fn account_classes(&self) -> Result<RegKey, Unread> {
        Ok(RegKey::new(RegRoot::Users, CLASSES))
    }

    fn roams(&self) -> bool {
        self.roams
    }

    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        let values = self.keys.get(&key.id()).map(|(_, v)| v.clone());
        self.listed(key, values.unwrap_or_default())
    }

    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        self.listed(key, self.under(key).iter().map(own_name).collect())
    }

    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        self.listed(key, Vec::<()>::new())?;
        Ok(self.keys.contains_key(&key.id()))
    }

    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        let listed = self.values(key)?;
        if listed.odd > 0 || listed.cut {
            return Err(Unread);
        }
        let Some((own, _)) = self.keys.get(&key.id()) else {
            return Ok(None);
        };
        let mut tree = RegTree {
            name: own_name(own),
            values: listed.items,
            ..RegTree::default()
        };
        for under in self.under(key) {
            tree.subkeys.extend(self.tree(&under)?);
        }
        Ok(Some(tree))
    }

    fn at(&self, path: &str) -> There {
        let path = low(path);
        let path = path.trim_end_matches('\\');
        let drive = path.get(1..3) == Some(r":\");
        if !drive || self.unknown.iter().any(|u| crate::text::within(path, u)) {
            There::Unknown
        } else if self.here.contains(path) {
            There::Here
        } else {
            There::Missing
        }
    }

    fn program(&self, command: &str) -> There {
        let mut paths = program_paths(command);
        let exe = format!("{command}.exe");
        if paths.is_empty() && !command.starts_with('"') {
            // Without a known ending all of it can be the path, and `.exe` is tried too.
            paths = vec![command, &exe];
        }
        let mut answers = paths.iter().map(|path| self.started(command, path));
        let sure = answers.find(|there| *there != There::Missing);
        let none = if paths.is_empty() {
            There::Unknown
        } else {
            There::Missing
        };
        sure.unwrap_or(none)
    }
}

/// `HKEY_LOCAL_MACHINE\` this.
pub fn hklm(path: &str) -> RegKey {
    RegKey::new(RegRoot::LocalMachine, path)
}

/// `HKEY_CURRENT_USER\` this.
pub fn hkcu(path: &str) -> RegKey {
    RegKey::new(RegRoot::CurrentUser, path)
}
