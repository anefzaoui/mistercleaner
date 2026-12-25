//! An in-memory Windows for tests: registry, files, services, tasks, apps and restore points,
//! with failures and crashes on demand. Nothing it does reaches the real system.
//!
//! Clones share one state, so a test keeps a handle while the engine owns another, and the state
//! outlives an engine dropped by a simulated crash ([`FakeSystem::crash_after`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::hives::Hives;
use crate::journal::{Synced, synced};
use crate::model::{
    NamedValue, PackageId, PackageInfo, PathInfo, RegKey, RegRoot, RegTree, RegValue, RegView,
    StartType, fold,
};
use crate::progress::{CancelledPoint, NoRestorePoint, RestorePointResult, RunProgress, RunStage};
use crate::protect::{absolute, normal, within};
use crate::system::{
    EntryKind, ErrorKind, FileId, KeyInfo, OnDisk, RestorePoint, SysError, SysResult, System, Taken,
};

/// The SID of the fake's current account: `HKCU` is `HKU\` this.
pub const SID: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";

/// A mutating call, to make it fail or count it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    SetValue,
    DeleteValue,
    DeleteEmptyKey,
    DeleteKey,
    ImportKey,
    FlushKey,
    Move,
    DeleteTree,
    DeleteFolder,
    SetService,
    SetTask,
    RemovePackage,
    RegisterApp,
    RestorePoint,
    Copy,
    Truncate,
    WriteBack,
    SetSecurity,
    /// A file is looked at ([`System::look`]); nothing is changed.
    Look,
}

#[derive(Clone, Debug)]
struct FakeKey {
    /// The key's path in its case.
    path: String,
    values: BTreeMap<String, NamedValue>,
    /// None: it can't be read (an export fails).
    security: Option<String>,
    class: Option<String>,
    volatile: bool,
}

/// The security a file or folder has when the fake makes it: the account and administrators,
/// full control, as in a folder of the account's own.
pub const PLAIN_SDDL: &str = "O:S-1-5-21-1111111111-2222222222-3333333333-1001D:(A;OICI;FA;;;S-1-5-21-1111111111-2222222222-3333333333-1001)(A;OICI;FA;;;S-1-5-32-544)";

/// The security a key gets when the fake makes it: administrators and SYSTEM, full control.
/// (SIDs written out: `S-1-5-32-544` is Administrators, `S-1-5-18` SYSTEM.)
pub const DEFAULT_SDDL: &str =
    "O:S-1-5-32-544G:S-1-5-18D:(A;CI;KA;;;S-1-5-32-544)(A;CI;KA;;;S-1-5-18)";

#[derive(Clone, Debug)]
struct FakeEntry {
    path: PathBuf,
    info: PathInfo,
    /// Its file id; hard links share one.
    id: u128,
    /// A junction or symbolic link (the entry is the link itself).
    reparse: bool,
    /// Its own security descriptor (SDDL); hard links share it, a rename keeps it.
    security: String,
    marks: Marks,
}

/// What a file has besides (hard links share it).
#[derive(Clone, Copy, Debug, Default)]
struct Marks {
    /// The time of any change; 0: the time it was written.
    changed: u64,
    /// Its dates as a program set them (made, written) and the time of any change, until the next one.
    dates: Option<[SystemTime; 3]>,
    read_only: bool,
    cloud: bool,
    /// A program has it open.
    open: bool,
    /// How it starts.
    head: Head,
}

/// How a file starts, on the handle that moves it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Head {
    #[default]
    Plain,
    Database,
    /// Its first bytes can't be read.
    Unreadable,
}

#[derive(Debug)]
struct Failure {
    op: Op,
    /// Calls of `op` that still succeed first.
    after: usize,
    error: SysError,
    /// A key removal removes its first subkey before failing.
    partway: bool,
    /// Panic instead of returning the error (after the partway removal, if any).
    crash: bool,
}

/// Files by path, as they were; none: there was none.
type Were = Vec<(String, Option<FakeEntry>)>;

#[derive(Debug, Default)]
struct FakeState {
    keys: BTreeMap<String, FakeKey>,
    /// The keys as they are on the disk: what a power cut leaves ([`FakeSystem::power_cut`]).
    keys_on_disk: BTreeMap<String, FakeKey>,
    /// What the last step with files was before it, by path, and how often a journal had been put on
    /// the disk by then.
    last_step: Option<(u64, Were)>,
    /// Owners the account may give no key.
    not_given: Vec<String>,
    /// Link keys a test made, as (link, target) ids; Windows' own are in [`links`].
    key_links: Vec<(String, String)>,
    files: BTreeMap<String, FakeEntry>,
    /// Whether a file has ever got a second name: else none has to be looked for.
    linked: bool,
    /// (alias prefix, real prefix, is a link), both normal: a junction (only what is under it
    /// resolves; the junction itself is its own entry) or a short name (the name itself too).
    aliases: Vec<(String, String, bool)>,
    next_id: u128,
    services: BTreeMap<String, StartType>,
    tasks: BTreeMap<String, bool>,
    packages: BTreeMap<String, PackageInfo>,
    /// The Store apps Windows keeps the files of, by family: what is registered again.
    kept_apps: BTreeMap<String, (String, PackageInfo)>,
    /// Looking for an app by its family fails.
    apps_hidden: bool,
    /// Reading an app by its full name fails.
    apps_unreadable: bool,
    /// Windows is at work on every app; none: it doesn't say.
    at_work: Option<bool>,
    /// How often the apps were read for one app, and for several at once.
    app_reads: std::cell::Cell<(usize, usize)>,
    restore_points: Vec<String>,
    /// What became of a restore point cancelled while it was asked for.
    cancelled_point: CancelledPoint,
    /// Folders other accounts could write (normal form): [`System::secure_dir`] refuses them.
    insecure: Vec<String>,
    /// Folders with something in them that another program has open (normal form).
    busy: Vec<String>,
    /// Folders [`System::secure_dir`] holds open (normal form): no one can take them away or
    /// put a junction in their place.
    pinned: Vec<String>,
    /// Folders (normal form) on another volume than their drive letter says, and its serial.
    volumes: Vec<(String, u64)>,
    /// Folders (normal form) on a file system without stable file ids (FAT, exFAT, a share).
    no_ids: Vec<String>,
    /// Paths (normal form) whose real path can't be told.
    unresolved: Vec<String>,
    now_ms: u64,
    /// The account Mister Cleaner runs as, when it isn't [`SID`].
    account: Option<String>,
    /// What [`System::raised`] says.
    raised: bool,
    /// 32-bit Windows: the registry has one view ([`FakeSystem::one_registry_view`]).
    one_view: bool,
    failures: Vec<Failure>,
    /// Panic after this many more mutating calls have taken effect.
    crash_after: Option<usize>,
    /// Every mutating call that took effect, in order.
    log: Vec<Op>,
}

/// What clones share, from one thread to another too: a page's engine works on its own thread.
/// Never borrowed twice at once on one thread, to read either: the second waits forever. (A lock
/// for one at a time, so that this shows in every run and not now and then.)
#[derive(Debug, Default)]
struct Shared<T>(Arc<Mutex<T>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

/// A made-up crash panics on purpose: what it leaves is what the next engine finds.
impl<T> Shared<T> {
    fn borrow(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn borrow_mut(&self) -> MutexGuard<'_, T> {
        self.borrow()
    }
}

/// The fake system. See the module's documentation.
#[derive(Clone, Debug, Default)]
pub struct FakeSystem {
    state: Shared<FakeState>,
    hooks: Arc<Mutex<Vec<Hook>>>,
}

/// Another program's step, run at a set point of the engine's work.
struct Hook {
    op: Op,
    /// Calls of `op` still to pass first.
    after: usize,
    when: When,
    run: Box<dyn FnOnce(&FakeSystem) + Send>,
}

/// When a hook runs, for its call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum When {
    /// Before the call takes effect: between the engine's last check and its call.
    Before,
    /// While it takes effect: between two items of a [`System::delete_tree`], or two keys of a
    /// [`System::reg_delete_key_as`].
    During,
    /// After it took effect.
    After,
}

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Hook({:?}, {}, {:?})", self.op, self.after, self.when)
    }
}

/// A key's id in the fake: its hive's own name (`HKCU` is `HKU\<SID>`) and its lower-case
/// path, every link key on the way followed (as `RegCreateKeyExW` and `RegOpenKeyExW` follow
/// them).
fn key_id(st: &FakeState, key: &RegKey) -> String {
    follow(st, raw_id(st, key))
}

/// A key's id with no link followed.
fn raw_id(st: &FakeState, key: &RegKey) -> String {
    if key.view == RegView::Bits32 && !st.one_view {
        // The 32-bit view as WOW64 redirects it. (The fake has no link keys there.)
        if let Some(id) = Hives::new(SID, control_set(st), true).canon(key) {
            return id;
        }
    }
    let root = match key.root {
        RegRoot::LocalMachine => "hklm".to_owned(),
        RegRoot::Users => "hku".to_owned(),
        RegRoot::CurrentUser => format!("hku\\{}", fold(SID)),
        // The fake's merged views show the machine's keys only.
        RegRoot::ClassesRoot => r"hklm\software\classes".to_owned(),
        RegRoot::CurrentConfig => {
            r"hklm\system\currentcontrolset\hardware profiles\current".to_owned()
        }
    };
    if key.path.is_empty() {
        root
    } else {
        format!("{root}\\{}", fold(&key.path))
    }
}

/// The control set `SYSTEM\Select\Current` names (1 when it can't be read).
fn control_set(st: &FakeState) -> u32 {
    st.keys
        .get(r"hklm\system\select")
        .and_then(|k| k.values.get("current"))
        .and_then(|v| <[u8; 4]>::try_from(v.value.data.as_slice()).ok())
        .map_or(1, u32::from_le_bytes)
}

/// Every link key, as (link, target) ids: Windows' own and the ones a test made.
fn links(st: &FakeState) -> Vec<(String, String)> {
    let sid = fold(SID);
    let set = format!(r"hklm\system\controlset{:03}", control_set(st));
    let mut links = vec![
        (
            format!(r"hku\{sid}\software\classes"),
            format!(r"hku\{sid}_classes"),
        ),
        (r"hklm\system\currentcontrolset".to_owned(), set.clone()),
        (
            format!(r"{set}\hardware profiles\current"),
            format!(r"{set}\hardware profiles\0001"),
        ),
        (
            r"hklm\software\wow6432node\classes".to_owned(),
            r"hklm\software\classes\wow6432node".to_owned(),
        ),
        (r"hku\s-1-5-18".to_owned(), r"hku\.default".to_owned()),
    ];
    for shared in ["appid", "protocols", "typelib"] {
        links.push((
            format!(r"hklm\software\classes\wow6432node\{shared}"),
            format!(r"hklm\software\classes\{shared}"),
        ));
    }
    links.extend(st.key_links.iter().cloned());
    links
}

/// An id with every link key on its way followed.
fn follow(st: &FakeState, mut id: String) -> String {
    let links = links(st);
    for _ in 0..32 {
        let Some((link, target)) = links.iter().find(|(link, _)| key_within(&id, link)) else {
            break;
        };
        id = format!("{target}{}", &id[link.len()..]);
    }
    id
}

/// The key `id` with everything under it. `whole`: a link key inside makes it fail, as an
/// export that opens each subkey with `REG_OPTION_OPEN_LINK` refuses one.
fn export_id(st: &FakeState, id: &str, whole: bool) -> SysResult<Option<RegTree>> {
    fn build(st: &FakeState, id: &str, k: &FakeKey) -> SysResult<RegTree> {
        let prefix = format!("{id}\\");
        let security = k.security.clone().ok_or_else(|| {
            SysError::new(ErrorKind::AccessDenied, "a key's security can't be read").with_code(5)
        })?;
        Ok(RegTree {
            name: k.path.rsplit('\\').next().unwrap_or("").to_owned(),
            values: k.values.values().cloned().collect(),
            subkeys: st
                .keys
                .iter()
                .filter(|(sid, _)| sid.starts_with(&prefix) && !sid[prefix.len()..].contains('\\'))
                .map(|(sid, sk)| build(st, sid, sk))
                .collect::<SysResult<_>>()?,
            security: Some(security),
            class: k.class.clone(),
            volatile: k.volatile,
        })
    }
    let Some(k) = st.keys.get(id) else {
        return Ok(None);
    };
    if whole
        && links(st)
            .iter()
            .any(|(link, _)| link != id && key_within(link, id))
    {
        return Err(
            SysError::new(ErrorKind::AccessDenied, "a link key is inside the key").with_code(5),
        );
    }
    build(st, id, k).map(Some)
}

/// Whether the key `id` is `parent` or under it.
fn key_within(id: &str, parent: &str) -> bool {
    id == parent
        || id
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('\\'))
}

fn not_found(what: &str) -> SysError {
    SysError::new(ErrorKind::NotFound, format!("{what} not found")).with_code(2)
}

impl FakeState {
    /// Keeps what is at these paths, which a step is about to change: a power cut takes it back.
    fn before_step(&mut self, paths: Vec<String>) {
        let were = paths.into_iter().map(|p| {
            let entry = self.files.get(&p).cloned();
            (p, entry)
        });
        self.last_step = Some((synced(Synced::Journal), were.collect()));
    }
}

/// The hive a key's id is in: its root and the first part of its path.
fn hive(id: &str) -> &str {
    let end = id.match_indices('\\').nth(1).map_or(id.len(), |(at, _)| at);
    &id[..end]
}

impl FakeSystem {
    pub fn new() -> FakeSystem {
        let fake = FakeSystem::default();
        // 2026-12-17 00:00 UTC.
        fake.state.borrow_mut().now_ms = 1_797_465_600_000;
        // As on every Windows: the hives, and the control set the system started with.
        for (root, path) in [
            (RegRoot::LocalMachine, "SOFTWARE".to_owned()),
            (RegRoot::LocalMachine, r"SOFTWARE\Classes".to_owned()),
            (RegRoot::LocalMachine, "SYSTEM".to_owned()),
            (RegRoot::Users, ".DEFAULT".to_owned()),
            (RegRoot::Users, format!(r"{SID}\Software")),
            (RegRoot::Users, format!("{SID}_Classes")),
        ] {
            fake.ensure_key(&RegKey::new(root, &path));
        }
        fake.put_value(
            &RegKey::new(RegRoot::LocalMachine, r"SYSTEM\Select"),
            "Current",
            RegValue::dword(1),
        );
        fake
    }

    // ---- Setting the scene ----

    /// Another account starts Mister Cleaner from now on: its registry is `HKU\\<sid>`. (The
    /// scene's own `HKCU` stays [`SID`]'s.)
    pub fn run_as(&self, sid: &str) {
        self.ensure_key(&RegKey::new(RegRoot::Users, &format!(r"{sid}\Software")));
        self.state.borrow_mut().account = Some(sid.to_owned());
    }

    /// Mister Cleaner has more rights than the account's other programs from now on
    /// ([`System::raised`]).
    pub fn raise(&self) {
        self.state.borrow_mut().raised = true;
    }

    /// 32-bit Windows: the registry has one view, a 32-bit view's key is the native one.
    pub fn one_registry_view(&self) {
        self.state.borrow_mut().one_view = true;
    }

    pub fn put_value(&self, key: &RegKey, name: &str, value: RegValue) {
        self.ensure_key(key);
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        if let Some(k) = st.keys.get_mut(&id) {
            // As Windows does: a value written under another case keeps the name it has.
            let entry = k.values.entry(fold(name)).or_insert_with(|| NamedValue {
                name: name.to_owned(),
                value: value.clone(),
            });
            entry.value = value;
        }
    }

    /// Another program removes a key with all that is in it.
    pub fn take_key(&self, key: &RegKey) {
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        st.keys.retain(|k, _| !key_within(k, &id));
    }

    /// Creates a key and the keys above it.
    pub fn ensure_key(&self, key: &RegKey) {
        let mut st = self.state.borrow_mut();
        let mut k = Some(key.clone());
        while let Some(cur) = k {
            if cur.path.is_empty() {
                break;
            }
            let id = key_id(&st, &cur);
            st.keys.entry(id).or_insert_with(|| FakeKey {
                path: cur.path.clone(),
                values: BTreeMap::new(),
                security: Some(DEFAULT_SDDL.to_owned()),
                class: None,
                volatile: false,
            });
            k = cur.parent();
        }
    }

    /// A link key at `link` (`REG_LINK`, as `RegCreateKeyExW` with `REG_OPTION_CREATE_LINK`
    /// makes one): what is under it is `target`'s.
    pub fn link_key(&self, link: &RegKey, target: &RegKey) {
        let mut st = self.state.borrow_mut();
        let (l, t) = (key_id(&st, link), key_id(&st, target));
        st.key_links.push((l, t));
    }

    pub fn set_key_security(&self, key: &RegKey, sddl: &str) {
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        if let Some(k) = st.keys.get_mut(&id) {
            k.security = Some(sddl.to_owned());
        }
    }

    /// From now on the account may give no key this owner (a SID, as Windows refuses the Administrators to
    /// a program that isn't an administrator's).
    pub fn cant_give(&self, owner: &str) {
        self.state.borrow_mut().not_given.push(owner.to_owned());
    }

    /// The key's security descriptor can't be read (its export fails).
    pub fn unreadable_security(&self, key: &RegKey) {
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        if let Some(k) = st.keys.get_mut(&id) {
            k.security = None;
        }
    }

    pub fn set_key_class(&self, key: &RegKey, class: &str) {
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        if let Some(k) = st.keys.get_mut(&id) {
            k.class = Some(class.to_owned());
        }
    }

    pub fn set_key_volatile(&self, key: &RegKey) {
        let mut st = self.state.borrow_mut();
        let id = key_id(&st, key);
        if let Some(k) = st.keys.get_mut(&id) {
            k.volatile = true;
        }
    }

    pub fn put_file(&self, path: &Path, size: u64) {
        self.put_entry(path, false, size);
    }

    pub fn put_dir(&self, path: &Path) {
        self.put_entry(path, true, 0);
    }

    fn put_entry(&self, path: &Path, dir: bool, size: u64) {
        let key = self.key(path);
        let mut st = self.state.borrow_mut();
        // A drive's root folder is always there.
        if key.as_bytes().get(1) == Some(&b':') && !st.files.contains_key(&key[..2]) {
            st.next_id += 1;
            let id = st.next_id;
            let root = FakeEntry {
                path: PathBuf::from(format!("{}\\", key[..2].to_uppercase())),
                info: PathInfo {
                    dir: true,
                    size: 0,
                    modified: 0,
                },
                id,
                reparse: false,
                security: PLAIN_SDDL.to_owned(),
                marks: Marks::default(),
            };
            st.files.insert(key[..2].to_owned(), root);
        }
        let modified = st.now_ms * 10_000;
        st.next_id += 1;
        let id = st.next_id;
        st.files.insert(
            key,
            FakeEntry {
                path: path.to_owned(),
                info: PathInfo {
                    dir,
                    size,
                    modified,
                },
                id,
                reparse: false,
                security: PLAIN_SDDL.to_owned(),
                marks: Marks::default(),
            },
        );
    }

    /// A folder in a file's place with the file's own number, as a file system may give it again.
    pub fn turn_into_folder(&self, path: &Path) {
        let key = self.key(path);
        if let Some(e) = self.state.borrow_mut().files.get_mut(&key) {
            e.info.dir = true;
            e.info.size = 0;
        }
    }

    /// Takes a file or folder (and what is in it) away, as another program would.
    /// Whether it could: not a folder the engine holds open, or one above it.
    pub fn take_away(&self, path: &Path) -> bool {
        let n = self.key(path);
        let mut st = self.state.borrow_mut();
        if st.pinned.iter().any(|p| within(p, &n)) {
            return false;
        }
        st.files.retain(|k, _| !within(k, &n));
        true
    }

    /// A junction at `link` to the folder `target`: the link is an entry of its own (a reparse
    /// point), and every path under it reaches the target's.
    /// Whether it could: not in place of a folder the engine holds open.
    pub fn junction(&self, link: &Path, target: &Path) -> bool {
        let n = self.key(link);
        if self.state.borrow().pinned.iter().any(|p| within(p, &n)) {
            return false;
        }
        self.put_entry(link, true, 0);
        let key = self.key(link);
        let mut st = self.state.borrow_mut();
        if let Some(e) = st.files.get_mut(&key) {
            e.reparse = true;
        }
        st.aliases.push((normal(link), normal(target), true));
        true
    }

    /// A second name for one file (a hard link): same id, same content.
    pub fn hard_link(&self, existing: &Path, new: &Path) {
        let (from, to) = (self.key(existing), self.key(new));
        let mut st = self.state.borrow_mut();
        if let Some(mut e) = st.files.get(&from).cloned() {
            e.path = new.to_owned();
            st.files.insert(to, e);
            st.linked = true;
        }
    }

    /// Changes a file's size and write time (another program wrote it).
    pub fn touch(&self, path: &Path, size: u64) {
        let mut st = self.state.borrow_mut();
        st.now_ms += 1;
        let modified = st.now_ms * 10_000;
        let key = resolve(&st, path);
        if let Some(e) = st.files.get_mut(&key) {
            e.info.size = size;
            e.info.modified = modified;
            e.marks.dates = None;
        }
    }

    /// Something of the file that isn't its content changes (a time, an attribute), as another
    /// program would do it.
    pub fn stir(&self, path: &Path) {
        self.mark(path, |_| {});
    }

    pub fn set_read_only(&self, path: &Path) {
        self.mark(path, |m| m.read_only = true);
    }

    pub fn keep_in_cloud(&self, path: &Path) {
        self.mark(path, |m| m.cloud = true);
    }

    /// Another program gives the file other rights.
    pub fn set_security(&self, path: &Path, sddl: &str) {
        let key = self.key(path);
        let mut st = self.state.borrow_mut();
        let id = st.files.get(&key).map(|e| e.id);
        for e in st.files.values_mut().filter(|e| Some(e.id) == id) {
            e.security = sddl.to_owned();
        }
    }

    /// The file starts like this. What the preview looks at doesn't tell.
    pub fn starts(&self, path: &Path, head: Head) {
        let key = self.key(path);
        if let Some(e) = self.state.borrow_mut().files.get_mut(&key) {
            e.marks.head = head;
        }
    }

    /// The file has these dates: made, written, and changed in any way (the file system's own). A drive
    /// that keeps no such date gives Windows' zero (any time before 1601).
    pub fn dated(&self, path: &Path, dates: [SystemTime; 3]) {
        self.mark(path, |m| m.dates = Some(dates));
    }

    /// Another program opens the file, and keeps it open.
    pub fn open_elsewhere(&self, path: &Path) {
        let key = self.key(path);
        if let Some(e) = self.state.borrow_mut().files.get_mut(&key) {
            e.marks.open = true;
        }
    }

    fn mark(&self, path: &Path, f: impl Fn(&mut Marks)) {
        let key = self.key(path);
        let mut st = self.state.borrow_mut();
        st.now_ms += 1;
        let now = st.now_ms * 10_000;
        let Some(id) = st.files.get(&key).map(|e| e.id) else {
            return;
        };
        for e in st.files.values_mut().filter(|e| e.id == id) {
            e.marks.dates = None;
            f(&mut e.marks);
            e.marks.changed = now;
        }
    }

    /// `alias` is another name of `real` (a short 8.3 name): not a link, the same folder.
    pub fn short_name(&self, alias: &Path, real: &Path) {
        self.state
            .borrow_mut()
            .aliases
            .push((normal(alias), normal(real), false));
    }

    pub fn put_service(&self, name: &str, start: StartType) {
        self.state.borrow_mut().services.insert(fold(name), start);
    }

    pub fn put_task(&self, task: &str, enabled: bool) {
        self.state.borrow_mut().tasks.insert(fold(task), enabled);
    }

    pub fn put_package(&self, id: &PackageId, info: PackageInfo) {
        if let (crate::Back::Here, Some(family)) = (info.back, &info.family) {
            let kept = (package_id(id), info.clone());
            let mut st = self.state.borrow_mut();
            st.kept_apps.insert(fold(family), kept);
        }
        self.state
            .borrow_mut()
            .packages
            .insert(package_id(id), info);
    }

    /// The Store updated an app: the old version is gone, the new one is there.
    pub fn update_app(&self, from: &PackageId, to: &PackageId) {
        let mut st = self.state.borrow_mut();
        if let Some(info) = st.packages.remove(&package_id(from)) {
            st.packages.insert(package_id(to), info);
        }
    }

    /// Something else removed an app.
    pub fn take_package(&self, id: &PackageId) {
        self.state.borrow_mut().packages.remove(&package_id(id));
    }

    /// Whether Windows says that it is at work on the apps; none: it can't say.
    pub fn at_work(&self, says: Option<bool>) {
        self.state.borrow_mut().at_work = says;
    }

    /// How often the apps were read, for one app and for several at once, since the last time this was
    /// asked.
    pub fn app_reads(&self) -> (usize, usize) {
        self.state.borrow().app_reads.take()
    }

    /// Whether looking for an app by its family fails.
    pub fn hide_apps(&self, hidden: bool) {
        self.state.borrow_mut().apps_hidden = hidden;
    }

    /// Whether reading an app by its full name fails.
    pub fn no_app_read(&self, fails: bool) {
        self.state.borrow_mut().apps_unreadable = fails;
    }

    /// Windows keeps an app's files, whether or not it told the account.
    pub fn keep_app(&self, id: &PackageId, info: PackageInfo) {
        let family = fold(info.family.as_deref().unwrap_or_default());
        let kept = (package_id(id), info);
        self.state.borrow_mut().kept_apps.insert(family, kept);
    }

    /// Windows no longer keeps an app's files.
    pub fn forget_app(&self, family: &str) {
        self.state.borrow_mut().kept_apps.remove(&fold(family));
    }

    /// A folder other accounts can write (made by a standard program, or with a loose DACL).
    pub fn make_insecure(&self, path: &Path) {
        self.state.borrow_mut().insecure.push(normal(path));
    }

    /// A virus scanner has something in the folder open, or lets it go again.
    pub fn scan_folder(&self, path: &Path, open: bool) {
        let mut st = self.state.borrow_mut();
        st.busy.retain(|p| *p != normal(path));
        if open {
            st.busy.push(normal(path));
        }
    }

    /// Where a key is for a call of [`System`]: refused when a link key is anywhere on its way,
    /// itself included, as an implementation that opens each part with `REG_OPTION_OPEN_LINK`
    /// and checks it refuses one. (The scene's helpers follow links, as Windows does for other
    /// programs.)
    fn open_key(&self, key: &RegKey) -> SysResult<String> {
        let st = self.state.borrow();
        let id = raw_id(&st, key);
        if links(&st).iter().any(|(link, _)| key_within(&id, link)) {
            return Err(SysError::new(
                ErrorKind::Changed,
                "a link key is on the key's way",
            ));
        }
        Ok(id)
    }

    /// Whether the account may give a key the owner that the key itself has in `tree`.
    fn may_give(&self, tree: &RegTree) -> bool {
        let owner = tree.security.as_deref().and_then(|s| s.strip_prefix("O:"));
        let refused = |sid: &String| {
            let rest = owner.and_then(|o| o.strip_prefix(sid.as_str()));
            rest.is_some_and(|rest| rest.starts_with(['G', 'D']))
        };
        !self.state.borrow().not_given.iter().any(refused)
    }

    /// Runs `f` (another program's step) right before the `n`-th next call of `op` (from 0)
    /// takes effect: between the engine's last check and its call.
    pub fn before_op(&self, op: Op, n: usize, f: impl FnOnce(&FakeSystem) + Send + 'static) {
        self.hooks().push(Hook {
            op,
            after: n,
            when: When::Before,
            run: Box::new(f),
        });
    }

    /// Runs `f` right after the `n`-th next call of `op` (from 0) took effect.
    pub fn after_op(&self, op: Op, n: usize, f: impl FnOnce(&FakeSystem) + Send + 'static) {
        self.hooks().push(Hook {
            op,
            after: n,
            when: When::After,
            run: Box::new(f),
        });
    }

    /// Runs `f` right after the `n`-th item (from 0) of the next tree removal is deleted: another
    /// program's step while the holding area is purged.
    pub fn during_delete(&self, n: usize, f: impl FnOnce(&FakeSystem) + Send + 'static) {
        self.hooks().push(Hook {
            op: Op::DeleteTree,
            after: n,
            when: When::During,
            run: Box::new(f),
        });
    }

    /// Runs `f` right after the `n`-th key (from 0) of the next key removal is gone: another program's
    /// step while a key goes from its subkeys up.
    pub fn during_key_delete(&self, n: usize, f: impl FnOnce(&FakeSystem) + Send + 'static) {
        self.hooks().push(Hook {
            op: Op::DeleteKey,
            after: n,
            when: When::During,
            run: Box::new(f),
        });
    }

    fn hooks(&self) -> MutexGuard<'_, Vec<Hook>> {
        self.hooks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs the hook due at this call of `op`, if any.
    fn hook(&self, op: Op, when: When) {
        let due = {
            let mut hooks = self.hooks();
            let i = hooks.iter().position(|h| h.op == op && h.when == when);
            match i {
                Some(i) if hooks[i].after == 0 => Some(hooks.remove(i)),
                Some(i) => {
                    hooks[i].after -= 1;
                    None
                }
                None => None,
            }
        };
        if let Some(h) = due {
            (h.run)(self);
        }
    }

    /// What is at and under `folder` is on the volume with this serial (by default a path's
    /// volume is its drive letter): a folder mounted from another disk, or the test's
    /// temporary folder placed on the same volume as its `D:` paths.
    pub fn set_volume(&self, folder: &Path, serial: u64) {
        self.state
            .borrow_mut()
            .volumes
            .push((normal(folder), serial));
    }

    /// The volume serial a drive letter stands for.
    pub fn drive(letter: char) -> u64 {
        u64::from(letter.to_ascii_lowercase() as u8)
    }

    /// Where `path` really is can't be told ([`System::canonical_path`] fails).
    pub fn unresolved(&self, path: &Path) {
        self.state.borrow_mut().unresolved.push(normal(path));
    }

    /// What is at and under `folder` has no stable file id ([`System::file_id`] says none).
    pub fn without_ids(&self, folder: &Path) {
        self.state.borrow_mut().no_ids.push(normal(folder));
    }

    /// Moves the clock.
    pub fn advance(&self, by: Duration) {
        self.state.borrow_mut().now_ms += by.as_millis() as u64;
    }

    /// Somebody sets the clock back.
    pub fn set_back(&self, by: Duration) {
        self.state.borrow_mut().now_ms -= by.as_millis() as u64;
    }

    /// The `n`-th next call of `op` (from 0) fails with `error`, and only that one.
    pub fn fail(&self, op: Op, after: usize, error: SysError) {
        self.state.borrow_mut().failures.push(Failure {
            op,
            after,
            error,
            partway: false,
            crash: false,
        });
    }

    /// The next call of `op` panics before taking effect: the process "dies" between a change's
    /// journalled intent and the change.
    pub fn crash_before(&self, op: Op) {
        self.state.borrow_mut().failures.push(Failure {
            op,
            after: 0,
            error: SysError::new(ErrorKind::Other, "crash"),
            partway: false,
            crash: true,
        });
    }

    /// The next key removal removes the key's first subkey, then the process "dies".
    pub fn crash_key_delete_partway(&self) {
        self.state.borrow_mut().failures.push(Failure {
            op: Op::DeleteKey,
            after: 0,
            error: SysError::new(ErrorKind::Other, "crash"),
            partway: true,
            crash: true,
        });
    }

    /// The next key removal removes the key's first subkey, then fails.
    pub fn fail_key_delete_partway(&self) {
        self.state.borrow_mut().failures.push(Failure {
            op: Op::DeleteKey,
            after: 0,
            error: SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5),
            partway: true,
            crash: false,
        });
    }

    /// The next key import writes the key and its first subkey, then fails.
    pub fn fail_import_partway(&self) {
        self.state.borrow_mut().failures.push(Failure {
            op: Op::ImportKey,
            after: 0,
            error: SysError::new(ErrorKind::AccessDenied, "access denied").with_code(5),
            partway: true,
            crash: false,
        });
    }

    /// The next writing back puts a part of the content into the file, then fails: another program
    /// locked the rest of it.
    pub fn fail_write_back_partway(&self) {
        self.state.borrow_mut().failures.push(Failure {
            op: Op::WriteBack,
            after: 0,
            error: SysError::new(ErrorKind::InUse, "a part of it is locked").with_code(33),
            partway: true,
            crash: false,
        });
    }

    /// After `n` more mutating calls take effect, the next one panics after taking effect: the
    /// process "dies" between a change and its journal record.
    pub fn crash_after(&self, n: usize) {
        self.state.borrow_mut().crash_after = Some(n);
    }

    /// Windows wrote its registry to the disk by itself, as it does every few seconds.
    pub fn registry_written(&self) {
        let mut st = self.state.borrow_mut();
        st.keys_on_disk = st.keys.clone();
    }

    /// The power went and came back: the registry is as it was last put on the disk, and the last step
    /// with files is taken back, unless a journal was put on the disk since (which puts the file system's
    /// own log there too, with all that came before).
    pub fn power_cut(&self) {
        let mut st = self.state.borrow_mut();
        st.keys = st.keys_on_disk.clone();
        let Some((flushes, before)) = st.last_step.take() else {
            return;
        };
        if flushes != synced(Synced::Journal) {
            return;
        }
        for (path, entry) in before {
            match entry {
                Some(e) => st.files.insert(path, e),
                None => st.files.remove(&path),
            };
        }
    }

    // ---- Looking ----

    /// A value, links on the way followed (as another program reads it).
    pub fn value(&self, key: &RegKey, name: &str) -> Option<RegValue> {
        let st = self.state.borrow();
        st.keys
            .get(&key_id(&st, key))
            .and_then(|k| k.values.get(&fold(name)))
            .map(|v| v.value.clone())
    }

    pub fn key_exists(&self, key: &RegKey) -> bool {
        let st = self.state.borrow();
        st.keys.contains_key(&key_id(&st, key))
    }

    /// A key with everything under it, links on the way followed.
    pub fn export(&self, key: &RegKey) -> Option<RegTree> {
        let st = self.state.borrow();
        export_id(&st, &key_id(&st, key), false).ok().flatten()
    }

    pub fn file(&self, path: &Path) -> Option<PathInfo> {
        let key = self.key(path);
        self.state.borrow().files.get(&key).map(|e| e.info)
    }

    /// A file or folder's own security descriptor.
    pub fn security(&self, path: &Path) -> Option<String> {
        let key = self.key(path);
        let st = self.state.borrow();
        st.files.get(&key).map(|e| e.security.clone())
    }

    /// Every file and folder path, as given.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.state
            .borrow()
            .files
            .values()
            .map(|e| e.path.clone())
            .collect()
    }

    pub fn service(&self, name: &str) -> Option<StartType> {
        self.state.borrow().services.get(&fold(name)).copied()
    }

    pub fn task(&self, task: &str) -> Option<bool> {
        self.state.borrow().tasks.get(&fold(task)).copied()
    }

    pub fn has_package(&self, id: &PackageId) -> bool {
        self.state.borrow().packages.contains_key(&package_id(id))
    }

    /// What the next restore point cancelled while it is asked for is said to have become
    /// (from the start: not asked for).
    pub fn cancelled_point(&self, point: CancelledPoint) {
        self.state.borrow_mut().cancelled_point = point;
    }

    pub fn restore_points(&self) -> Vec<String> {
        self.state.borrow().restore_points.clone()
    }

    /// Every mutating call that took effect.
    pub fn ops(&self) -> Vec<Op> {
        self.state.borrow().log.clone()
    }

    /// A snapshot of everything, to compare before and after.
    pub fn snapshot(&self) -> String {
        let st = self.state.borrow();
        let mut out = String::new();
        for (id, k) in &st.keys {
            out.push_str(&format!(
                "K {id} {:?} {:?} {}\n",
                k.security, k.class, k.volatile
            ));
            for v in k.values.values() {
                out.push_str(&format!("  V {} {:?}\n", v.name, v.value));
            }
        }
        for (id, e) in &st.files {
            out.push_str(&format!("F {id} {:?} #{} {}\n", e.info, e.id, e.reparse));
        }
        out.push_str(&format!(
            "S {:?}\nT {:?}\nP {:?}\n",
            st.services, st.tasks, st.packages
        ));
        out
    }

    /// The move itself, on what the caller checked.
    fn relocate(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        into: FileId,
    ) -> SysResult<()> {
        verify(self, from, expected, false)?;
        // The destination, as the real system checks it on the handles it opens: no link on
        // its way, and the folder it goes into the one the engine checked.
        let changed = |why: &str| Err(SysError::new(ErrorKind::Changed, why.to_owned()));
        if self.link_on_path(to)?.is_some() {
            return changed("a link is on the destination's way");
        }
        let nearest = to
            .ancestors()
            .skip(1)
            .find_map(|a| self.file_id(a).ok().flatten());
        if !nearest.is_some_and(|n| n.volume == into.volume && n.id == into.id) {
            return changed("the destination's folder isn't the one checked");
        }
        // A rename within one volume only, as the contract says.
        if self.file_id(from)?.is_some_and(|f| f.volume != into.volume) {
            return Err(SysError::new(
                ErrorKind::Unsupported,
                "a move across volumes",
            ));
        }
        {
            let mut st = self.state.borrow_mut();
            let (f, t) = (resolve(&st, from), resolve(&st, to));
            if !st.files.contains_key(&f) {
                return Err(not_found("source"));
            }
            if st.files.contains_key(&t) {
                return Err(
                    SysError::new(ErrorKind::AlreadyExists, "destination exists").with_code(183),
                );
            }
            let moving: Vec<String> = below(&st, &f).cloned().collect();
            let there = moving.iter().map(|k| format!("{t}{}", &k[f.len()..]));
            let both = moving.iter().cloned().chain(there).collect();
            st.before_step(both);
            for k in moving {
                if let Some(mut e) = st.files.remove(&k) {
                    let rest = &k[f.len()..];
                    let dest = format!("{t}{rest}");
                    let shown = format!("{}{rest}", to.to_string_lossy());
                    e.path = PathBuf::from(shown);
                    st.files.insert(dest, e);
                }
            }
        }
        self.did(Op::Move);
        Ok(())
    }

    /// Before a mutating call: an injected failure, if one is due.
    fn check(&self, op: Op) -> Result<(), Failure> {
        self.hook(op, When::Before);
        let mut st = self.state.borrow_mut();
        let idx = st.failures.iter().position(|f| f.op == op);
        if let Some(i) = idx {
            if st.failures[i].after == 0 {
                let f = st.failures.remove(i);
                if f.crash && !f.partway {
                    drop(st);
                    panic!("fake crash before {op:?}");
                }
                return Err(f);
            }
            st.failures[i].after -= 1;
        }
        Ok(())
    }

    /// The hook due after the `i`-th item of a removal, if any.
    fn hook_during(&self, op: Op, i: usize) {
        let due = {
            let mut hooks = self.hooks();
            let at = hooks
                .iter()
                .position(|h| h.op == op && h.when == When::During);
            match at {
                Some(at) if hooks[at].after == i => Some(hooks.remove(at)),
                _ => None,
            }
        };
        if let Some(h) = due {
            (h.run)(self);
        }
    }

    /// After a mutating call took effect: logs it, and "crashes" when told to.
    fn did(&self, op: Op) {
        let crash = {
            let mut st = self.state.borrow_mut();
            st.log.push(op);
            match st.crash_after {
                Some(0) => {
                    st.crash_after = None;
                    true
                }
                Some(n) => {
                    st.crash_after = Some(n - 1);
                    false
                }
                None => false,
            }
        };
        if crash {
            panic!("fake crash after {op:?}");
        }
        self.hook(op, When::After);
    }

    /// The key of a path's entry: Windows' spelling rules (case, `/`, `\\?\`, `..`, trailing dots
    /// and spaces of each part) and the aliases above it.
    fn key(&self, path: &Path) -> String {
        resolve(&self.state.borrow(), path)
    }
}

fn resolve(st: &FakeState, path: &Path) -> String {
    let text = path.to_string_lossy();
    let n = match text.strip_prefix("\\\\?\\") {
        // As Windows: a `\\?\` path is taken as it is written, its parts' trailing dots and
        // spaces included (`\\?\D:\Cache.` is another folder than `D:\Cache`).
        Some(verbatim) if !verbatim.starts_with("UNC\\") => {
            verbatim.trim_end_matches('\\').to_lowercase()
        }
        _ => normal(path)
            .split('\\')
            .map(|part| part.trim_end_matches(['.', ' ']))
            .collect::<Vec<_>>()
            .join("\\"),
    };
    for (alias, real, link) in &st.aliases {
        if within(&n, alias) && !(*link && n == *alias) {
            return format!("{real}{}", &n[alias.len()..]);
        }
    }
    n
}

/// The entry `top` and all below it. (A name can lie between the two in their order: `a-b` comes before
/// `a\c`.)
fn below<'a>(st: &'a FakeState, top: &'a str) -> impl Iterator<Item = &'a String> {
    st.files
        .range(top.to_owned()..)
        .map(|(k, _)| k)
        .take_while(move |k| k.starts_with(top))
        .filter(move |k| within(k, top))
}

/// What the real system checks on the handle it opened: no link on the way, the file the engine
/// checked (by id), and for a file to empty or write back, its only name.
fn verify(fake: &FakeSystem, path: &Path, expected: FileId, single: bool) -> SysResult<()> {
    let changed = |why: &str| SysError::new(ErrorKind::Changed, why.to_owned());
    if fake.link_on_path(path)?.is_some() {
        return Err(changed("a link is on the path"));
    }
    match fake.file_id(path)? {
        None => Err(not_found("path")),
        Some(id) if !id.same(&expected) => Err(changed("another file")),
        Some(id) if single && id.links > 1 => Err(changed("the file has other hard links")),
        Some(_) => Ok(()),
    }
}

fn package_id(id: &PackageId) -> String {
    format!("{:?}|{}", id.kind, fold(&id.id))
}

fn invalid_path(path: &Path) -> Option<SysError> {
    (!absolute(path)).then(|| SysError::new(ErrorKind::Invalid, "not a full path"))
}

impl System for FakeSystem {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.state.borrow().now_ms)
    }

    fn user_sid(&self) -> SysResult<String> {
        let account = self.state.borrow().account.clone();
        Ok(account.unwrap_or_else(|| SID.to_owned()))
    }

    fn two_registry_views(&self) -> SysResult<bool> {
        Ok(!self.state.borrow().one_view)
    }

    fn reg_value(&self, key: &RegKey, name: &str) -> SysResult<Option<RegValue>> {
        let id = self.open_key(key)?;
        let st = self.state.borrow();
        Ok(st
            .keys
            .get(&id)
            .and_then(|k| k.values.get(&fold(name)))
            .map(|v| v.value.clone()))
    }

    fn reg_link_on_path(&self, key: &RegKey) -> SysResult<bool> {
        let st = self.state.borrow();
        let id = raw_id(&st, key);
        Ok(links(&st).iter().any(|(link, _)| key_within(&id, link)))
    }

    fn reg_key(&self, key: &RegKey) -> SysResult<Option<KeyInfo>> {
        let id = self.open_key(key)?;
        let st = self.state.borrow();
        let Some(k) = st.keys.get(&id) else {
            return Ok(None);
        };
        let prefix = format!("{id}\\");
        let subkeys = st
            .keys
            .keys()
            .filter(|id| id.starts_with(&prefix) && !id[prefix.len()..].contains('\\'))
            .count();
        Ok(Some(KeyInfo {
            values: k.values.len(),
            subkeys,
        }))
    }

    fn reg_set_value(&mut self, key: &RegKey, name: &str, value: &RegValue) -> SysResult<()> {
        self.check(Op::SetValue).map_err(|f| f.error)?;
        self.open_key(key)?;
        self.put_value(key, name, value.clone());
        self.did(Op::SetValue);
        Ok(())
    }

    fn reg_delete_value(&mut self, key: &RegKey, name: &str) -> SysResult<()> {
        self.check(Op::DeleteValue).map_err(|f| f.error)?;
        let id = self.open_key(key)?;
        {
            let mut st = self.state.borrow_mut();
            let k = st.keys.get_mut(&id).ok_or_else(|| not_found("key"))?;
            k.values
                .remove(&fold(name))
                .ok_or_else(|| not_found("value"))?;
        }
        self.did(Op::DeleteValue);
        Ok(())
    }

    fn reg_delete_empty_key(&mut self, key: &RegKey) -> SysResult<()> {
        self.check(Op::DeleteEmptyKey).map_err(|f| f.error)?;
        let info = self.reg_key(key)?.ok_or_else(|| not_found("key"))?;
        if info.values > 0 || info.subkeys > 0 {
            return Err(SysError::new(
                ErrorKind::AlreadyExists,
                "the key isn't empty",
            ));
        }
        let id = self.open_key(key)?;
        self.state.borrow_mut().keys.remove(&id);
        self.did(Op::DeleteEmptyKey);
        Ok(())
    }

    fn reg_export_key(&self, key: &RegKey) -> SysResult<Option<RegTree>> {
        let id = self.open_key(key)?;
        export_id(&self.state.borrow(), &id, true)
    }

    fn reg_can_make(&self, _: &RegKey, tree: &RegTree) -> SysResult<bool> {
        fn all(fake: &FakeSystem, tree: &RegTree) -> bool {
            fake.may_give(tree) && tree.subkeys.iter().all(|sub| all(fake, sub))
        }
        Ok(all(self, tree))
    }

    fn reg_delete_key_as(&mut self, key: &RegKey, saved: &RegTree) -> SysResult<()> {
        if let Err(f) = self.check(Op::DeleteKey) {
            if f.partway {
                let mut st = self.state.borrow_mut();
                let prefix = format!("{}\\", key_id(&st, key));
                if let Some(first) = st.keys.keys().find(|id| id.starts_with(&prefix)).cloned() {
                    let sub = format!("{first}\\");
                    st.keys
                        .retain(|id, _| id != &first && !id.starts_with(&sub));
                }
            }
            if f.crash {
                panic!("fake crash partway through a key removal");
            }
            return Err(f.error);
        }
        let id = self.open_key(key)?;
        {
            if !self.state.borrow().keys.contains_key(&id) {
                return Err(not_found("key"));
            }
            let prefix = format!("{id}\\");
            // Of the keys there as it begins, each after what is in it.
            let keys = self.state.borrow().keys.clone();
            let all = keys
                .keys()
                .rev()
                .filter(|k| **k == id || k.starts_with(&prefix));
            for (i, k) in all.enumerate() {
                let mut rest = k[id.len()..].split('\\').filter(|part| !part.is_empty());
                let copy = rest.try_fold(saved, |tree, name| tree.subkey(name));
                {
                    let mut st = self.state.borrow_mut();
                    let inside = format!("{k}\\");
                    let Some(now) = st.keys.get(k) else { continue };
                    let values: Vec<NamedValue> = now.values.values().cloned().collect();
                    if copy.is_none_or(|c| !c.same_values(&values))
                        || st.keys.keys().any(|k| k.starts_with(&inside))
                    {
                        return Err(SysError::new(
                            match i {
                                0 => ErrorKind::Changed,
                                _ => ErrorKind::Other,
                            },
                            "another program wrote into the key as it was removed",
                        ));
                    }
                    st.keys.remove(k);
                }
                self.hook_during(Op::DeleteKey, i);
            }
            let mut st = self.state.borrow_mut();
            // A link key inside goes as a link: what it leads to stays.
            st.key_links.retain(|(link, _)| !key_within(link, &id));
        }
        self.did(Op::DeleteKey);
        Ok(())
    }

    fn reg_import_key(&mut self, key: &RegKey, tree: &RegTree, new: bool) -> SysResult<()> {
        if let Err(f) = self.check(Op::ImportKey) {
            if f.partway {
                self.ensure_key(key);
                if let Some(sub) = tree.subkeys.first() {
                    self.ensure_key(&key.child(&sub.name));
                }
            }
            return Err(f.error);
        }
        if new && self.key_exists(key) {
            return Err(SysError::new(ErrorKind::AlreadyExists, "the key is there"));
        }
        /// Each key opened (or made) as the contract says: a link key on its way is refused.
        fn put(fake: &FakeSystem, key: &RegKey, tree: &RegTree) -> SysResult<()> {
            let id = fake.open_key(key)?;
            if !fake.may_give(tree) {
                let why = "this program doesn't have the right to restore";
                return Err(SysError::new(ErrorKind::AccessDenied, why).with_code(5));
            }
            fake.ensure_key(key);
            if let Some(sddl) = &tree.security {
                fake.set_key_security(key, sddl);
            }
            if let Some(k) = fake.state.borrow_mut().keys.get_mut(&id) {
                k.class = tree.class.clone();
                k.volatile = tree.volatile;
            }
            for v in &tree.values {
                fake.put_value(key, &v.name, v.value.clone());
            }
            for sub in &tree.subkeys {
                put(fake, &key.child(&sub.name), sub)?;
            }
            Ok(())
        }
        put(self, key, tree)?;
        self.did(Op::ImportKey);
        Ok(())
    }

    fn reg_flush(&mut self, key: &RegKey) -> SysResult<()> {
        self.check(Op::FlushKey).map_err(|f| f.error)?;
        let id = self.open_key(key)?;
        {
            // The key's own hive, no other.
            let mut st = self.state.borrow_mut();
            let here = hive(&id);
            st.keys_on_disk.retain(|k, _| hive(k) != here);
            let now = st.keys.iter().filter(|(k, _)| hive(k) == here);
            let now: Vec<_> = now.map(|(k, v)| (k.clone(), v.clone())).collect();
            st.keys_on_disk.extend(now);
        }
        self.did(Op::FlushKey);
        Ok(())
    }

    fn raised(&self) -> SysResult<bool> {
        Ok(self.state.borrow().raised)
    }

    fn own_dir(&mut self, path: &Path) -> SysResult<()> {
        // What is refused is the same here: a link on the way, other accounts that can write it.
        self.secure_dir(path)
    }

    fn secure_dir(&mut self, path: &Path) -> SysResult<()> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        // No link on its way, as a walk that opens each folder without following one sees.
        if self.link_on_path(path)?.is_some() {
            return Err(SysError::new(
                ErrorKind::AccessDenied,
                "a link is on the folder's way",
            ));
        }
        // The folder and every one above it.
        let n = normal(path);
        if self.state.borrow().busy.contains(&n) {
            return Err(SysError::new(ErrorKind::InUse, "open in another program").with_code(32));
        }
        if self.state.borrow().insecure.iter().any(|i| within(&n, i)) {
            return Err(SysError::new(
                ErrorKind::AccessDenied,
                "other accounts can write this folder",
            )
            .with_code(5));
        }
        // Held open, with the folders above it.
        let mut st = self.state.borrow_mut();
        for a in path.ancestors() {
            let a = normal(a);
            if !st.pinned.contains(&a) {
                st.pinned.push(a);
            }
        }
        Ok(())
    }

    fn path_info(&self, path: &Path) -> SysResult<Option<PathInfo>> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        Ok(self.file(path))
    }

    fn folder_is_empty(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        verify(self, path, expected, false)?;
        let n = self.key(path);
        let st = self.state.borrow();
        match st.files.get(&n) {
            None => Err(not_found("folder")),
            Some(e) if !e.info.dir => Err(SysError::new(ErrorKind::Invalid, "not a folder")),
            Some(_) => Ok(!below(&st, &n).any(|k| k != &n)),
        }
    }

    fn canonical_path(&self, path: &Path) -> SysResult<PathBuf> {
        if self.state.borrow().unresolved.contains(&normal(path)) {
            return Err(SysError::new(ErrorKind::AccessDenied, "no real path"));
        }
        let mut real = self.key(path);
        // A link at the path itself is followed too, unlike everywhere else.
        while let Some(target) = {
            let st = self.state.borrow();
            let at = st.aliases.iter().find(|(a, _, link)| *link && *a == real);
            at.map(|(_, target, _)| resolve(&st, Path::new(target)))
        } {
            real = target;
        }
        if self.state.borrow().files.contains_key(&real) || real != normal(path) {
            Ok(PathBuf::from(real))
        } else {
            Err(not_found("path"))
        }
    }

    fn file_id(&self, path: &Path) -> SysResult<Option<FileId>> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        let key = self.key(path);
        let st = self.state.borrow();
        if st.no_ids.iter().any(|f| within(&key, f)) {
            return Ok(None);
        }
        let volume = st
            .volumes
            .iter()
            .filter(|(f, _)| within(&key, f))
            .max_by_key(|(f, _)| f.len())
            .map_or(u64::from(key.as_bytes()[0]), |(_, serial)| *serial);
        Ok(st.files.get(&key).map(|e| FileId {
            volume,
            id: e.id,
            links: match st.linked {
                true => st.files.values().filter(|o| o.id == e.id).count() as u32,
                false => 1,
            },
        }))
    }

    fn file_security(&self, path: &Path, expected: FileId) -> SysResult<String> {
        verify(self, path, expected, false)?;
        self.security(path).ok_or_else(|| not_found("path"))
    }

    fn set_file_security(&mut self, path: &Path, expected: FileId, sddl: &str) -> SysResult<()> {
        self.check(Op::SetSecurity).map_err(|f| f.error)?;
        verify(self, path, expected, false)?;
        {
            let mut st = self.state.borrow_mut();
            if st.linked {
                // Hard links share it: it is the file's.
                for e in st.files.values_mut().filter(|e| e.id == expected.id) {
                    e.security = sddl.to_owned();
                }
            } else {
                let key = resolve(&st, path);
                if let Some(e) = st.files.get_mut(&key) {
                    e.security = sddl.to_owned();
                }
            }
        }
        self.did(Op::SetSecurity);
        Ok(())
    }

    fn link_on_path(&self, path: &Path) -> SysResult<Option<PathBuf>> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        let n = normal(path);
        let parts: Vec<&str> = n.split('\\').collect();
        for end in 1..=parts.len() {
            let prefix = PathBuf::from(parts[..end].join("\\") + if end == 1 { "\\" } else { "" });
            let key = self.key(&prefix);
            if self
                .state
                .borrow()
                .files
                .get(&key)
                .is_some_and(|e| e.reparse)
            {
                return Ok(Some(prefix));
            }
        }
        Ok(None)
    }

    fn copy_file(&mut self, from: &Path, to: &Path, expected: FileId) -> SysResult<()> {
        self.check(Op::Copy).map_err(|f| f.error)?;
        verify(self, from, expected, false)?;
        let (f, t) = (self.key(from), self.key(to));
        {
            let mut st = self.state.borrow_mut();
            let e = st
                .files
                .get(&f)
                .cloned()
                .ok_or_else(|| not_found("source"))?;
            if st.files.contains_key(&t) {
                return Err(SysError::new(
                    ErrorKind::AlreadyExists,
                    "destination exists",
                ));
            }
            st.next_id += 1;
            let id = st.next_id;
            st.files.insert(
                t,
                FakeEntry {
                    path: to.to_owned(),
                    info: e.info,
                    id,
                    reparse: false,
                    // A new file in the holding area: its folder's security.
                    security: crate::system::HELD_SECURITY.to_owned(),
                    marks: Marks::default(),
                },
            );
        }
        self.did(Op::Copy);
        Ok(())
    }

    fn truncate_file(&mut self, path: &Path, expected: FileId, copied: &PathInfo) -> SysResult<()> {
        self.check(Op::Truncate).map_err(|f| f.error)?;
        verify(self, path, expected, true)?;
        if self.path_info(path)?.as_ref() != Some(copied) {
            return Err(SysError::new(ErrorKind::Changed, "written since its copy"));
        }
        let key = self.key(path);
        {
            let mut st = self.state.borrow_mut();
            st.now_ms += 1;
            let modified = st.now_ms * 10_000;
            let id = st
                .files
                .get(&key)
                .map(|e| e.id)
                .ok_or_else(|| not_found("file"))?;
            let names = st.files.iter().filter(|(_, e)| e.id == id);
            let names = names.map(|(path, _)| path.clone()).collect();
            st.before_step(names);
            // Every hard link of the file sees it.
            for e in st.files.values_mut().filter(|e| e.id == id) {
                e.info.size = 0;
                e.info.modified = modified;
            }
        }
        self.did(Op::Truncate);
        Ok(())
    }

    fn write_back(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        empty: bool,
    ) -> SysResult<()> {
        if let Err(f) = self.check(Op::WriteBack) {
            if f.partway {
                self.touch(to, 1);
            }
            return Err(f.error);
        }
        verify(self, to, expected, true)?;
        if empty && self.path_info(to)?.is_none_or(|i| i.size != 0) {
            return Err(SysError::new(ErrorKind::Changed, "written since"));
        }
        let (f, t) = (self.key(from), self.key(to));
        {
            let mut st = self.state.borrow_mut();
            let copy = st
                .files
                .get(&f)
                .map(|e| e.info)
                .ok_or_else(|| not_found("copy"))?;
            let id = st
                .files
                .get(&t)
                .map(|e| e.id)
                .ok_or_else(|| not_found("file"))?;
            for e in st.files.values_mut().filter(|e| e.id == id) {
                e.info.size = copy.size;
                e.info.modified = copy.modified;
            }
        }
        self.did(Op::WriteBack);
        Ok(())
    }

    fn move_path(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        into: FileId,
    ) -> SysResult<()> {
        if let Some(e) = invalid_path(from).or_else(|| invalid_path(to)) {
            return Err(e);
        }
        self.check(Op::Move).map_err(|f| f.error)?;
        self.relocate(from, to, expected, into)
    }

    fn look(&self, path: &Path) -> SysResult<Option<OnDisk>> {
        let Some(id) = self.file_id(path)? else {
            return match self.path_info(path)? {
                Some(_) => Err(SysError::new(ErrorKind::Changed, "no stable identity")),
                None => Ok(None),
            };
        };
        let key = self.key(path);
        let seen = self.state.borrow().files.get(&key).map(|e| {
            let at = |ticks: u64| UNIX_EPOCH + Duration::from_nanos(ticks * 100);
            let written = at(e.info.modified);
            let changed = at(e.marks.changed.max(e.info.modified));
            let dates = e.marks.dates.unwrap_or([written, written, changed]);
            let [created, modified, changed] = dates.map(crate::engine::file_time);
            OnDisk {
                id,
                kind: match (e.reparse, e.info.dir) {
                    (true, _) => EntryKind::Link,
                    (_, true) => EntryKind::Folder,
                    _ => EntryKind::File,
                },
                size: e.info.size,
                created,
                modified,
                changed,
                read_only: e.marks.read_only,
                cloud: e.marks.cloud,
            }
        });
        // Only looked at: no step that a crash could fall behind.
        self.hook(Op::Look, When::After);
        Ok(seen)
    }

    fn take_file(
        &mut self,
        from: &Path,
        to: &Path,
        seen: &OnDisk,
        security: Option<&str>,
        into: FileId,
        lock: Option<&str>,
        database: bool,
    ) -> SysResult<Taken> {
        if let Some(e) = invalid_path(from).or_else(|| invalid_path(to)) {
            return Err(e);
        }
        self.check(Op::Move).map_err(|f| f.error)?;
        if seen.kind != EntryKind::File || seen.read_only || seen.cloud {
            return Err(SysError::new(ErrorKind::Changed, "not a file to clean"));
        }
        verify(self, from, seen.id, false)?;
        let key = self.key(from);
        if self
            .state
            .borrow()
            .files
            .get(&key)
            .is_some_and(|e| e.marks.open)
        {
            return Err(SysError::new(ErrorKind::InUse, "open in another program").with_code(32));
        }
        let changed = |why: &str| Err(SysError::new(ErrorKind::Changed, why.to_owned()));
        if self.look(from)? != Some(*seen) {
            return changed("it changed since the preview");
        }
        if security.is_some() && self.security(from).as_deref() != security {
            return changed("its rights changed");
        }
        let head = self.state.borrow().files.get(&key).map(|e| e.marks.head);
        match head {
            Some(Head::Database) if !database => return changed("it starts like a database"),
            Some(Head::Unreadable) if !database => {
                let why = "its first bytes couldn't be read";
                return Err(SysError::new(ErrorKind::Other, why));
            }
            _ => {}
        }
        let back = from
            .parent()
            .map(|p| self.file_id(p))
            .transpose()?
            .flatten();
        self.relocate(from, to, seen.id, into)?;
        let Some(lock) = lock else {
            return Ok(Taken::Held);
        };
        if let Err(e) = self.set_file_security(to, seen.id, lock) {
            let back = back.ok_or_else(|| not_found("its folder"))?;
            return match self.move_path(to, from, seen.id, back) {
                Ok(()) => Err(e),
                Err(_) => Ok(Taken::Unlocked),
            };
        }
        if let (Some(id), Some(own)) = (self.file_id(to)?, security)
            && id.links > 1
        {
            self.set_file_security(to, id, own)?;
        }
        Ok(Taken::Held)
    }
    fn delete_empty_folder(&mut self, path: &Path, expected: FileId) -> SysResult<()> {
        self.check(Op::DeleteFolder).map_err(|f| f.error)?;
        if !self.folder_is_empty(path, expected)? {
            return Err(SysError::new(ErrorKind::AlreadyExists, "not empty").with_code(145));
        }
        let key = self.key(path);
        {
            let mut st = self.state.borrow_mut();
            st.before_step(vec![key.clone()]);
            st.files.remove(&key);
        }
        self.did(Op::DeleteFolder);
        Ok(())
    }

    fn has_held_security(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        Ok(self.file_security(path, expected)? == crate::system::HELD_SECURITY)
    }

    fn delete_tree(&mut self, path: &Path, expected: FileId) -> SysResult<u64> {
        if let Some(e) = invalid_path(path) {
            return Err(e);
        }
        self.check(Op::DeleteTree).map_err(|f| f.error)?;
        // The top, on its handle: the item held, by no link.
        verify(self, path, expected, false)?;
        let top = self.key(path);
        {
            let mut st = self.state.borrow_mut();
            let all = below(&st, &top).cloned();
            let all = all.collect();
            st.before_step(all);
        }
        let mut freed = 0;
        // Then item by item, deepest first, each opened relative to its folder: what is
        // inside the top's folder now (a junction swapped in is an item of its own, deleted as
        // itself), never a path looked up again from the top.
        for i in 0.. {
            let next = {
                let st = self.state.borrow();
                below(&st, &top)
                    .max_by_key(|k| k.matches('\\').count())
                    .cloned()
            };
            let Some(next) = next else { break };
            {
                let mut st = self.state.borrow_mut();
                // A file's room is free once its last name goes.
                if let Some(gone) = st.files.remove(&next)
                    && !gone.info.dir
                    && !gone.reparse
                    && !(st.linked && st.files.values().any(|e| e.id == gone.id))
                {
                    freed += gone.info.size;
                }
            }
            self.hook_during(Op::DeleteTree, i);
        }
        self.did(Op::DeleteTree);
        Ok(freed)
    }

    fn service_start(&self, service: &str) -> SysResult<Option<StartType>> {
        Ok(self.service(service))
    }

    fn set_service_start(&mut self, service: &str, start: StartType) -> SysResult<()> {
        self.check(Op::SetService).map_err(|f| f.error)?;
        {
            let mut st = self.state.borrow_mut();
            let s = st
                .services
                .get_mut(&fold(service))
                .ok_or_else(|| not_found("service"))?;
            *s = start;
        }
        self.did(Op::SetService);
        Ok(())
    }

    fn task_enabled(&self, task: &str) -> SysResult<Option<bool>> {
        Ok(self.task(task))
    }

    fn set_task_enabled(&mut self, task: &str, enabled: bool) -> SysResult<()> {
        self.check(Op::SetTask).map_err(|f| f.error)?;
        {
            let mut st = self.state.borrow_mut();
            let t = st
                .tasks
                .get_mut(&fold(task))
                .ok_or_else(|| not_found("task"))?;
            *t = enabled;
        }
        self.did(Op::SetTask);
        Ok(())
    }

    fn package(&self, package: &PackageId) -> SysResult<Option<PackageInfo>> {
        let st = self.state.borrow();
        let (one, all) = st.app_reads.get();
        st.app_reads.set((one + 1, all));
        if st.apps_unreadable {
            return Err(SysError::new(ErrorKind::Other, "no answer"));
        }
        Ok(st.packages.get(&package_id(package)).cloned())
    }

    fn packages(&self, packages: &[PackageId]) -> Vec<SysResult<Option<PackageInfo>>> {
        let st = self.state.borrow();
        let (one, all) = st.app_reads.get();
        st.app_reads.set((one, all + 1));
        let of = |p| match st.apps_unreadable {
            true => Err(SysError::new(ErrorKind::Other, "no answer")),
            false => Ok(st.packages.get(&package_id(p)).cloned()),
        };
        packages.iter().map(of).collect()
    }

    fn remove_package(&mut self, package: &PackageId) -> SysResult<()> {
        self.check(Op::RemovePackage).map_err(|f| f.error)?;
        // As the contract says: a desktop program by its computer's entry only.
        if package.kind == crate::model::PackageKind::Desktop && package.desktop_app().is_none() {
            return Err(SysError::new(
                ErrorKind::Unsupported,
                "not an entry of the computer's Uninstall key",
            ));
        }
        self.state
            .borrow_mut()
            .packages
            .remove(&package_id(package))
            .ok_or_else(|| not_found("package"))?;
        self.did(Op::RemovePackage);
        Ok(())
    }

    fn has_app(&self, family: &str) -> SysResult<bool> {
        let st = self.state.borrow();
        if st.apps_hidden {
            return Err(SysError::new(ErrorKind::Other, "no list"));
        }
        let same = |p: &PackageInfo| p.family.as_deref().is_some_and(|f| fold(f) == fold(family));
        Ok(st.packages.values().any(same))
    }

    fn app_at_work(&self, _package: &PackageId) -> SysResult<bool> {
        let says = self.state.borrow().at_work;
        says.ok_or_else(|| SysError::new(ErrorKind::Unsupported, "Windows doesn't say"))
    }

    fn app_kept(&self, family: &str) -> SysResult<bool> {
        Ok(self.state.borrow().kept_apps.contains_key(&fold(family)))
    }

    fn register_app(&mut self, family: &str) -> SysResult<()> {
        self.check(Op::RegisterApp).map_err(|f| f.error)?;
        {
            let mut st = self.state.borrow_mut();
            let kept = st.kept_apps.get(&fold(family)).cloned();
            let (id, info) = kept.ok_or_else(|| not_found("app"))?;
            st.packages.insert(id, info);
        }
        self.did(Op::RegisterApp);
        Ok(())
    }

    fn create_restore_point(
        &mut self,
        description: &str,
        progress: &RunProgress,
    ) -> RestorePointResult {
        progress.at(RunStage::Asking);
        self.check(Op::RestorePoint).map_err(|f| f.error)?;
        if progress.is_cancelled() {
            return Err(NoRestorePoint::Cancelled(
                self.state.borrow().cancelled_point,
            ));
        }
        let sequence = {
            let mut st = self.state.borrow_mut();
            st.restore_points.push(description.to_owned());
            st.restore_points.len() as u64
        };
        self.did(Op::RestorePoint);
        Ok(RestorePoint { sequence })
    }
}
