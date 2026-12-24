//! The account Custom Clean looks at: the folders the definitions' variables stand for, the
//! registry it may ask, and the Windows version.
//!
//! For now this is the account Mister Cleaner runs as. Development and test builds can point it
//! at a test profile instead (`MCL_TEST_PROFILE=<folder>`, read in debug builds and with the `dev`
//! feature only, like `MCL_DATA_DIR`): every variable then names a folder inside it, the
//! registry is the list in its `registry.txt` (one key per line, or `key|value`), and the Windows
//! version is the one its `windows.txt` names (10.0 without it). A test copy then never looks at
//! the real profile, the real system folders, the real registry or the real Windows version.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mcl_cleaners::{
    Env, HardLinks, MemoryRegistry, NotProtected, OwnFolders, RegKey, RegistryView, WinVer,
};

use crate::own_places::own_places;

/// What Detect and Analyze look at.
pub struct Account {
    pub env: Env,
    pub registry: Arc<dyn RegistryView + Send + Sync>,
    pub windows: WinVer,
    /// Mister Cleaner's own folders, which Analyze never looks into; or why they can't be told,
    /// and then it doesn't run.
    pub protected: Result<OwnFolders, NotProtected>,
    /// The account this copy runs as, on this PC: its programs' App Paths and Uninstall entries
    /// may be read for their icons. False for a test profile, which shows only what is in it.
    pub own: bool,
    /// The account's folders that aren't looked at ([`account_env`]), as the page names them.
    pub left_out: Vec<&'static str>,
    /// Where Windows says the account's main folders are, also those `env` leaves out: what Options >
    /// Include refuses. None when Windows didn't say, and then nothing of it is cleaned.
    pub folders: Option<mcl_lists::Folders>,
}

/// The folders every account shares, and the account's name, as Windows itself gives them.
#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub windows: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
    pub public: Option<PathBuf>,
    /// The 64-bit one on 64-bit Windows.
    pub program_files: Option<PathBuf>,
    /// None on 32-bit Windows.
    pub program_files_x86: Option<PathBuf>,
    pub common_files: Option<PathBuf>,
    pub common_files_x86: Option<PathBuf>,
    pub user: Option<String>,
}

/// The test profile a development copy was pointed at, if any.
fn test_profile() -> Option<PathBuf> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var_os("MCL_TEST_PROFILE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Whether this copy looks at the account it runs as (no test profile): [`Account::own`] of
/// [`Account::current`], known without working the account out.
pub fn current_is_own() -> bool {
    test_profile().is_none()
}

/// Whether a development copy's switches (`MCL_ANALYZE`, `MCL_CUSTOM_TAB`) may start Custom
/// Clean's work without a click: only on a test profile that is an existing folder, never on the
/// account this copy runs as. `Err` says why not, for the log. A click is the person's own
/// choice and needs no test profile.
pub fn switches_allowed() -> Result<PathBuf, &'static str> {
    check_test_profile(test_profile().as_deref())
}

/// [`switches_allowed`] for a given `MCL_TEST_PROFILE` (`None`: unset or empty).
pub fn check_test_profile(profile: Option<&Path>) -> Result<PathBuf, &'static str> {
    match profile {
        None => Err("MCL_TEST_PROFILE isn't set"),
        Some(p) if p.is_dir() => Ok(p.to_path_buf()),
        Some(_) => Err("MCL_TEST_PROFILE isn't an existing folder"),
    }
}

impl Account {
    /// The account this copy cleans: the test profile when one is set, else its own.
    pub fn current() -> Account {
        let protected = own_places().and_then(|own| own.own_folders());
        match test_profile() {
            Some(root) => {
                // The log never names a folder: it says only that this copy looks at a test profile.
                tracing::info!("Custom Clean looks at a test profile (MCL_TEST_PROFILE)");
                Account::of_test_profile(&root, protected)
            }
            None => {
                let (env, left_out) = own_env();
                Account {
                    env,
                    left_out,
                    registry: own_registry(),
                    windows: windows_version(),
                    protected,
                    own: true,
                    folders: main_folders(),
                }
            }
        }
    }

    /// The made-up account of the test profile at `root`: its folders and the machine's, its
    /// registry and its Windows version are all made up there, so nothing real is looked at.
    fn of_test_profile(root: &Path, protected: Result<OwnFolders, NotProtected>) -> Account {
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
        let mut env = test_env(root);
        let left_out = confine(&mut env, Some(&root.join(r"Users\tester")));
        Account {
            env,
            left_out,
            registry: Arc::new(memory_registry(&read("registry.txt"))),
            windows: test_windows(&read("windows.txt")),
            protected,
            own: false,
            // Made up too: where they are in every profile.
            folders: Some(mcl_lists::Folders::default()),
        }
    }
}

#[cfg(windows)]
pub(crate) fn hard_links() -> Arc<dyn HardLinks> {
    Arc::new(crate::win32::FileNames)
}

#[cfg(not(windows))]
pub(crate) fn hard_links() -> Arc<dyn HardLinks> {
    // Mister Cleaner is Windows-only for now: a file with several names can't be told here, so
    // it is left out.
    struct Untold;
    impl HardLinks for Untold {
        fn of(&self, _: &Path) -> mcl_cleaners::Links {
            mcl_cleaners::Links::Unknown
        }
    }
    Arc::new(Untold)
}

/// `folder` as Mister Cleaner's own one, for tests.
#[cfg(test)]
pub fn protect(folder: &Path) -> Result<OwnFolders, NotProtected> {
    OwnFolders::new(folder, None, [], hard_links())
}

/// A test profile's Windows version, from its `windows.txt` (`6.1` for Windows 7, `10.0` for
/// Windows 10 and 11); 10.0 when the file is missing or unreadable.
pub fn test_windows(text: &str) -> WinVer {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(';'))
        .and_then(|l| {
            let (major, minor) = l.split_once('.')?;
            Some(WinVer(
                major.trim().parse().ok()?,
                minor.trim().parse().ok()?,
            ))
        })
        .unwrap_or(WinVer(10, 0))
}

#[cfg(windows)]
fn windows_version() -> WinVer {
    crate::win32::windows_numbers().map_or(WinVer(10, 0), |(major, minor)| WinVer(major, minor))
}

#[cfg(not(windows))]
fn windows_version() -> WinVer {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    WinVer(10, 0)
}

#[cfg(windows)]
fn own_registry() -> Arc<dyn RegistryView + Send + Sync> {
    Arc::new(crate::win32::LiveRegistry)
}

#[cfg(not(windows))]
fn own_registry() -> Arc<dyn RegistryView + Send + Sync> {
    Arc::new(mcl_cleaners::NoRegistry)
}

#[cfg(windows)]
fn main_folders() -> Option<mcl_lists::Folders> {
    crate::win32::main_folders()
}

#[cfg(not(windows))]
fn main_folders() -> Option<mcl_lists::Folders> {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    None
}

/// The variables of the account this copy runs as, and its folders that are left out.
fn own_env() -> (Env, Vec<&'static str>) {
    let get = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    #[cfg(windows)]
    let found = {
        let profile = crate::win32::profile_dir()
            .inspect_err(|why| tracing::warn!("Custom Clean: no profile folder: {why}"))
            .ok();
        let machine = crate::win32::machine_folders();
        account_env(
            &machine,
            profile.as_deref(),
            get,
            crate::win32::shell_folder,
        )
    };
    #[cfg(not(windows))]
    let found = account_env(&Machine::default(), None, get, |_| None);
    if !found.1.is_empty() {
        // Their number only: the log names no folder.
        tracing::warn!("Custom Clean: {} account folders left out", found.1.len());
    }
    found
}

/// An account's variables, and its folders that are left out. The folders every account shares are
/// Windows' own answer (`machine`), and the account's profile is the machine's record of it
/// (`profile`). Where the account keeps its other folders is its settings' answer (`get`, its
/// environment variables; `shell`, Explorer's shell folders), taken only for places inside that
/// profile ([`confine`]).
pub fn account_env(
    machine: &Machine,
    profile: Option<&Path>,
    get: impl Fn(&str) -> Option<String>,
    shell: impl Fn(&str) -> Option<String>,
) -> (Env, Vec<&'static str>) {
    let machine_value = |name: &str| -> Option<Option<String>> {
        let text = |p: &Option<PathBuf>| p.as_ref().map(|p| p.display().to_string());
        Some(match name {
            "USERPROFILE" => profile.map(|p| p.display().to_string()),
            "USERNAME" => machine.user.clone(),
            "SYSTEMROOT" | "WINDIR" => text(&machine.windows),
            "SYSTEMDRIVE" => text(&machine.windows).and_then(|w| drive(&w).map(str::to_string)),
            "PROGRAMDATA" | "ALLUSERSPROFILE" => text(&machine.program_data),
            "PUBLIC" => text(&machine.public),
            "PROGRAMFILES" | "PROGRAMW6432" => text(&machine.program_files),
            "PROGRAMFILES(X86)" => text(&machine.program_files_x86),
            "COMMONPROGRAMFILES" | "COMMONPROGRAMW6432" => text(&machine.common_files),
            "COMMONPROGRAMFILES(X86)" => text(&machine.common_files_x86),
            // Where the account's own settings say.
            "APPDATA" | "LOCALAPPDATA" | "TEMP" | "TMP" => return None,
            _ => None,
        })
    };
    let mut env = env_from(
        |name| machine_value(name).unwrap_or_else(|| get(name)),
        shell,
    );
    let left_out = confine(&mut env, profile);
    (env, left_out)
}

/// The variables that name an account's own folders, each with the name the page gives it.
const ACCOUNT_FOLDERS: [(&str, &str); 12] = [
    ("UserProfile", PROFILE),
    ("AppData", r"AppData\Roaming"),
    ("LocalAppData", r"AppData\Local"),
    ("LocalLowAppData", r"AppData\LocalLow"),
    ("LocalAppDataLow", r"AppData\LocalLow"),
    ("Temp", "Temp"),
    ("Tmp", "Temp"),
    ("Documents", "Documents"),
    ("Music", "Music"),
    ("Pictures", "Pictures"),
    ("Video", "Videos"),
    ("IELocalAppData", r"AppData\Local"),
];

/// The account's whole profile among the folders left out: Windows didn't say where it is.
pub const PROFILE: &str = "profile";

/// Takes out of `env` each of the account's folders that isn't inside `profile`, by the places
/// they really are at: Mister Cleaner may run as administrator, and only what is in the account's
/// own profile is surely the account's to clean. The items that need such a folder then say that
/// they left something out. A temporary folder that is, or holds, another of these folders is
/// taken out too: everything in it would count as temporary. Their names, each once.
fn confine(env: &mut Env, profile: Option<&Path>) -> Vec<&'static str> {
    let home = profile.and_then(|p| Some((drive(&p.to_string_lossy())?.to_string(), real(p)?)));
    let Some((letter, home)) = home else {
        for (var, _) in ACCOUNT_FOLDERS {
            env.set(var, []);
        }
        return vec![PROFILE];
    };
    let mut left_out: Vec<&'static str> = Vec::new();
    let mut leave = |name| {
        if !left_out.contains(&name) {
            left_out.push(name);
        }
    };
    // Each folder with its real place; none: left out.
    let mut places: Vec<(&str, Option<PathBuf>)> = Vec::new();
    for (var, name) in ACCOUNT_FOLDERS {
        let Some(value) = env.get(var).and_then(|v| v.first()) else {
            continue;
        };
        let place = inside(value, &letter, &home).filter(|p| var == "UserProfile" || *p != home);
        if place.is_none() {
            leave(name);
        }
        places.push((var, place));
    }
    let is_temp = |var: &str| var == "Temp" || var == "Tmp";
    let mut others: Vec<PathBuf> = places
        .iter()
        .filter(|(var, _)| !is_temp(var))
        .filter_map(|(_, place)| place.clone())
        .collect();
    others.extend(["Desktop", "Downloads"].map(|n| home.join(n)));
    for (var, place) in &places {
        let keeps = match place {
            Some(p) if is_temp(var) => {
                let wide = others.iter().any(|o| o.starts_with(p));
                if wide {
                    leave("Temp");
                }
                !wide
            }
            place => place.is_some(),
        };
        if !keeps {
            env.set(var, []);
        }
    }
    left_out
}

/// The drive a full path starts with (`C:`).
fn drive(path: &str) -> Option<&str> {
    let d = path.get(..2)?;
    let full = path.get(2..3)? == r"\";
    (full && d.ends_with(':') && d.starts_with(|c: char| c.is_ascii_alphabetic())).then_some(d)
}

/// Where `value` really is, when that is `home` (a real place) or inside it. `letter` is the drive
/// the profile is named on: a path on another drive than it, or than `home`'s own, isn't even
/// opened, as it may be a network drive that doesn't answer. (It wouldn't be taken either
/// way: its real place isn't in `home`.)
fn inside(value: &str, letter: &str, home: &Path) -> Option<PathBuf> {
    let on = drive(value)?;
    // A real place is written `\\?\C:\...`.
    let homes = home.to_string_lossy();
    let homes = drive(homes.strip_prefix(r"\\?\").unwrap_or(&homes))?;
    if !on.eq_ignore_ascii_case(letter) && !on.eq_ignore_ascii_case(homes) {
        return None;
    }
    real(Path::new(value)).filter(|p| p.starts_with(home))
}

/// The real place of `path`, every link followed, as Windows says it of the open folder. Of a
/// folder that isn't there yet: the real place of the nearest one above it that is, and the
/// names below. None when that can't be told (a link that leads nowhere, no access).
fn real(path: &Path) -> Option<PathBuf> {
    // No `.` or `..` left.
    let path = std::path::absolute(path).ok()?;
    for above in path.ancestors() {
        match std::fs::symlink_metadata(above) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => {
                let real = std::fs::canonicalize(above).ok()?;
                return Some(match path.strip_prefix(above).ok()? {
                    rest if rest.as_os_str().is_empty() => real,
                    rest => real.join(rest),
                });
            }
        }
    }
    None
}

/// The variables of a test profile at `root`: an account named `tester` and a whole system,
/// every folder inside `root`.
pub fn test_env(root: &Path) -> Env {
    let at = |rel: &str| root.join(rel).display().to_string();
    let user = |rel: &str| at(&format!(r"Users\tester\{rel}"));
    let get = |name: &str| -> Option<String> {
        Some(match name.to_ascii_uppercase().as_str() {
            "USERPROFILE" => at(r"Users\tester"),
            "APPDATA" => user(r"AppData\Roaming"),
            "LOCALAPPDATA" => user(r"AppData\Local"),
            "TEMP" | "TMP" => user(r"AppData\Local\Temp"),
            "USERNAME" => "tester".to_string(),
            "PROGRAMDATA" => at("ProgramData"),
            "PUBLIC" => at(r"Users\Public"),
            "SYSTEMROOT" => at("Windows"),
            // The drive Windows is on: the test profile's own folder, never a real drive's root.
            "SYSTEMDRIVE" => root.display().to_string(),
            "PROGRAMFILES" | "PROGRAMW6432" => at("Program Files"),
            "PROGRAMFILES(X86)" => at("Program Files (x86)"),
            "COMMONPROGRAMFILES" | "COMMONPROGRAMW6432" => at(r"Program Files\Common Files"),
            "COMMONPROGRAMFILES(X86)" => at(r"Program Files (x86)\Common Files"),
            _ => return None,
        })
    };
    let shell = |name: &str| -> Option<String> {
        Some(match name {
            "Personal" => user("Documents"),
            "My Music" => user("Music"),
            "My Pictures" => user("Pictures"),
            "My Video" => user("Videos"),
            _ => return None,
        })
    };
    env_from(get, shell)
}

/// The definitions' variables (`mcl_cleaners::env::VARIABLES`) from an account's environment
/// variables (`get`) and Explorer's shell folders (`shell`). Variables with two values on 64-bit
/// Windows (`%ProgramFiles%`) get both; a variable with no value is left out, and the items that
/// need it say so.
pub fn env_from(
    get: impl Fn(&str) -> Option<String>,
    shell: impl Fn(&str) -> Option<String>,
) -> Env {
    let mut env = Env::new();
    let mut set = |name: &str, values: Vec<Option<String>>| {
        let mut values: Vec<String> = values.into_iter().flatten().collect();
        values.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        if !values.is_empty() {
            env.set(name, values);
        }
    };
    let join = |base: &Option<String>, rel: &str| base.as_ref().map(|b| format!(r"{b}\{rel}"));
    let profile = get("USERPROFILE");
    let local = get("LOCALAPPDATA");
    let windows = get("SYSTEMROOT").or_else(|| get("WINDIR"));
    let program_data = get("PROGRAMDATA").or_else(|| get("ALLUSERSPROFILE"));
    let temp = get("TEMP").or_else(|| get("TMP"));
    // The low-integrity folder sits beside Local.
    let local_low = local.as_ref().and_then(|l| {
        Path::new(l)
            .parent()
            .map(|p| p.join("LocalLow").display().to_string())
    });

    set("UserProfile", vec![profile.clone()]);
    set("AppData", vec![get("APPDATA")]);
    set("LocalAppData", vec![local.clone()]);
    set("LocalLowAppData", vec![local_low.clone()]);
    set("LocalAppDataLow", vec![local_low]);
    set("Temp", vec![temp.clone()]);
    set("Tmp", vec![get("TMP").or(temp)]);
    for (var, shell_name, fallback) in [
        ("Documents", "Personal", "Documents"),
        ("Music", "My Music", "Music"),
        ("Pictures", "My Pictures", "Pictures"),
        ("Video", "My Video", "Videos"),
    ] {
        set(
            var,
            vec![shell(shell_name).or_else(|| join(&profile, fallback))],
        );
    }
    set("UserName", vec![get("USERNAME")]);
    set("ProgramData", vec![program_data.clone()]);
    set("CommonAppData", vec![program_data.clone()]);
    set("AllUsersProfile", vec![program_data]);
    set("Public", vec![get("PUBLIC")]);
    set("WinDir", vec![windows.clone()]);
    set("SystemRoot", vec![windows.clone()]);
    set(
        "WindowsSystem",
        vec![join(&windows, "System32"), join(&windows, "SysWOW64")],
    );
    set("SystemDrive", vec![get("SYSTEMDRIVE")]);
    let program_files = get("PROGRAMW6432").or_else(|| get("PROGRAMFILES"));
    let program_files_x86 = get("PROGRAMFILES(X86)");
    set(
        "ProgramFiles",
        vec![program_files.clone(), program_files_x86.clone()],
    );
    set(
        "ProgramFiles(x86)",
        vec![program_files_x86.or_else(|| program_files.clone())],
    );
    set("ProgramW6432", vec![program_files]);
    set(
        "CommonProgramFiles",
        vec![
            get("COMMONPROGRAMW6432").or_else(|| get("COMMONPROGRAMFILES")),
            get("COMMONPROGRAMFILES(X86)"),
        ],
    );
    set("IELocalAppData", vec![join(&local, r"Microsoft\Windows")]);
    env
}

/// A registry held in memory from a test profile's `registry.txt`: one key per line
/// (`HKCU\Software\Vendor\App`), or a value (`key|name`). Blank lines and `;` comments are
/// skipped, and so is a line that doesn't name a key.
pub fn memory_registry(text: &str) -> MemoryRegistry {
    let mut reg = MemoryRegistry::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        let (key, value) = match line.split_once('|') {
            Some((k, v)) => (k, Some(v.trim())),
            None => (line, None),
        };
        let Some(key) = RegKey::parse(key) else {
            continue;
        };
        match value {
            Some(name) => reg.add_value(&key, name),
            None => reg.add_key(&key),
        }
    }
    reg
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up PC: Windows' folders, a program's, and the profile of `tester`.
    struct Pc {
        _tmp: tempfile::TempDir,
        root: PathBuf,
    }

    impl Pc {
        fn new() -> Pc {
            let tmp = tempfile::tempdir().unwrap();
            let root = mcl_cleaners::real_path(tmp.path()).unwrap();
            for dir in [
                r"Program Files\Some Tool",
                r"Program Files (x86)",
                "ProgramData",
                r"Windows\System32",
                r"Users\Public",
                r"Users\tester\AppData\Roaming",
                r"Users\tester\AppData\LocalLow",
                r"Users\tester\AppData\Local\Temp",
                r"Users\tester\Desktop",
                r"Users\tester\Documents",
                r"Users\tester\Music",
                r"Users\tester\Pictures",
                r"Users\tester\Videos",
            ] {
                std::fs::create_dir_all(root.join(dir)).unwrap();
            }
            Pc { _tmp: tmp, root }
        }

        fn at(&self, rel: &str) -> String {
            self.root.join(rel).display().to_string()
        }

        fn profile(&self) -> PathBuf {
            self.root.join(r"Users\tester")
        }

        fn machine(&self) -> Machine {
            let at = |rel: &str| Some(self.root.join(rel));
            Machine {
                windows: at("Windows"),
                program_data: at("ProgramData"),
                public: at(r"Users\Public"),
                program_files: at("Program Files"),
                program_files_x86: at("Program Files (x86)"),
                common_files: at(r"Program Files\Common Files"),
                common_files_x86: at(r"Program Files (x86)\Common Files"),
                user: Some("tester".to_string()),
            }
        }

        /// The environment Windows gives this account's programs.
        fn var(&self, name: &str) -> Option<String> {
            let rel = match name {
                "USERNAME" => return Some("tester".to_string()),
                "USERPROFILE" => r"Users\tester",
                "APPDATA" => r"Users\tester\AppData\Roaming",
                "LOCALAPPDATA" => r"Users\tester\AppData\Local",
                "TEMP" | "TMP" => r"Users\tester\AppData\Local\Temp",
                "PROGRAMDATA" | "ALLUSERSPROFILE" => "ProgramData",
                "PUBLIC" => r"Users\Public",
                "SYSTEMROOT" | "WINDIR" => "Windows",
                "SYSTEMDRIVE" => return Some(self.at("Windows")[..2].to_string()),
                "PROGRAMFILES" | "PROGRAMW6432" => "Program Files",
                "PROGRAMFILES(X86)" => "Program Files (x86)",
                "COMMONPROGRAMFILES" | "COMMONPROGRAMW6432" => r"Program Files\Common Files",
                "COMMONPROGRAMFILES(X86)" => r"Program Files (x86)\Common Files",
                _ => return None,
            };
            Some(self.at(rel))
        }

        fn shell(&self, name: &str) -> Option<String> {
            Some(self.at(match name {
                "Personal" => r"Users\tester\Documents",
                "My Music" => r"Users\tester\Music",
                "My Pictures" => r"Users\tester\Pictures",
                "My Video" => r"Users\tester\Videos",
                _ => return None,
            }))
        }

        /// The account's variables when its setting `name` says `value`.
        fn with(&self, name: &str, value: &str) -> (Env, Vec<&'static str>) {
            let or = |n: &str, usual: Option<String>| {
                if n == name {
                    Some(value.to_string())
                } else {
                    usual
                }
            };
            account_env(
                &self.machine(),
                Some(&self.profile()),
                |n| or(n, self.var(n)),
                |n| or(n, self.shell(n)),
            )
        }

        /// The variables as before this check: the environment's own.
        fn unchecked(&self) -> Env {
            env_from(|n| self.var(n), |n| self.shell(n))
        }
    }

    /// The settings of an account that say where a folder is.
    const SETTINGS: [&str; 21] = [
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TEMP",
        "TMP",
        "PROGRAMDATA",
        "ALLUSERSPROFILE",
        "PUBLIC",
        "SYSTEMROOT",
        "WINDIR",
        "SYSTEMDRIVE",
        "PROGRAMFILES",
        "PROGRAMW6432",
        "PROGRAMFILES(X86)",
        "COMMONPROGRAMFILES",
        "COMMONPROGRAMW6432",
        "COMMONPROGRAMFILES(X86)",
        "Personal",
        "My Music",
        "My Pictures",
        "My Video",
    ];

    fn all(env: &Env) -> Vec<(&'static str, Vec<String>)> {
        mcl_cleaners::env::VARIABLES
            .iter()
            .map(|(name, _)| (*name, env.get(name).unwrap_or_default().to_vec()))
            .collect()
    }

    /// A file of `size` bytes, 40 days old.
    fn old_file(path: &Path, size: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![b'x'; size]).unwrap();
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(40 * 86_400);
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(
            std::fs::FileTimes::new().set_modified(then),
            then,
        );
        #[cfg(not(windows))]
        let times = std::fs::FileTimes::new().set_modified(then);
        f.set_times(times).unwrap();
    }

    /// How many targets every definition together lists, with these variables.
    fn listed(env: &Env) -> Vec<String> {
        let defs = mcl_cleaners::definitions();
        let items: Vec<&mcl_cleaners::Item> = defs.items.iter().collect();
        let own = protect(&std::env::temp_dir().join("Mister Cleaner tests, not made")).unwrap();
        let analysis = mcl_cleaners::analyze(
            &items,
            env,
            &MemoryRegistry::default(),
            &own,
            &mcl_cleaners::Options::default(),
        )
        .unwrap();
        let targets = analysis.items.iter().flat_map(|i| &i.targets);
        targets.map(|t| format!("{t:?}")).collect()
    }

    /// The variables leave out a folder that was moved out of the profile; Options > Include has to
    /// refuse it all the same, by what Windows says of it.
    #[test]
    fn a_main_folder_outside_the_profile_is_never_included() {
        use mcl_lists::places::{At, Programs};
        use mcl_lists::{Folders, Look, Refused};
        struct NoDisk;
        impl Look for NoDisk {
            fn at(&self, _: &str) -> At {
                At::Nothing
            }
            fn real(&self, _: &str) -> Option<String> {
                None
            }
            fn programs(&self, _: &str, _: bool) -> Programs {
                Programs::Unread
            }
            fn drive(&self, _: &str) -> Option<u32> {
                None
            }
        }
        let pc = Pc::new();
        let (env, left_out) = pc.with("Personal", r"Q:\Data\Papers");
        assert_eq!(left_out, ["Documents"]);
        let mut account = Account {
            env,
            left_out,
            registry: Arc::new(MemoryRegistry::default()),
            windows: WinVer(10, 0),
            protected: protect(&pc.root.join("Mister Cleaner")),
            own: true,
            folders: Some(Folders {
                personal: vec![r"Q:\Data\Papers".to_owned(), r"Q:\Desk".to_owned()],
                data: Vec::new(),
            }),
        };
        let places = crate::cleaning::person::places_of(&account, Vec::new(), &NoDisk);
        for (path, wanted) in [
            (r"Q:\Data\Papers", Err(Refused::Personal)),
            (r"Q:\Data", Err(Refused::Personal)),
            (r"Q:\Desk", Err(Refused::Personal)),
            (r"Q:\Data\Papers\old", Ok(())),
            (r"Q:\Cache", Ok(())),
        ] {
            assert_eq!(places.judge(path), wanted, "{path}");
        }
        // Windows doesn't say: nothing can be made sure of.
        account.folders = None;
        let places = crate::cleaning::person::places_of(&account, Vec::new(), &NoDisk);
        assert_eq!(places.judge(r"Q:\Cache"), Err(Refused::Unsure));
    }

    #[test]
    fn a_normal_account_keeps_every_folder() {
        let pc = Pc::new();
        let (env, left_out) = pc.with("", "");
        assert_eq!(all(&env), all(&pc.unchecked()));
        assert_eq!(left_out, Vec::<&str>::new());
        // And so every item lists what it did.
        for rel in [
            r"Users\tester\AppData\Local\Temp\a.tmp",
            r"Users\tester\AppData\Local\Temp\setup\b.log",
            r"Users\tester\AppData\Local\CrashDumps\app.dmp",
            r"Users\tester\AppData\Local\Microsoft\Windows\Explorer\thumbcache_32.db",
            r"Users\tester\AppData\Roaming\Microsoft\Windows\Recent\x.lnk",
            r"Windows\Temp\c.tmp",
            r"Windows\Prefetch\APP.pf",
            r"Windows\Minidump\d.dmp",
            r"ProgramData\Microsoft\Windows\WER\ReportArchive\r\Report.wer",
        ] {
            old_file(&pc.root.join(rel), 10);
        }
        let before = listed(&pc.unchecked());
        println!(
            "{} targets before, {} after",
            before.len(),
            listed(&env).len()
        );
        assert!(before.len() >= 5, "{before:?}");
        assert_eq!(listed(&env), before);
    }

    /// No setting of the account brings a folder outside its profile into a clean.
    #[test]
    fn a_folder_elsewhere_is_never_the_accounts() {
        let pc = Pc::new();
        let elsewhere = pc.at(r"Program Files\Some Tool");
        old_file(&pc.root.join(r"Program Files\Some Tool\tool.log"), 10);
        old_file(&pc.root.join(r"Program Files\Some Tool\data\kept.tmp"), 10);
        let usual = all(&pc.unchecked());
        for name in SETTINGS {
            let (env, left_out) = pc.with(name, &elsewhere);
            for ((var, values), (_, usual)) in all(&env).into_iter().zip(&usual) {
                // As it was, or none.
                assert!(
                    values == *usual || values.is_empty(),
                    "{name}: {var} is {values:?}"
                );
            }
            let said: &[&str] = match name {
                "APPDATA" => &[r"AppData\Roaming"],
                "LOCALAPPDATA" => &[r"AppData\Local", r"AppData\LocalLow"],
                "TEMP" | "TMP" => &["Temp"],
                "Personal" => &["Documents"],
                "My Music" => &["Music"],
                "My Pictures" => &["Pictures"],
                "My Video" => &["Videos"],
                // Not asked of the account at all.
                _ => &[],
            };
            assert_eq!(left_out, said, "{name}");
        }
        let (env, _) = pc.with("TEMP", &elsewhere);
        let found = listed(&env);
        assert!(!found.iter().any(|t| t.contains("Some Tool")), "{found:?}");
    }

    #[test]
    fn only_places_inside_the_profile_are_taken() {
        let pc = Pc::new();
        let temp = |value: &str| {
            pc.with("TEMP", value)
                .0
                .get("Temp")
                .unwrap_or_default()
                .to_vec()
        };
        let taken = |value: &str| assert_eq!(temp(value), [value.to_string()]);
        let left = |value: &str| assert_eq!(temp(value), Vec::<String>::new(), "{value}");
        taken(&pc.at(r"Users\tester\AppData\Local\Temp"));
        // Not made yet, or in other letters' case.
        taken(&pc.at(r"Users\tester\AppData\Local\Temp\2"));
        taken(&pc.at(r"Users\TESTER\appdata\local\temp"));
        left(&pc.at(r"Users\tester\..\..\Program Files\Some Tool"));
        left(&pc.at(r"Users\tester\not made\..\..\..\Program Files"));
        // A name that only starts like the profile's.
        left(&pc.at(r"Users\tester2\Temp"));
        left(&pc.at("Users"));
        left(r"\\server\share\Temp");
        left("Temp");
        left(r"\Temp");
        // The machine's own, and the whole drive.
        left(&pc.at("Windows"));
        left(&pc.at(r"Windows\Temp"));
        left(&pc.at("Program Files"));
        left(&format!(r"{}\", &pc.at("")[..2]));
        // Everything in these would count as temporary.
        left(&pc.at(r"Users\tester"));
        left(&pc.at(r"Users\tester\AppData"));
        left(&pc.at(r"Users\tester\AppData\Local"));
        left(&pc.at(r"Users\tester\Documents"));
        left(&pc.at(r"Users\tester\Desktop"));
        left(&pc.at(r"Users\tester\Downloads"));
    }

    /// The place a folder is really at counts, not its path.
    #[cfg(windows)]
    #[test]
    fn a_link_out_of_the_profile_is_left_out() {
        use crate::win32::tests::junction;
        let pc = Pc::new();
        let temp = pc.root.join(r"Users\tester\AppData\Local\Temp");
        std::fs::remove_dir(&temp).unwrap();
        junction(&temp, &pc.root.join(r"Program Files\Some Tool"));
        let (env, left_out) = pc.with("", "");
        assert!(env.get("Temp").unwrap_or_default().is_empty());
        assert_eq!(left_out, ["Temp"]);
        // Below the link too, and when what it leads to is gone.
        let below = pc.at(r"Users\tester\AppData\Local\Temp\sub");
        assert_eq!(pc.with("TEMP", &below).1, ["Temp"]);
        std::fs::remove_dir(pc.root.join(r"Program Files\Some Tool")).unwrap();
        assert_eq!(pc.with("", "").1, ["Temp"]);
    }

    /// The whole profile moved, `Users` a link to its new place: still the account's.
    #[cfg(windows)]
    #[test]
    fn a_profile_behind_a_link_is_the_accounts() {
        use crate::win32::tests::junction;
        let pc = Pc::new();
        std::fs::rename(pc.root.join("Users"), pc.root.join("Moved")).unwrap();
        junction(&pc.root.join("Users"), &pc.root.join("Moved"));
        let (env, left_out) = pc.with("", "");
        assert_eq!(left_out, Vec::<&str>::new());
        assert_eq!(all(&env), all(&pc.unchecked()));
    }

    #[test]
    fn without_a_known_profile_none_of_its_folders_is_taken() {
        let pc = Pc::new();
        let (env, left_out) = account_env(&pc.machine(), None, |n| pc.var(n), |n| pc.shell(n));
        for (var, _) in ACCOUNT_FOLDERS {
            assert!(env.get(var).unwrap_or_default().is_empty(), "{var}");
        }
        assert_eq!(left_out, [PROFILE]);
        assert_eq!(env.get("WinDir").unwrap(), [pc.at("Windows")]);
    }

    /// Windows' own answers for this PC are what its environment says on a PC nobody changed.
    #[cfg(windows)]
    #[test]
    fn windows_gives_the_folders_every_account_shares() {
        let m = crate::win32::machine_folders();
        for (name, got) in [
            ("SystemRoot", &m.windows),
            ("ProgramData", &m.program_data),
            ("Public", &m.public),
            ("ProgramW6432", &m.program_files),
            ("ProgramFiles(x86)", &m.program_files_x86),
            ("CommonProgramW6432", &m.common_files),
            ("CommonProgramFiles(x86)", &m.common_files_x86),
        ] {
            // 32-bit Windows has one Program Files, and no name for the 64-bit one.
            let usual = std::env::var(name).ok().or_else(|| match name {
                "ProgramW6432" => std::env::var("ProgramFiles").ok(),
                "CommonProgramW6432" => std::env::var("CommonProgramFiles").ok(),
                _ => None,
            });
            let got = got.as_ref().map(|p| p.display().to_string());
            assert_eq!(
                got.map(|p| p.to_lowercase()),
                usual.map(|p| p.to_lowercase()),
                "{name}"
            );
        }
        assert!(m.user.is_some());
    }

    #[test]
    fn a_test_profile_keeps_every_variable_inside_it() {
        let root = Path::new(r"E:\fixtures\profile");
        let env = test_env(root);
        for (name, _) in mcl_cleaners::env::VARIABLES {
            let values = env
                .get(name)
                .unwrap_or_else(|| panic!("{name} has no value"));
            for v in values {
                if *name == "UserName" {
                    assert_eq!(v, "tester");
                } else {
                    assert!(v.starts_with(r"E:\fixtures\profile"), "{name} = {v}");
                }
            }
        }
        assert_eq!(
            env.get("LocalLowAppData").unwrap(),
            [r"E:\fixtures\profile\Users\tester\AppData\LocalLow"]
        );
        assert_eq!(
            env.get("Documents").unwrap(),
            [r"E:\fixtures\profile\Users\tester\Documents"]
        );
        assert_eq!(
            env.get("ProgramFiles").unwrap(),
            [
                r"E:\fixtures\profile\Program Files",
                r"E:\fixtures\profile\Program Files (x86)"
            ]
        );
    }

    /// A link in a test profile that leads out of it isn't followed: the folder is left out, as an
    /// account's own is.
    #[cfg(windows)]
    #[test]
    fn a_link_out_of_a_test_profile_is_left_out() {
        use crate::win32::tests::junction;
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        let local = root.join(r"Users\tester\AppData\Local");
        std::fs::create_dir_all(&local).unwrap();
        junction(&local.join("Temp"), elsewhere.path());
        let account = Account::of_test_profile(&root, protect(&root.join("Mister Cleaner")));
        assert_eq!(account.left_out, ["Temp"]);
        assert!(account.env.get("Temp").unwrap_or_default().is_empty());
    }

    /// With a test profile, no definition leads to a folder outside it: the machine's folders are
    /// made up too, whatever Windows says of the real ones, and the registry is its list.
    #[test]
    fn a_test_profile_keeps_every_definition_inside_it() {
        use mcl_cleaners::pattern::{Dialect, Glob, expand};
        use mcl_cleaners::{Detect, Exclude, Rule};
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        std::fs::write(root.join("registry.txt"), "HKCU\\Software\\Made Up\n").unwrap();
        let own = protect(&root.join("Mister Cleaner"));
        let account = Account::of_test_profile(&root, own);
        assert!(!account.own);
        assert_eq!(account.left_out, Vec::<&str>::new());
        let key = |k: &str| account.registry.key_exists(&RegKey::parse(k).unwrap());
        assert!(key(r"HKCU\Software\Made Up"));
        assert!(!key(r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion"));

        let text = root.display().to_string();
        let mut names = text.split('\\');
        let drive = names.next().unwrap().to_uppercase();
        let names: Vec<Glob> = names.map(Glob::literal).collect();
        let (mut inside, mut unusable) = (0, 0);
        for item in &mcl_cleaners::definitions().items {
            let mut paths: Vec<(&str, Dialect)> = Vec::new();
            for d in &item.detect {
                if let Detect::Path(p) = d {
                    paths.push((p, Dialect::Winapp2));
                }
            }
            for rule in &item.rules {
                if let Rule::Files(f) = rule {
                    paths.push((&f.folder, f.dialect));
                }
            }
            for x in &item.excludes {
                if let Exclude::Files { folder, .. } | Exclude::Tree { folder, .. } = x {
                    paths.push((folder, Dialect::Winapp2));
                }
            }
            for (path, dialect) in paths {
                // A path that can't be used is never opened.
                let Ok(patterns) = expand(path, &account.env, dialect) else {
                    unusable += 1;
                    continue;
                };
                for p in patterns {
                    assert!(
                        p.drive == drive && p.names.starts_with(&names),
                        "{}: {path} leads to {p:?}",
                        item.id
                    );
                    inside += 1;
                }
            }
        }
        println!("{inside} paths inside the test profile, {unusable} unusable");
        assert!(inside > 5000 && unusable < 20, "{inside}, {unusable}");
    }

    #[test]
    fn variables_from_an_environment() {
        let vars = [
            ("USERPROFILE", r"C:\Home\a"),
            ("LOCALAPPDATA", r"C:\Home\a\AppData\Local"),
            ("SYSTEMROOT", r"C:\Windows"),
            ("PROGRAMFILES", r"C:\Program Files"),
        ];
        let get = |n: &str| {
            vars.iter()
                .find(|(k, _)| *k == n)
                .map(|(_, v)| v.to_string())
        };
        let env = env_from(get, |name| {
            (name == "Personal").then(|| r"D:\Moved\Documents".to_string())
        });
        // Explorer's own place for a moved folder wins; the profile's folder otherwise.
        assert_eq!(env.get("Documents").unwrap(), [r"D:\Moved\Documents"]);
        assert_eq!(env.get("Music").unwrap(), [r"C:\Home\a\Music"]);
        // A 32-bit system: one Program Files, so one value.
        assert_eq!(env.get("ProgramFiles").unwrap(), [r"C:\Program Files"]);
        assert_eq!(env.get("ProgramFiles(x86)").unwrap(), [r"C:\Program Files"]);
        assert_eq!(
            env.get("WindowsSystem").unwrap(),
            [r"C:\Windows\System32", r"C:\Windows\SysWOW64"]
        );
        // Not in the environment: left out, never guessed.
        assert!(env.get("AppData").is_none());
        assert!(env.get("UserName").is_none());
    }

    #[test]
    fn a_test_profiles_registry_list() {
        let reg = memory_registry(
            "; keys the test profile has\n\
             HKCU\\Software\\Vendor\\App\n\
             HKLM\\SOFTWARE\\Other|InstallPath\n\
             not a key\n",
        );
        let key = |s: &str| RegKey::parse(s).unwrap();
        assert!(reg.key_exists(&key(r"HKCU\Software\Vendor\App")));
        assert!(reg.key_exists(&key(r"HKCU\Software\Vendor")));
        assert!(reg.value_exists(&key(r"HKLM\SOFTWARE\Other"), "installpath"));
        assert!(!reg.key_exists(&key(r"HKCU\Software\Elsewhere")));
    }

    #[test]
    fn switches_start_work_on_an_existing_test_profile_only() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(
            check_test_profile(Some(tmp.path())),
            Ok(tmp.path().to_path_buf())
        );
        assert!(check_test_profile(None).is_err());
        assert!(check_test_profile(Some(&tmp.path().join("misspelt"))).is_err());
        let file = tmp.path().join("a-file");
        std::fs::write(&file, b"x").unwrap();
        assert!(check_test_profile(Some(&file)).is_err());
    }

    #[test]
    fn a_test_profiles_windows_version() {
        assert_eq!(test_windows(""), WinVer(10, 0));
        assert_eq!(test_windows("6.1\n"), WinVer(6, 1));
        assert_eq!(test_windows("; Windows 8.1\n 6.3 "), WinVer(6, 3));
        assert_eq!(test_windows("eleven"), WinVer(10, 0));
    }
}
