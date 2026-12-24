//! Options > Include: the person's own files and folders to clean. They are what Custom Clean's
//! "Custom Files and Folders" does: that item is unticked until the person ticks it, and it loses
//! something, so a clean asks first.
//!
//! Every entry is judged by [`Places`] when it is added and again at each analysis, and becomes an
//! ordinary item for Analyze, which goes down from the folder and through no link, leaves the
//! exclusions alone, and has its limits.

use mcl_cleaners::model::EntryKind;
use mcl_cleaners::model::RegexFilter;
use mcl_cleaners::pattern::Dialect;
use mcl_cleaners::{FileRule, FolderPolicy, Item, ItemKind, Rule, Source, WindowsRange};
use serde_json::{Value, json};

use crate::exclude::{only, read_kinds, text};
use crate::paths::{self, Wrong, is_every, split};
use crate::places::{Look, Places, Refused};
use crate::{Kept, Vars};

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inclusion {
    File(String),
    Folder(Folder),
}

/// A folder, and what of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    /// Only files of these kinds; empty: every file.
    pub kinds: Vec<String>,
    /// The folders in it too.
    pub subfolders: bool,
    /// The folder itself goes with its content.
    pub itself: bool,
}

impl Inclusion {
    pub fn file(path: &str) -> Result<Inclusion, Wrong> {
        paths::path(path).map(Inclusion::File)
    }

    /// `kinds` may be empty: every file. The folder itself goes only when everything in it does: with
    /// kinds, or without its folders, `itself` doesn't count.
    pub fn folder(
        path: &str,
        kinds: &str,
        subfolders: bool,
        itself: bool,
    ) -> Result<Inclusion, Wrong> {
        let path = paths::path(path)?;
        let kinds = match kinds.trim() {
            "" => Vec::new(),
            some => paths::kinds(some)?,
        };
        Ok(Inclusion::Folder(
            Folder {
                path,
                kinds,
                subfolders,
                itself,
            }
            .plain(),
        ))
    }

    pub fn path(&self) -> &str {
        match self {
            Inclusion::File(p) => p,
            Inclusion::Folder(f) => &f.path,
        }
    }

    /// The same entry with its path spelled as the disk has it (`real`), long names and all.
    pub fn at(mut self, real: String) -> Inclusion {
        match &mut self {
            Inclusion::File(p) => *p = real,
            Inclusion::Folder(f) => f.path = real,
        }
        self
    }

    /// What of it goes, in a few words.
    pub fn what(&self) -> String {
        let Inclusion::Folder(f) = self else {
            return "This file".to_owned();
        };
        let files = match f.kinds.is_empty() {
            true => "Every file".to_owned(),
            false => f.kinds.join("; "),
        };
        match (f.itself, f.subfolders) {
            (true, _) => "The folder, with everything in it".to_owned(),
            (false, true) => format!("{files}, in its folders too"),
            (false, false) => format!("{files}, not in its folders"),
        }
    }

    /// Why this isn't cleaned, if it isn't ([`Places::look`]).
    pub fn judge(&self, places: &Places, look: &dyn Look) -> Result<(), Refused> {
        places.look(self.path(), matches!(self, Inclusion::Folder(_)), look)
    }

    /// Entry `n` of the list as an item for Analyze.
    pub(crate) fn item(&self, n: usize, vars: &mut Vars) -> Item {
        let rule = match self {
            Inclusion::File(path) => {
                // A drive's root is refused before this.
                let (folder, name) = split(path).unwrap_or((path, ""));
                FileRule {
                    folder: vars.of(folder),
                    names: vec![name.to_owned()],
                    recurse: false,
                    folders: FolderPolicy::Keep,
                    only: Some(EntryKind::File),
                    filter: RegexFilter::default(),
                    truncate: false,
                    dialect: Dialect::Winapp2,
                }
            }
            Inclusion::Folder(f) => FileRule {
                folder: vars.of(&f.path),
                names: f.kinds.clone(),
                recurse: f.subfolders,
                folders: match (f.itself, f.subfolders && f.kinds.is_empty()) {
                    (true, true) => FolderPolicy::SubfoldersAndSelf,
                    (false, true) => FolderPolicy::Subfolders,
                    (_, false) => FolderPolicy::Keep,
                },
                only: None,
                filter: RegexFilter::default(),
                truncate: false,
                dialect: Dialect::Winapp2,
            },
        };
        Item {
            id: format!("person/include/{n}"),
            // How its names are read; it is from no definition file.
            source: Source::Winapp2,
            file: "",
            application: "Advanced".to_owned(),
            name: "Custom Files and Folders".to_owned(),
            description: None,
            kind: ItemKind::Loses,
            unread: false,
            warning: None,
            min_age: None,
            close_first: Vec::new(),
            default_on: false,
            windows: WindowsRange::default(),
            detect: Vec::new(),
            rules: vec![Rule::Files(rule)],
            lines: Vec::new(),
            excludes: Vec::new(),
        }
    }
}

impl Folder {
    /// Without what contradicts itself: the less that is deleted counts.
    fn plain(mut self) -> Folder {
        if self.kinds.iter().any(|k| is_every(k)) {
            self.kinds.clear();
        }
        self.itself &= self.subfolders && self.kinds.is_empty();
        self
    }
}

impl Kept for Inclusion {
    fn read(value: &Value) -> Option<Inclusion> {
        let o = value.as_object()?;
        let path = paths::path(text(o, "path")?).ok()?;
        match text(o, "type")? {
            "file" if only(o, &["type", "path"]) => Some(Inclusion::File(path)),
            "folder" if only(o, &["type", "path", "kinds", "subfolders", "itself"]) => {
                let yes = |key: &str| o.get(key)?.as_bool();
                let folder = Folder {
                    path,
                    kinds: read_kinds(o.get("kinds")?)?,
                    subfolders: yes("subfolders")?,
                    itself: yes("itself")?,
                };
                Some(Inclusion::Folder(folder.plain()))
            }
            _ => None,
        }
    }

    fn write(&self) -> Value {
        match self {
            Inclusion::File(p) => json!({ "type": "file", "path": p }),
            Inclusion::Folder(f) => json!({
                "type": "folder",
                "path": f.path,
                "kinds": f.kinds,
                "subfolders": f.subfolders,
                "itself": f.itself,
            }),
        }
    }
}
