//! Options > Include: the person's own files and folders to clean. They are what Custom Clean's
//! "Custom Files and Folders" does: that item is unticked until the person ticks it, and it loses
//! something, so a clean asks first.
//!
//! Every entry is judged by [`Places`] when it is added and again at each analysis, and has the number
//! of the drive it was added on: a letter alone can be another stick tomorrow. It becomes an ordinary
//! item for Analyze, which goes down from the folder and through no link, leaves the
//! exclusions alone, and has its limits.

use mcl_cleaners::model::EntryKind;
use mcl_cleaners::model::RegexFilter;
use mcl_cleaners::pattern::Dialect;
use mcl_cleaners::{FileRule, FolderPolicy, Item, ItemKind, Rule, Source, WindowsRange};
use serde_json::{Value, json};

use crate::exclude::{only, read_kinds, text};
use crate::paths::{self, Lies, Wrong, is_every, lies, split};
use crate::places::{Is, Look, Places, Refused};
use crate::{Kept, Vars};

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inclusion {
    pub goes: Goes,
    /// The volume it was added on ([`Look::drive`]). Without one it is refused.
    pub drive: Option<u32>,
}

/// What an entry names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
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
        paths::path(path).map(|p| Goes::File(p).into())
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
        let folder = Folder {
            path,
            kinds,
            subfolders,
            itself,
        };
        Ok(Goes::Folder(folder.plain()).into())
    }

    pub fn path(&self) -> &str {
        match &self.goes {
            Goes::File(p) => p,
            Goes::Folder(f) => &f.path,
        }
    }

    /// A new entry as it goes on the list: its path spelled as the disk has it, long names and all,
    /// and the drive it is on. Or why it doesn't.
    pub fn found(mut self, places: &Places, look: &dyn Look) -> Result<Inclusion, Refused> {
        places.look(self.path(), self.is(), look)?;
        let real = look.real(self.path()).ok_or(Refused::Elsewhere)?;
        self.drive = Some(look.drive(&real).ok_or(Refused::Unreadable)?);
        match &mut self.goes {
            Goes::File(p) => *p = real,
            Goes::Folder(f) => f.path = real,
        }
        Ok(self)
    }

    /// Whether both name the same place, on the same drive.
    pub fn same_place(&self, other: &Inclusion) -> bool {
        let file = |i: &Inclusion| matches!(i.goes, Goes::File(_));
        self.drive == other.drive
            && file(self) == file(other)
            && lies(self.path(), other.path()) == Lies::Same
    }

    fn is(&self) -> Is {
        match &self.goes {
            Goes::File(_) => Is::File,
            Goes::Folder(f) if f.subfolders => Is::Tree,
            Goes::Folder(_) => Is::Folder,
        }
    }

    /// What of it goes, in a few words.
    pub fn what(&self) -> String {
        let Goes::Folder(f) = &self.goes else {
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
        places.look(self.path(), self.is(), look)?;
        match self.drive {
            Some(n) if look.drive(self.path()) == Some(n) => Ok(()),
            _ => Err(Refused::OtherDrive),
        }
    }

    /// Entry `n` of the list as an item for Analyze.
    pub(crate) fn item(&self, n: usize, vars: &mut Vars) -> Item {
        let rule = match &self.goes {
            Goes::File(path) => {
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
            Goes::Folder(f) => FileRule {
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

impl From<Goes> for Inclusion {
    /// Not on the list yet: [`Inclusion::found`] looks which drive it is on.
    fn from(goes: Goes) -> Inclusion {
        Inclusion { goes, drive: None }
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
        let drive = match o.get("drive") {
            Some(n) => Some(u32::try_from(n.as_u64()?).ok()?),
            None => None,
        };
        let goes = match text(o, "type")? {
            "file" if only(o, &["type", "path", "drive"]) => Goes::File(path),
            "folder"
                if only(
                    o,
                    &["type", "path", "kinds", "subfolders", "itself", "drive"],
                ) =>
            {
                let yes = |key: &str| o.get(key)?.as_bool();
                let folder = Folder {
                    path,
                    kinds: read_kinds(o.get("kinds")?)?,
                    subfolders: yes("subfolders")?,
                    itself: yes("itself")?,
                };
                Goes::Folder(folder.plain())
            }
            _ => return None,
        };
        Some(Inclusion { goes, drive })
    }

    fn write(&self) -> Value {
        let mut value = match &self.goes {
            Goes::File(p) => json!({ "type": "file", "path": p }),
            Goes::Folder(f) => json!({
                "type": "folder",
                "path": f.path,
                "kinds": f.kinds,
                "subfolders": f.subfolders,
                "itself": f.itself,
            }),
        };
        if let Some(n) = self.drive {
            value["drive"] = json!(n);
        }
        value
    }
}
