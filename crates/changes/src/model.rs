//! What a change is: its target, the value it sets, the state before and after, and how it is
//! undone. Everything here is plain data, written to the journal as JSON.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::services::TaskCopy;

/// A registry hive, as Windows names its predefined keys. Changes name keys under `HKLM`, `HKCU`
/// or `HKU`; `HKCR` and `HKCC` are views of other keys and are refused as a change's root (they
/// may still name an exclusion, which then holds for every key they show).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegRoot {
    #[serde(rename = "HKLM")]
    LocalMachine,
    /// The hive of the account Mister Cleaner runs as (an elevated copy started by another
    /// administrator account sees that account's); another account's hive is `Users\<SID>`.
    #[serde(rename = "HKCU")]
    CurrentUser,
    #[serde(rename = "HKU")]
    Users,
    #[serde(rename = "HKCR")]
    ClassesRoot,
    #[serde(rename = "HKCC")]
    CurrentConfig,
}

impl RegRoot {
    pub fn short(self) -> &'static str {
        match self {
            RegRoot::LocalMachine => "HKLM",
            RegRoot::CurrentUser => "HKCU",
            RegRoot::Users => "HKU",
            RegRoot::ClassesRoot => "HKCR",
            RegRoot::CurrentConfig => "HKCC",
        }
    }
}

/// Which registry view a key is read and written in (`KEY_WOW64_64KEY` / `KEY_WOW64_32KEY`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegView {
    /// The system's own view: 64-bit on 64-bit Windows.
    #[default]
    Native,
    /// The 32-bit programs' view (`WOW6432Node`) on 64-bit Windows.
    Bits32,
}

impl RegView {
    fn is_native(&self) -> bool {
        *self == RegView::Native
    }
}

/// A registry key: hive, view and path below the hive (`SOFTWARE\Policies\…`, no leading or
/// trailing backslash). Compared without regard to case, as Windows does.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegKey {
    pub root: RegRoot,
    #[serde(default, skip_serializing_if = "RegView::is_native")]
    pub view: RegView,
    pub path: String,
}

impl RegKey {
    /// `path` is `\`-separated and may carry stray separators; they are tidied. A `/` is part
    /// of a name, as Windows allows (`…\Content Type\text/html` is one key).
    pub fn new(root: RegRoot, path: &str) -> RegKey {
        let path = path
            .split('\\')
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>()
            .join("\\");
        RegKey {
            root,
            view: RegView::Native,
            path,
        }
    }

    pub fn in_view(mut self, view: RegView) -> RegKey {
        self.view = view;
        self
    }

    /// The key above this one; none for a hive's top.
    pub fn parent(&self) -> Option<RegKey> {
        if self.path.is_empty() {
            return None;
        }
        let path = self.path.rsplit_once('\\').map_or("", |(p, _)| p);
        Some(RegKey {
            root: self.root,
            view: self.view,
            path: path.to_owned(),
        })
    }

    pub fn child(&self, name: &str) -> RegKey {
        let path = if self.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}\\{name}", self.path)
        };
        RegKey::new(self.root, &path).in_view(self.view)
    }

    /// This key, or one under it.
    pub fn is_within(&self, other: &RegKey) -> bool {
        if self.root != other.root || self.view != other.view {
            return false;
        }
        let (a, b) = (fold(&self.path), fold(&other.path));
        b.is_empty() || a == b || a.starts_with(&format!("{b}\\"))
    }

    /// The identity used to compare keys: hive, view, lower-cased path.
    pub fn id(&self) -> String {
        format!("{}|{:?}|{}", self.root.short(), self.view, fold(&self.path))
    }
}

impl PartialEq for RegKey {
    fn eq(&self, other: &RegKey) -> bool {
        self.id() == other.id()
    }
}

impl Eq for RegKey {}

impl fmt::Display for RegKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.root.short())?;
        if self.view == RegView::Bits32 {
            f.write_str(" (32-bit)")?;
        }
        if !self.path.is_empty() {
            write!(f, "\\{}", self.path)?;
        }
        Ok(())
    }
}

/// Whether the key `canon` (a [`crate::hives::Hives::canon`] spelling) is `parent` or under it.
pub(crate) fn key_within(canon: &str, parent: &str) -> bool {
    canon == parent
        || canon
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('\\'))
}

/// Lower case, for names Windows compares without case.
pub(crate) fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// A registry value, exactly: its type number and raw bytes, whatever the type (`REG_NONE`,
/// `REG_LINK` and types no program declares included), so an undo writes back the same bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegValue {
    /// `REG_SZ` = 1, `REG_EXPAND_SZ` = 2, `REG_BINARY` = 3, `REG_DWORD` = 4, `REG_MULTI_SZ` = 7,
    /// `REG_QWORD` = 11, …
    #[serde(rename = "type")]
    pub kind: u32,
    #[serde(with = "hex")]
    pub data: Vec<u8>,
}

impl RegValue {
    pub const SZ: u32 = 1;
    pub const EXPAND_SZ: u32 = 2;
    pub const BINARY: u32 = 3;
    pub const DWORD: u32 = 4;
    pub const MULTI_SZ: u32 = 7;
    pub const QWORD: u32 = 11;

    pub fn dword(n: u32) -> RegValue {
        RegValue {
            kind: Self::DWORD,
            data: n.to_le_bytes().to_vec(),
        }
    }

    pub fn qword(n: u64) -> RegValue {
        RegValue {
            kind: Self::QWORD,
            data: n.to_le_bytes().to_vec(),
        }
    }

    /// A `REG_SZ`, UTF-16 with its terminating zero, as Windows stores it.
    pub fn sz(s: &str) -> RegValue {
        RegValue {
            kind: Self::SZ,
            data: s
                .encode_utf16()
                .chain([0])
                .flat_map(u16::to_le_bytes)
                .collect(),
        }
    }

    /// The text of a `REG_SZ` or `REG_EXPAND_SZ`.
    pub fn text(&self) -> String {
        let units: Vec<u16> = self
            .data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let s = String::from_utf16_lossy(&units);
        s.trim_end_matches('\0').replace('\0', " | ")
    }
}

impl fmt::Display for RegValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.kind, self.data.len()) {
            (Self::DWORD, 4) => {
                let n = u32::from_le_bytes(self.data[..4].try_into().unwrap_or([0; 4]));
                write!(f, "DWORD {n}")
            }
            (Self::QWORD, 8) => {
                let n = u64::from_le_bytes(self.data[..8].try_into().unwrap_or([0; 8]));
                write!(f, "QWORD {n}")
            }
            (Self::SZ, _) => write!(f, "text \"{}\"", self.text()),
            (Self::EXPAND_SZ, _) => write!(f, "expandable text \"{}\"", self.text()),
            (Self::MULTI_SZ, _) => write!(f, "list \"{}\"", self.text()),
            (kind, n) => write!(f, "type {kind}, {n} bytes"),
        }
    }
}

/// A value with its name (`""` is the key's default value).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedValue {
    pub name: String,
    pub value: RegValue,
}

/// A registry key exported with everything under it: what a key removal keeps to undo it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegTree {
    /// The key's own name (the last part of its path), in its case.
    pub name: String,
    pub values: Vec<NamedValue>,
    pub subkeys: Vec<RegTree>,
    /// The key's security descriptor in SDDL form (owner, group, DACL), when the system could
    /// read it; written back on import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<String>,
    /// The key's class string (`RegQueryInfoKeyW`), rarely set; written back on import.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// A volatile key (`REG_OPTION_VOLATILE`: kept in memory only, gone at restart); made so
    /// again on import.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub volatile: bool,
}

impl RegTree {
    /// Values and keys in the tree, this key included.
    pub fn counts(&self) -> (usize, usize) {
        self.subkeys
            .iter()
            .fold((self.values.len(), 1), |(v, k), s| {
                let (sv, sk) = s.counts();
                (v + sv, k + sk)
            })
    }
}

/// A file or folder as the engine compares it: kind, size, last write time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathInfo {
    pub dir: bool,
    /// Bytes (a file's size; for a folder, 0: folders are compared by their write time).
    pub size: u64,
    /// The last write time as Windows keeps it (100 ns since 1601), 0 if unknown.
    pub modified: u64,
}

/// A service's start type, `StartType` and `DelayedAutostart` together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartType {
    Boot,
    System,
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
}

impl fmt::Display for StartType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StartType::Boot => "Boot",
            StartType::System => "System",
            StartType::Automatic => "Automatic",
            StartType::AutomaticDelayed => "Automatic (delayed start)",
            StartType::Manual => "Manual",
            StartType::Disabled => "Disabled",
        })
    }
}

/// What kind of app a package removal removes; it decides what an undo can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageKind {
    /// A Store (AppX/MSIX) app installed for the account MCL runs as; `id` is its full name
    /// (`Microsoft.BingNews_4.55.62231.0_x64__8wekyb3d8bbwe`).
    Store,
    /// A Store app provisioned for new accounts; `id` is its package name
    /// (`Microsoft.BingNews`).
    Provisioned,
    /// A desktop program from Programs and Features; `id` is its key name under the computer's
    /// Uninstall key, the 64-bit view's (`<name>`) or the 32-bit view's (`HKLM32\<name>`):
    /// [`PackageId::desktop_app`] reads it. Any other spelling (the account's `HKCU\<name>`,
    /// however written) is refused for removal: an uninstaller registered for the account isn't
    /// run as administrator.
    Desktop,
}

/// Which app a package removal removes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageId {
    pub kind: PackageKind,
    pub id: String,
}

/// A desktop program's entry under the computer's Uninstall key
/// (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\<name>`, in a view).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopApp {
    pub view: RegView,
    /// The entry's key name: never empty, no `\`, no space or control character at either end.
    pub name: String,
}

impl PackageId {
    /// A desktop program's id for its entry under the computer's Uninstall key.
    pub fn desktop(app: &DesktopApp) -> PackageId {
        PackageId {
            kind: PackageKind::Desktop,
            id: match app.view {
                RegView::Native => app.name.clone(),
                RegView::Bits32 => format!("HKLM32\\{}", app.name),
            },
        }
    }

    /// The entry a desktop program's id names, read strictly: `<name>` or `HKLM32\<name>`.
    /// None for anything else (another kind, the account's hive however it is written, a path,
    /// a name with spaces around it, an empty name), which is never run.
    pub fn desktop_app(&self) -> Option<DesktopApp> {
        if self.kind != PackageKind::Desktop {
            return None;
        }
        let (view, name) = match self.id.split_once('\\') {
            Some(("HKLM32", name)) => (RegView::Bits32, name),
            Some(_) => return None,
            None => (RegView::Native, self.id.as_str()),
        };
        let edge = |c: char| c.is_whitespace() || c.is_control();
        let named_after_a_hive = name
            .split_once('/')
            .is_some_and(|(first, _)| is_hive_name(first));
        if name.is_empty()
            || name.contains('\\')
            || name.starts_with(edge)
            || name.ends_with(edge)
            || name.chars().any(char::is_control)
            || named_after_a_hive
        {
            return None;
        }
        Some(DesktopApp {
            view,
            name: name.to_owned(),
        })
    }
}

/// A hive's name in any of its spellings (`HKCU`, `HKEY_CURRENT_USER`, `HKU`, …): a desktop
/// program's name that starts with one and a `/` reads as a path, and is refused.
fn is_hive_name(s: &str) -> bool {
    let s = s.to_ascii_uppercase();
    s.starts_with("HKEY_")
        || ["HKCU", "HKU", "HKLM", "HKLM32", "HKCR", "HKCC"].contains(&s.as_str())
}

/// What the system says about an installed app: what a report and a reinstall need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageInfo {
    pub name: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub version: String,
    /// A Store app's family name (`Microsoft.BingNews_8wekyb3d8bbwe`), which finds it in the
    /// Store again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// How a Store app comes back once it is removed.
    #[serde(default)]
    pub back: Back,
    /// Windows or other apps rely on a Store app, or whether they do couldn't be read: it is
    /// never removed. So it is when nothing is said.
    #[serde(default = "yes")]
    pub needed: bool,
    /// What the person made in a Store app that goes with it ("your notes"), if that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
}

fn yes() -> bool {
    true
}

/// How a removed Store app comes back. Its own data never does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Back {
    /// Windows keeps its files (for new accounts, or another account uses it): it is registered
    /// again from them.
    Here,
    /// It came from the Microsoft Store, which may still offer it. Windows may have its files too,
    /// but tells only administrators.
    Store,
    /// Neither, or where it came from couldn't be read.
    #[default]
    Nowhere,
}

/// How a context menu entry is hidden. Both are a registry value, undone exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum MenuHide {
    /// A shell extension, blocked by its class id under
    /// `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked`.
    Blocked { clsid: String },
    /// A static verb (`…\shell\<verb>`), hidden by its `LegacyDisable` value. Named in the hive
    /// it is in (`HKLM\SOFTWARE\Classes\…` or `HKCU\Software\Classes\…`), never through
    /// `HKCR`, whose writes can land in either.
    LegacyDisable { verb: RegKey },
}

impl MenuHide {
    /// The value it sets: key, name, value.
    pub fn value(&self) -> (RegKey, String, RegValue) {
        match self {
            MenuHide::Blocked { clsid } => (
                RegKey::new(
                    RegRoot::LocalMachine,
                    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Shell Extensions\\Blocked",
                ),
                clsid.clone(),
                RegValue::sz(""),
            ),
            MenuHide::LegacyDisable { verb } => {
                (verb.clone(), "LegacyDisable".to_owned(), RegValue::sz(""))
            }
        }
    }
}

/// One change Mister Cleaner makes to the system. Each kind knows its target, how the engine
/// reads its state and how it is undone ([`Change::undo`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Set a registry value, creating the value (and keys above it) if missing.
    SetValue {
        key: RegKey,
        name: String,
        value: RegValue,
    },
    /// Remove a registry value. Give its name as it is stored: its undo writes it back under
    /// this spelling (Windows matches names without case, but shows them as written).
    DeleteValue { key: RegKey, name: String },
    /// Remove a registry key and everything under it, exported first.
    DeleteKey { key: RegKey },
    /// Move a file or folder (by its exact path) to the holding area. It is deleted for good only
    /// when the holding area is purged. With a `root`, the path must be inside that folder
    /// (checked by file identity when previewed and again when made). Of a folder only its own identity
    /// and write time are compared: a file that another program puts deeper in it after the preview
    /// goes along, and comes back with the undo.
    Remove {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<PathBuf>,
    },
    /// Clean one file away: moved to the holding area as [`Change::Remove`] does, but one that
    /// can't go is left where it is, with why ([`crate::Left`]), and the batch goes on.
    Clean {
        path: PathBuf,
        /// The folder its item names: the file must be inside it.
        root: PathBuf,
    },
    /// Move a folder to the holding area only if it is empty when its turn comes (after the
    /// batch's earlier removals of what was in it); otherwise, or when it can't be moved, it is
    /// left, and reported skipped.
    /// Earlier changes of the batch inside it don't count as overlapping it.
    RemoveEmptyFolder {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<PathBuf>,
    },
    /// Empty a file in place (its length set to 0; the file, its identity and its rights stay),
    /// a copy of its content kept in the holding area. Refused for a file with more than one
    /// hard link (emptying it would empty the others).
    Truncate {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<PathBuf>,
    },
    /// Change a service's start type.
    ServiceStart { service: String, start: StartType },
    /// Start a service, or stop it, now. Nothing of that is on the disk: when Windows starts again,
    /// the service does as its start type says. To switch one off, stop it first and set its start
    /// type after that, so that the undo sets the type first and can start it.
    ServiceRun { service: String, run: bool },
    /// Turn a scheduled task on or off (`\Microsoft\Windows\…\Name`).
    Task { task: String, enabled: bool },
    /// Delete a scheduled task, its whole definition and its rule kept in the journal. The undo
    /// registers it again; the folder it was in stays.
    DeleteTask { task: String },
    /// Remove an app.
    RemovePackage { package: PackageId },
    /// Hide a context menu entry (`label` is what the menu shows, for the preview).
    HideMenuEntry { label: String, hide: MenuHide },
}

/// What a batch must leave alone besides Mister Cleaner's own files: the person's exclusions
/// (Options, Exclude). A change to an excluded file, folder or key, to anything inside one, or to
/// a folder or key that holds one, is refused, in the preview and again when it is made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusions {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<RegKey>,
}

impl Exclusions {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.keys.is_empty()
    }
}

/// What made a batch: a purge takes the batches of one kind, so what one kind's held files are
/// freed for never ends another's undo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchKind {
    /// Files and entries cleaned away: the only kind whose undo ends by itself, after some days.
    Clean,
    Tweak,
    Uninstall,
    /// Entries the Registry page repaired: their undo stays until the person deletes it.
    Registry,
    /// Not said.
    #[default]
    Other,
}

/// How a change can be taken back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "undo", content = "why", rename_all = "snake_case")]
pub enum Undo {
    /// The old state is written back exactly.
    Exact,
    /// Moved back from the holding area exactly, until the holding area is purged.
    UntilPurged,
    /// The engine puts it back from what Windows keeps, but not as it was: a Store app, without
    /// its own data.
    WithoutData,
    /// The engine can only try: a Store app Windows may still have the files of, else a person
    /// installs it again from the Store. Never said to be more than a try.
    Try,
    /// The engine puts it back with all it was set to; what Windows wrote down of its past isn't
    /// (a scheduled task's last run and its result).
    WithoutHistory,
    /// The engine stops the service it started; those that Windows started with it, because it needs
    /// them, go on.
    OnlyItself,
    /// Nothing known brings it back.
    Never,
    /// Only the batch's restore point can bring it back.
    RestorePointOnly(String),
}

/// [`Undo::Try`] in full: sentences of their own, as it may not be read as a promise.
const TRY: &str = "Mister Cleaner can try to put it back from files Windows may still have. If that \
    fails, you can install it again from the Microsoft Store, if the Store still offers it. Its own \
    data doesn't come back";

impl Undo {
    /// It as a sentence about "it".
    pub(crate) fn sentence(&self) -> String {
        match self {
            Undo::Try => format!("{self}."),
            _ => format!("It {self}."),
        }
    }

    pub fn is_automatic(&self) -> bool {
        matches!(
            self,
            Undo::Exact
                | Undo::UntilPurged
                | Undo::WithoutData
                | Undo::WithoutHistory
                | Undo::OnlyItself
                | Undo::Try
        )
    }
}

impl fmt::Display for Undo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Undo::Exact => f.write_str("can be undone exactly"),
            Undo::UntilPurged => f.write_str("can be undone until the holding area is emptied"),
            Undo::WithoutData => f.write_str("can be put back here, without its own data"),
            Undo::WithoutHistory => {
                f.write_str("can be put back as it was, but for the record of its past runs")
            }
            Undo::OnlyItself => {
                f.write_str("can be stopped again; services started along with it go on running")
            }
            Undo::Try => f.write_str(TRY),
            Undo::Never => f.write_str("can't be put back from here, nor can its own data"),
            Undo::RestorePointOnly(why) => {
                write!(f, "only the restore point brings it back: {why}")
            }
        }
    }
}

impl Change {
    /// [`Change::Remove`] without a root.
    pub fn remove(path: impl Into<PathBuf>) -> Change {
        Change::Remove {
            path: path.into(),
            root: None,
        }
    }

    /// [`Change::RemoveEmptyFolder`] without a root.
    pub fn remove_empty_folder(path: impl Into<PathBuf>) -> Change {
        Change::RemoveEmptyFolder {
            path: path.into(),
            root: None,
        }
    }

    /// The path of a change to a file or folder, and its declared root.
    pub fn path(&self) -> Option<(&Path, Option<&Path>)> {
        match self {
            Change::Clean { path, root } => Some((path, Some(root))),
            Change::Remove { path, root }
            | Change::RemoveEmptyFolder { path, root }
            | Change::Truncate { path, root } => Some((path, root.as_deref())),
            _ => None,
        }
    }

    /// Whether one that can't be made is left, with why, and its batch goes on: a file or an
    /// empty folder to clean.
    pub fn may_be_left(&self) -> bool {
        matches!(
            self,
            Change::Clean { .. } | Change::RemoveEmptyFolder { .. }
        )
    }

    /// Whether it removes an app of the account's own: one by one, each read again right before.
    pub(crate) fn removes_app(&self) -> bool {
        matches!(self, Change::RemovePackage { package } if package.kind == PackageKind::Store)
    }

    /// Whether one that can't be made is left and its batch goes on: what [`Change::may_be_left`]
    /// says, and an app, which nothing is held of.
    pub(crate) fn goes_on(&self) -> bool {
        self.may_be_left() || self.removes_app()
    }

    /// Whether it moves its file or folder itself into the holding area.
    pub(crate) fn moves(&self) -> bool {
        self.may_be_left() || matches!(self, Change::Remove { .. })
    }

    /// The registry key it changes, if it changes one.
    pub(crate) fn key(&self) -> Option<RegKey> {
        match self {
            Change::SetValue { key, .. }
            | Change::DeleteValue { key, .. }
            | Change::DeleteKey { key } => Some(key.clone()),
            Change::HideMenuEntry { hide, .. } => Some(hide.value().0),
            _ => None,
        }
    }

    /// How this change is undone, made on a target that was `old`.
    pub fn undo(&self, old: &State) -> Undo {
        match self {
            Change::Clean { .. }
            | Change::Remove { .. }
            | Change::RemoveEmptyFolder { .. }
            | Change::Truncate { .. } => Undo::UntilPurged,
            Change::RemovePackage { package } => match package.kind {
                PackageKind::Store => match old {
                    State::Package(Some(info)) if info.family.is_some() => match info.back {
                        Back::Here => Undo::WithoutData,
                        Back::Store => Undo::Try,
                        Back::Nowhere => Undo::Never,
                    },
                    _ => Undo::Never,
                },
                PackageKind::Provisioned => Undo::RestorePointOnly(
                    "new accounts no longer get this app, and Windows keeps no copy to put back"
                        .to_owned(),
                ),
                PackageKind::Desktop => Undo::RestorePointOnly(
                    "an uninstalled program comes back with the restore point or its own installer"
                        .to_owned(),
                ),
            },
            Change::DeleteTask { .. } => Undo::WithoutHistory,
            Change::ServiceRun { run: true, .. } => Undo::OnlyItself,
            _ => Undo::Exact,
        }
    }

    /// A short name of the kind, for counts in the log ("3 registry values").
    pub fn category(&self) -> &'static str {
        match self {
            Change::SetValue { .. } | Change::DeleteValue { .. } => "registry values",
            Change::DeleteKey { .. } => "registry keys",
            Change::Clean { .. } | Change::Remove { .. } | Change::RemoveEmptyFolder { .. } => {
                "files and folders"
            }
            Change::Truncate { .. } => "files emptied",
            Change::ServiceStart { .. } | Change::ServiceRun { .. } => "services",
            Change::Task { .. } | Change::DeleteTask { .. } => "scheduled tasks",
            Change::RemovePackage { .. } => "apps",
            Change::HideMenuEntry { .. } => "context menu entries",
        }
    }

    /// What it touches, for overlap checks between changes: keys in their one spelling.
    pub(crate) fn target(&self, hives: &crate::hives::Hives) -> Target {
        // A merged view (refused before it is made) keeps its own name.
        let canon = |key: &RegKey| hives.canon(key).unwrap_or_else(|| key.id());
        match self {
            Change::SetValue { key, name, .. } | Change::DeleteValue { key, name } => {
                Target::Value(canon(key), fold(name))
            }
            Change::HideMenuEntry { hide, .. } => {
                let (key, name, _) = hide.value();
                Target::Value(canon(&key), fold(&name))
            }
            Change::DeleteKey { key } => Target::Key(canon(key)),
            Change::Clean { path, .. }
            | Change::Remove { path, .. }
            | Change::RemoveEmptyFolder { path, .. }
            | Change::Truncate { path, .. } => Target::Path(crate::protect::normal(path)),
            Change::ServiceStart { service, .. } => Target::Other(format!("svc|{}", fold(service))),
            Change::ServiceRun { service, .. } => Target::Other(format!("run|{}", fold(service))),
            Change::Task { task, .. } | Change::DeleteTask { task } => {
                Target::Other(format!("task|{}", fold(task)))
            }
            Change::RemovePackage { package } => {
                Target::Other(format!("pkg|{:?}|{}", package.kind, fold(&package.id)))
            }
        }
    }
}

/// What a change touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A key in its one spelling, and a value's lower-case name.
    Value(String, String),
    Key(String),
    /// A normalised path ([`crate::protect::normal`]).
    Path(String),
    Other(String),
}

/// Where a change stands in the journal's order: (batch, number). A preview's changes are
/// batch 0.
pub(crate) type Pos = (u64, u32);

/// Changes' targets, to find the ones that overlap a target in O(depth) (folders and keys are
/// trees: a change to a folder overlaps one to anything inside it).
#[derive(Debug, Default)]
pub(crate) struct TargetIndex {
    paths: Tree,
    keys: Tree,
    /// The keys of value changes, to find them under a removed key.
    value_keys: Tree,
    values: Tree,
    other: Tree,
}

/// Normal names (paths and key ids, `\`-separated) and the changes on each.
type Tree = BTreeMap<String, BTreeSet<Pos>>;

impl TargetIndex {
    fn entries(t: &Target) -> Vec<(Slot, String)> {
        match t {
            Target::Value(k, n) => vec![
                (Slot::Values, format!("{k}\u{0}{n}")),
                (Slot::ValueKeys, k.clone()),
            ],
            Target::Key(k) => vec![(Slot::Keys, k.clone())],
            Target::Path(p) => vec![(Slot::Paths, p.clone())],
            Target::Other(o) => vec![(Slot::Other, o.clone())],
        }
    }

    fn tree(&mut self, slot: Slot) -> &mut Tree {
        match slot {
            Slot::Paths => &mut self.paths,
            Slot::Keys => &mut self.keys,
            Slot::ValueKeys => &mut self.value_keys,
            Slot::Values => &mut self.values,
            Slot::Other => &mut self.other,
        }
    }

    pub(crate) fn insert(&mut self, t: &Target, pos: Pos) {
        for (slot, name) in Self::entries(t) {
            self.tree(slot).entry(name).or_default().insert(pos);
        }
    }

    pub(crate) fn remove(&mut self, t: &Target, pos: Pos) {
        for (slot, name) in Self::entries(t) {
            let tree = self.tree(slot);
            if let Some(set) = tree.get_mut(&name) {
                set.remove(&pos);
                if set.is_empty() {
                    tree.remove(&name);
                }
            }
        }
    }

    /// The latest change after `after` on `t`, or on a name above it: what an empty folder's
    /// removal can't come after (changes inside it can).
    pub(crate) fn find_up(&self, t: &Target, after: Pos) -> Option<Pos> {
        match t {
            Target::Path(p) => walk(&self.paths, p, after, true, false),
            t => self.find(t, after),
        }
    }

    /// The latest change after `after` whose target overlaps `t`.
    pub(crate) fn find(&self, t: &Target, after: Pos) -> Option<Pos> {
        let hits = match t {
            Target::Value(k, n) => [
                exact(&self.values, &format!("{k}\u{0}{n}"), after),
                // A removal of the value's key, or of a key above it.
                walk(&self.keys, k, after, true, false),
            ],
            Target::Key(k) => [
                walk(&self.keys, k, after, true, true),
                // A value in the key or under it.
                walk(&self.value_keys, k, after, false, true),
            ],
            Target::Path(p) => [walk(&self.paths, p, after, true, true), None],
            Target::Other(o) => [exact(&self.other, o, after), None],
        };
        hits.into_iter().flatten().max()
    }
}

#[derive(Clone, Copy)]
enum Slot {
    Paths,
    Keys,
    ValueKeys,
    Values,
    Other,
}

fn exact(tree: &Tree, name: &str, after: Pos) -> Option<Pos> {
    tree.get(name)
        .and_then(|set| set.last().copied())
        .filter(|p| *p > after)
}

/// A change after `after` on `name` itself, on a name above it (`up`) or below it (`down`).
fn walk(tree: &Tree, name: &str, after: Pos, up: bool, down: bool) -> Option<Pos> {
    let mut best = exact(tree, name, after);
    if up {
        for (i, _) in name.match_indices('\\') {
            best = best.max(exact(tree, &name[..i], after));
        }
    }
    if down {
        let below = format!("{name}\\");
        for (k, set) in tree.range(below.clone()..) {
            if !k.starts_with(&below) {
                break;
            }
            best = best.max(set.last().copied().filter(|p| *p > after));
        }
    }
    best
}

/// The state of a change's target, before or after: what the journal keeps as the old and the
/// new value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "is", rename_all = "snake_case")]
pub enum State {
    /// A registry value; none when missing.
    Value(Option<RegValue>),
    /// A registry key: whether it exists (its contents are in the export file).
    Key(bool),
    /// A file or folder; none when missing.
    Path(Option<PathInfo>),
    /// A service's start type; none when there is no such service.
    Service(Option<StartType>),
    /// Whether a service runs; none when there is no such service.
    Running(Option<bool>),
    /// A scheduled task on or off; none when there is no such task.
    Task(Option<bool>),
    /// A scheduled task with all that is in it; none when there is no such task.
    WholeTask(Option<TaskCopy>),
    /// An installed app; none when not installed.
    Package(Option<PackageInfo>),
}

impl State {
    /// Whether the target is there at all.
    pub fn exists(&self) -> bool {
        match self {
            State::Value(v) => v.is_some(),
            State::Key(b) => *b,
            State::Path(p) => p.is_some(),
            State::Service(s) => s.is_some(),
            State::Running(r) => r.is_some(),
            State::Task(t) => t.is_some(),
            State::WholeTask(t) => t.is_some(),
            State::Package(p) => p.is_some(),
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::Value(None) | State::Key(false) | State::Path(None) => f.write_str("missing"),
            State::Value(Some(v)) => v.fmt(f),
            State::Key(true) => f.write_str("present"),
            State::Path(Some(p)) if p.dir => f.write_str("folder"),
            State::Path(Some(p)) => write!(f, "file, {}", size(p.size)),
            State::Service(None)
            | State::Running(None)
            | State::Task(None)
            | State::WholeTask(None)
            | State::Package(None) => f.write_str("not on this system"),
            State::Service(Some(s)) => s.fmt(f),
            State::Running(Some(true)) => f.write_str("running"),
            State::Running(Some(false)) => f.write_str("stopped"),
            State::WholeTask(Some(_)) => f.write_str("a scheduled task"),
            State::Task(Some(true)) => f.write_str("on"),
            State::Task(Some(false)) => f.write_str("off"),
            State::Package(Some(p)) => f.write_str(&p.name),
        }
    }
}

/// A size as people read it.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// A path as text, only when it is Unicode (every path the journal keeps must be).
pub(crate) fn path_text(p: &Path) -> Option<&str> {
    p.to_str()
}

/// Bytes as lower-case hex in JSON.
mod hex {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push_str(&format!("{b:02x}"));
        }
        s.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() % 2 != 0 {
            return Err(D::Error::custom("hex of odd length"));
        }
        (0..s.len())
            .step_by(2)
            .map(|i| {
                s.get(i..i + 2)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                    .ok_or_else(|| D::Error::custom("not hex"))
            })
            .collect()
    }
}
