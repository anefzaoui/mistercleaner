//! The Windows tab's items that need more than files and registry keys: what Analyze reads of each,
//! and, in words, the act that would clean it. **None of these acts is written.** The reading changes
//! nothing, asks for no administrator and never becomes a [`crate::Target`], so no clean can reach
//! one of these items. The day an act is written, its item gets its word in [`crate::page::OWN_CODE`].
//!
//! Two items of the tab have no step either, and stay as not built: Custom Files and Folders (there is
//! no list of the person's to read yet) and Wipe Free Space (it cleans nothing that can be shown, fills
//! the whole drive, and has no way back: that is Drive Wiper's job).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::analyze::{Kind, Progress, fold_path, kind_of, under};
use crate::env::Env;
use crate::registry::{RegKey, RegistryView, ValueText};

/// An item that is read here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    NetworkPasswords,
    RecycleBin,
    Clipboard,
    DiskCheckFiles,
    DnsCache,
    TrayNotifications,
    EnvironmentPath,
    OldWindows,
}

/// How the person gets back what an act takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayBack {
    /// It comes back by itself.
    ByItself,
    /// Through the change engine's undo.
    Undo,
    /// Not at all: the question before the act has to say so.
    None,
}

/// The act that would clean an item: not written yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Act {
    /// What it would do.
    pub does: &'static str,
    pub way_back: WayBack,
    /// Whether it needs an administrator's rights.
    pub admin: bool,
}

impl Step {
    pub const ALL: [Step; 8] = [
        Step::NetworkPasswords,
        Step::RecycleBin,
        Step::Clipboard,
        Step::DiskCheckFiles,
        Step::DnsCache,
        Step::TrayNotifications,
        Step::EnvironmentPath,
        Step::OldWindows,
    ];

    /// The page item it belongs to ([`crate::page::PageItem::id`]).
    pub fn item(self) -> &'static str {
        match self {
            Step::NetworkPasswords => "mcl/explorer/network-passwords",
            Step::RecycleBin => "mcl/system/empty-recycle-bin",
            Step::Clipboard => "mcl/system/clipboard",
            Step::DiskCheckFiles => "mcl/system/chkdsk-file-fragments",
            Step::DnsCache => "mcl/system/dns-cache",
            Step::TrayNotifications => "mcl/advanced/tray-notifications-cache",
            Step::EnvironmentPath => "mcl/advanced/environment-path",
            Step::OldWindows => "mcl/advanced/old-windows-installation",
        }
    }

    pub fn of(item: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|s| s.item() == item)
    }

    /// None: it is shown and left alone, as what it takes can be a person's own files.
    pub fn act(self) -> Option<Act> {
        let (does, way_back, admin) = match self {
            // Windows never gives such a password back, so nothing can be kept for an undo.
            Step::NetworkPasswords => (
                "CredDeleteW for each password and certificate for other PCs and shared folders; \
                 never a program's own (a generic credential)",
                WayBack::None,
                false,
            ),
            Step::RecycleBin => (
                "SHEmptyRecycleBinW for all drives, without Windows' own question, after ours",
                WayBack::None,
                false,
            ),
            Step::Clipboard => (
                "OpenClipboard and EmptyClipboard; the clipboard history of Windows 10 and later stays",
                WayBack::None,
                false,
            ),
            // A `FILEnnnn.CHK` can be a whole document that lost its name, and nothing here can tell.
            // Whether to offer it all the same is an open question (#19).
            Step::DiskCheckFiles => return None,
            Step::DnsCache => (
                "the job of ipconfig /flushdns, without a window",
                WayBack::ByItself,
                false,
            ),
            // Explorer writes both lists again when it ends: deleted under it, they come back.
            Step::TrayNotifications => (
                "ends Explorer after a question, deletes the two values, starts Explorer again",
                WayBack::Undo,
                false,
            ),
            Step::EnvironmentPath => (
                "writes each list back without the missing folders, all else as it was, and tells \
                 the open programs (WM_SETTINGCHANGE)",
                WayBack::Undo,
                true,
            ),
            // Its files belong to Windows' installer; Windows' own clean-up knows how to end it.
            Step::OldWindows => (
                "Disk Cleanup's own handler for previous Windows installations, for Windows.old only",
                WayBack::None,
                true,
            ),
        };
        Some(Act {
            does,
            way_back,
            admin,
        })
    }
}

/// What Analyze found for an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Found {
        files: u64,
        bytes: u64,
        /// Registry values, folders of a list, saved passwords.
        entries: u64,
        /// There is more than was counted: a limit was reached, or not all could be read.
        more: bool,
    },
    /// Something is there that can't be counted.
    There,
    /// It couldn't be read.
    Unknown,
}

impl Reading {
    pub const NOTHING: Reading = Reading::entries(0);

    const fn entries(entries: u64) -> Reading {
        Reading::Found {
            files: 0,
            bytes: 0,
            entries,
            more: false,
        }
    }
}

/// What has to be asked of Windows itself: read only. `None`: it couldn't be told.
pub trait SystemView {
    /// The items in the Recycle Bins of all drives, and their bytes.
    fn recycle_bin(&self) -> Option<(u64, u64)>;
    /// Whether the clipboard holds something. What it is, is never read.
    fn clipboard(&self) -> Option<bool>;
    /// Whether Windows keeps a DNS cache now (its service runs).
    fn dns_cache(&self) -> Option<bool>;
    /// How many passwords and certificates are saved for other PCs and shared folders.
    fn network_passwords(&self) -> Option<u64>;
}

/// A made-up system, for tests and test profiles; empty, it can tell nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MadeUpSystem {
    pub recycle_bin: Option<(u64, u64)>,
    pub clipboard: Option<bool>,
    pub dns_cache: Option<bool>,
    pub network_passwords: Option<u64>,
}

impl MadeUpSystem {
    /// From lines `recycle-bin = 12 3456` (items, bytes), `clipboard = yes`, `dns-cache = no`,
    /// `network-passwords = 2`. Anything else is skipped.
    pub fn parse(text: &str) -> MadeUpSystem {
        let mut out = MadeUpSystem::default();
        let yes = |v: &str| match v {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let value = value.trim();
            match name.trim() {
                "recycle-bin" => {
                    out.recycle_bin = value
                        .split_once(' ')
                        .and_then(|(n, b)| Some((n.parse().ok()?, b.trim().parse().ok()?)));
                }
                "clipboard" => out.clipboard = yes(value),
                "dns-cache" => out.dns_cache = yes(value),
                "network-passwords" => out.network_passwords = value.parse().ok(),
                _ => {}
            }
        }
        out
    }
}

impl SystemView for MadeUpSystem {
    fn recycle_bin(&self) -> Option<(u64, u64)> {
        self.recycle_bin
    }
    fn clipboard(&self) -> Option<bool> {
        self.clipboard
    }
    fn dns_cache(&self) -> Option<bool> {
        self.dns_cache
    }
    fn network_passwords(&self) -> Option<u64> {
        self.network_passwords
    }
}

/// Reads what the item of `step` would clean. Changes nothing.
pub fn read(
    step: Step,
    env: &Env,
    registry: &dyn RegistryView,
    system: &dyn SystemView,
    progress: &Progress,
) -> Reading {
    let there = |is: Option<bool>| match is {
        Some(true) => Reading::There,
        Some(false) => Reading::NOTHING,
        None => Reading::Unknown,
    };
    match step {
        Step::RecycleBin => system
            .recycle_bin()
            .map_or(Reading::Unknown, |(files, bytes)| Reading::Found {
                files,
                bytes,
                entries: 0,
                more: false,
            }),
        Step::Clipboard => there(system.clipboard()),
        Step::DiskCheckFiles => disk_check_files(env, progress, SHORT_WALK),
        Step::DnsCache => there(system.dns_cache()),
        Step::NetworkPasswords => system
            .network_passwords()
            .map_or(Reading::Unknown, Reading::entries),
        Step::TrayNotifications => {
            let key = RegKey::parse(TRAY).expect("a key");
            let there = TRAY_VALUES
                .iter()
                .filter(|v| registry.value_exists(&key, v));
            Reading::entries(there.count() as u64)
        }
        Step::EnvironmentPath => environment_path(env, registry),
        Step::OldWindows => old_windows(env, progress, SHORT_WALK),
    }
}

/// Where Windows 7 to 10 keep which icons show beside the clock (support.microsoft.com, KB 945011).
/// Windows 11 keeps the person's choices in another place, which Microsoft doesn't describe: that
/// one isn't touched.
const TRAY: &str =
    r"HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\TrayNotify";
const TRAY_VALUES: [&str; 2] = ["IconStreams", "PastIconsStream"];

/// The account's list and the one of all accounts (learn.microsoft.com, "Environment Variables").
const PATHS: [&str; 2] = [
    r"HKCU\Environment",
    r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
];

fn environment_path(env: &Env, registry: &dyn RegistryView) -> Reading {
    let mut gone = 0;
    let mut more = false;
    for key in PATHS {
        let key = RegKey::parse(key).expect("a key");
        if !registry.value_exists(&key, "Path") {
            continue;
        }
        match registry.value_text(&key, "Path") {
            ValueText::Text(text) => gone += without_missing(&text, env).gone.len() as u64,
            ValueText::NoText | ValueText::Unreadable => more = true,
        }
    }
    match (gone, more) {
        (0, true) => Reading::Unknown,
        _ => Reading::Found {
            files: 0,
            bytes: 0,
            entries: gone,
            more,
        },
    }
}

/// A `Path` list without the folders that surely aren't there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathList {
    /// What stays, each part spelled as it was, in its order.
    pub text: String,
    /// The parts left out, as they were spelled.
    pub gone: Vec<String>,
}

/// `text` without the parts that name a missing folder on Windows' own drive, outside the Windows
/// folder. A part stays when it is on another drive or a share (it may only be away), when it has a
/// variable we don't know, when it isn't a full path, and when its place can't be looked at. Empty
/// parts stay too.
pub fn without_missing(text: &str, env: &Env) -> PathList {
    let first = |name: &str| env.get(name).and_then(|v| v.first());
    let places = first("SystemDrive").zip(first("WinDir"));
    let mut disk = crate::analyze::Disk::default();
    let (mut kept, mut gone) = (Vec::new(), Vec::new());
    for part in parts(text) {
        let missing = places.is_some_and(|(drive, windows)| {
            let named = part.trim().trim_matches('"');
            let spelled = values(named, env);
            // A variable can have two values, for 64-bit and 32-bit programs: gone in both.
            !spelled.is_empty()
                && spelled
                    .iter()
                    .all(|p| crate::shortcut::is_missing(p, drive, windows, &mut disk))
        });
        match missing {
            true => gone.push(part.to_string()),
            false => kept.push(part),
        }
    }
    PathList {
        text: kept.join(";"),
        gone,
    }
}

/// The parts of a list, at each `;` outside quotation marks.
fn parts(text: &str) -> Vec<&str> {
    let mut quoted = false;
    text.split(|c| {
        quoted ^= c == '"';
        c == ';' && !quoted
    })
    .collect()
}

/// `text` with its variables' values, once for each; none when one isn't known.
fn values(text: &str, env: &Env) -> Vec<String> {
    let Some((before, rest)) = text.split_once('%') else {
        return vec![text.to_string()];
    };
    let known = rest
        .split_once('%')
        .and_then(|(name, after)| Some((env.get(name)?, after)));
    let Some((found, after)) = known else {
        return Vec::new();
    };
    let ends = values(after, env);
    found
        .iter()
        .flat_map(|value| ends.iter().map(move |end| format!("{before}{value}{end}")))
        .collect()
}

/// What counting the files of a step may cost. It has a limit of its own, so that a large one doesn't
/// stop the ticked items after it.
#[derive(Clone, Copy)]
struct Most {
    entries: u64,
    time: Duration,
}

const SHORT_WALK: Most = Most {
    entries: 300_000,
    time: Duration::from_secs(20),
};

/// Whether a folder's name is one Windows' disk check gives the folder it saves files in: `FOUND.000`.
fn is_disk_check(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let number = name.strip_prefix("found.");
    number.is_some_and(|n| n.len() == 3 && n.bytes().all(|c| c.is_ascii_digit()))
}

/// Whether a file's name is one the disk check gives a saved file: `FILE0000.CHK`, and with eight digits
/// in newer Windows (TechNet, "Troubleshooting Tools and Strategies").
fn is_saved_file(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let number = name
        .strip_prefix("file")
        .and_then(|n| n.strip_suffix(".chk"));
    number.is_some_and(|n| matches!(n.len(), 4 | 8) && n.bytes().all(|c| c.is_ascii_digit()))
}

/// The saved files on Windows' drive. Not the folders saved beside them, which kept their names.
fn disk_check_files(env: &Env, progress: &Progress, most: Most) -> Reading {
    let Some(folders) = at_the_drives_top(env, is_disk_check) else {
        return Reading::Unknown;
    };
    count(folders, false, is_saved_file, progress, most)
}

/// Whether a folder's name is one Setup gives the Windows it replaced: `Windows.old`, and
/// `Windows.old.000` and so on when that was taken. Never `$Windows.~BT` or `$Windows.~WS`: an
/// update may be about to use them.
fn is_old_windows(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    match name.strip_prefix("windows.old") {
        Some("") => true,
        Some(n) => n
            .strip_prefix('.')
            .is_some_and(|n| n.len() == 3 && n.bytes().all(|c| c.is_ascii_digit())),
        None => false,
    }
}

fn old_windows(env: &Env, progress: &Progress, most: Most) -> Reading {
    let Some(mut folders) = at_the_drives_top(env, is_old_windows) else {
        return Reading::Unknown;
    };
    // The running Windows is never the old one, whatever the names say.
    let windows = env.get("WinDir").and_then(|v| v.first());
    let running = windows.map(|w| fold_path(Path::new(w)));
    folders.retain(|w| running.as_deref().is_none_or(|r| !under(r, &fold_path(w))));
    count(folders, true, |_| true, progress, most)
}

/// The plain folders right on Windows' drive with a name that `is` one; none when it can't be read.
fn at_the_drives_top(env: &Env, is: fn(&str) -> bool) -> Option<Vec<PathBuf>> {
    let drive = env.get("SystemDrive").and_then(|v| v.first())?;
    let read = fs::read_dir(PathBuf::from(format!("{drive}\\"))).ok()?;
    let found = read
        .flatten()
        .filter(|e| is(&e.file_name().to_string_lossy()))
        .filter(|e| matches!(e.metadata().map(|m| kind_of(&m)), Ok(Kind::Folder)))
        .map(|e| e.path());
    Some(found.collect())
}

/// The files in `folders` with a name that `is` one, and with `deep` in every folder below.
fn count(
    mut folders: Vec<PathBuf>,
    deep: bool,
    is: fn(&str) -> bool,
    progress: &Progress,
    most: Most,
) -> Reading {
    let started = Instant::now();
    let (mut files, mut bytes, mut seen, mut more) = (0u64, 0u64, 0u64, false);
    'walk: while let Some(dir) = folders.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            more = true;
            continue;
        };
        for entry in read {
            seen += 1;
            if seen > most.entries || started.elapsed() > most.time || progress.is_cancelled() {
                more = true;
                break 'walk;
            }
            // Read without following a link: an old Windows is full of them, and they lead into the
            // new one.
            match entry.and_then(|e| Ok((kind_of(&e.metadata()?), e))) {
                Ok((Kind::File(size), e)) => {
                    if is(&e.file_name().to_string_lossy()) {
                        files += 1;
                        bytes += size;
                    }
                }
                Ok((Kind::Folder, e)) => {
                    if deep {
                        folders.push(e.path());
                    }
                }
                Ok((Kind::Reparse, _)) => {}
                Err(_) => more = true,
            }
        }
    }
    Reading::Found {
        files,
        bytes,
        entries: 0,
        more,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{self, PAGE_ITEMS};
    use crate::{Hive, MemoryRegistry, NoRegistry};

    /// A made-up PC in a temporary folder.
    struct Pc {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        env: Env,
    }

    fn pc() -> Pc {
        let tmp = tempfile::tempdir().unwrap();
        let root = crate::real_path(tmp.path()).unwrap();
        let at = |rel: &str| root.join(rel).display().to_string();
        let mut env = Env::new()
            .with("SystemDrive", root.display().to_string())
            .with("WinDir", at("Windows"))
            .with("SystemRoot", at("Windows"));
        env.set("ProgramFiles", [at("Programs"), at("Programs (x86)")]);
        Pc {
            _tmp: tmp,
            root,
            env,
        }
    }

    impl Pc {
        fn file(&self, rel: &str, size: usize) {
            let p = self.root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, vec![b'x'; size]).unwrap();
        }
        fn read(&self, step: Step, registry: &dyn RegistryView, system: &MadeUpSystem) -> Reading {
            read(step, &self.env, registry, system, &Progress::default())
        }
    }

    #[test]
    fn each_step_is_an_item_of_the_page_that_nothing_else_does() {
        for step in Step::ALL {
            let item = PAGE_ITEMS.iter().find(|p| p.id == step.item());
            let item = item.unwrap_or_else(|| panic!("{step:?}"));
            assert!(item.definitions.is_empty(), "{step:?}");
            assert_eq!(
                page::own_code(item.id),
                None,
                "{step:?}: its act isn't written"
            );
            assert_eq!(Step::of(item.id), Some(step));
            // What has no way back is never ticked by itself, and says what is lost.
            let safe = page::sorted(item).kind == crate::ItemKind::Safe;
            let by_itself = |a: Act| a.way_back == WayBack::ByItself;
            assert_eq!(safe, step.act().is_some_and(by_itself), "{step:?}");
            assert!(step.act().is_none_or(|a| !a.does.is_empty()));
        }
        assert_eq!(Step::of("mcl/advanced/wipe-free-space"), None);
    }

    #[test]
    fn what_windows_says_is_told_as_it_is() {
        let pc = pc();
        let told = MadeUpSystem::parse(
            "recycle-bin = 12 3456\nclipboard = yes\ndns-cache = no\nnetwork-passwords = 2\nx\n",
        );
        let read = |step, system: &MadeUpSystem| pc.read(step, &NoRegistry, system);
        assert_eq!(
            read(Step::RecycleBin, &told),
            Reading::Found {
                files: 12,
                bytes: 3456,
                entries: 0,
                more: false
            }
        );
        assert_eq!(read(Step::Clipboard, &told), Reading::There);
        assert_eq!(read(Step::DnsCache, &told), Reading::NOTHING);
        assert_eq!(read(Step::NetworkPasswords, &told), Reading::entries(2));
        // What Windows doesn't say is never shown as nothing.
        for step in [
            Step::RecycleBin,
            Step::Clipboard,
            Step::DnsCache,
            Step::NetworkPasswords,
        ] {
            assert_eq!(read(step, &MadeUpSystem::default()), Reading::Unknown);
        }
    }

    #[test]
    fn the_tray_lists_are_counted_where_they_are() {
        let pc = pc();
        let system = MadeUpSystem::default();
        let mut registry = MemoryRegistry::default();
        assert_eq!(
            pc.read(Step::TrayNotifications, &registry, &system),
            Reading::NOTHING
        );
        let key = RegKey::parse(TRAY).unwrap();
        registry.add_value(&key, "IconStreams");
        registry.add_value(&key, "PastIconsStream");
        registry.add_value(&key, "Other");
        assert_eq!(
            pc.read(Step::TrayNotifications, &registry, &system),
            Reading::entries(2)
        );
    }

    #[test]
    fn only_folders_that_surely_are_not_there_leave_the_path() {
        let pc = pc();
        fs::create_dir_all(pc.root.join("Programs (x86)").join("Both")).unwrap();
        fs::create_dir_all(pc.root.join("Tools")).unwrap();
        let root = pc.root.display().to_string();
        let gone = [
            format!(r"{root}\Gone"),
            format!(r#""{root}\Gone;too""#),
            r"%ProgramFiles%\Gone\".to_string(),
        ];
        let other = if root.starts_with(['q', 'Q']) {
            "R"
        } else {
            "Q"
        };
        let stays = [
            format!(r"{root}\Tools"),
            // There for 32-bit programs only.
            r"%ProgramFiles%\Both".to_string(),
            r"%SystemRoot%\System32\Gone".to_string(),
            r"%JAVA_HOME%\bin".to_string(),
            r"50%\Gone".to_string(),
            format!(r"{other}:\Gone"),
            r"\\server\share\Gone".to_string(),
            r"bin".to_string(),
            String::new(),
        ];
        let all: Vec<&str> = [&gone[0], &stays[0], &gone[1], &stays[1], &gone[2]]
            .into_iter()
            .chain(&stays[2..])
            .map(String::as_str)
            .collect();
        let list = without_missing(&all.join(";"), &pc.env);
        assert_eq!(list.gone, gone);
        assert_eq!(list.text, stays.join(";"));

        let mut registry = MemoryRegistry::default();
        for key in PATHS {
            registry.add_text(&RegKey::parse(key).unwrap(), "Path", &all.join(";"));
        }
        let system = MadeUpSystem::default();
        assert_eq!(
            pc.read(Step::EnvironmentPath, &registry, &system),
            Reading::entries(6)
        );
        // Without the places to compare with, nothing is called missing.
        assert!(without_missing(&all.join(";"), &Env::new()).gone.is_empty());
        assert_eq!(RegKey::parse(PATHS[1]).unwrap().hive, Hive::LocalMachine);
    }

    #[test]
    fn a_path_that_cannot_be_read_is_not_called_clean() {
        let pc = pc();
        let mut registry = MemoryRegistry::default();
        // There, and no text.
        registry.add_value(&RegKey::parse(PATHS[0]).unwrap(), "Path");
        let system = MadeUpSystem::default();
        assert_eq!(
            pc.read(Step::EnvironmentPath, &registry, &system),
            Reading::Unknown
        );
    }

    #[test]
    fn what_the_disk_check_saved_is_counted_and_no_clean_takes_it() {
        let pc = pc();
        for rel in [
            r"FOUND.000\FILE0000.CHK",
            r"found.001\file0001.chk",
            r"FOUND.001\FILE00000002.CHK",
        ] {
            pc.file(rel, 5);
        }
        for beside in [
            r"FOUND.000\DIR0000.CHK\letter.docx",
            r"FOUND.000\DIR0000.CHK\FILE0000.CHK",
            r"FOUND.000\FILE0000.CHK.docx",
            r"FOUND.000\FILEa000.CHK",
            r"FOUND.000\FILE00000.CHK",
            r"FOUND.old\FILE0000.CHK",
            r"FOUND.0000\FILE0000.CHK",
            r"Users\someone\FOUND.000\FILE0000.CHK",
            "FILE0000.CHK",
        ] {
            pc.file(beside, 1000);
        }
        let system = MadeUpSystem::default();
        assert_eq!(
            pc.read(Step::DiskCheckFiles, &NoRegistry, &system),
            Reading::Found {
                files: 3,
                bytes: 15,
                entries: 0,
                more: false
            }
        );
        assert_eq!(Step::DiskCheckFiles.act(), None);
    }

    #[test]
    fn an_old_windows_is_counted_and_nothing_beside_it() {
        let pc = pc();
        let system = MadeUpSystem::default();
        let read = || pc.read(Step::OldWindows, &NoRegistry, &system);
        pc.file(r"Windows\explorer.exe", 1000);
        pc.file(r"$Windows.~BT\setup.exe", 1000);
        pc.file(r"Windows.old.zip", 1000);
        pc.file(r"Windows.older\a.txt", 1000);
        pc.file(r"Windows.old.0x0\a.txt", 1000);
        assert_eq!(read(), Reading::NOTHING);
        pc.file(r"WINDOWS.OLD\Windows\explorer.exe", 5);
        pc.file(r"WINDOWS.OLD\Users\someone\letter.txt", 7);
        pc.file(r"Windows.old.000\a.txt", 11);
        assert_eq!(
            read(),
            Reading::Found {
                files: 3,
                bytes: 23,
                entries: 0,
                more: false
            }
        );
        // At its limit, and once cancelled, it says that there is more.
        let short = Most {
            entries: 1,
            ..SHORT_WALK
        };
        let cancelled = Progress::default();
        cancelled.cancel();
        for reading in [
            old_windows(&pc.env, &Progress::default(), short),
            old_windows(&pc.env, &cancelled, SHORT_WALK),
        ] {
            assert!(matches!(reading, Reading::Found { more: true, .. }));
        }
        // A Windows that runs from such a folder isn't old.
        let env = pc.env.clone().with(
            "WinDir",
            pc.root.join(r"windows.old\Windows").display().to_string(),
        );
        let left = old_windows(&env, &Progress::default(), SHORT_WALK);
        assert!(matches!(left, Reading::Found { bytes: 11, .. }), "{left:?}");
    }
}
