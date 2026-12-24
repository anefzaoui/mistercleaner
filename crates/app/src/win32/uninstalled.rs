//! What the search for a program's leftovers asks this PC ([`mcl_uninstall::Pc`], #21): keys and
//! files as the Tools pages read and judge them, Windows' own folders, scheduled tasks and services.
//! Reading only, nothing outside this PC is asked, and what can't be read whole is an error, never a
//! shorter list. Every function is in shell32, ole32 or the libraries win32/programs.rs names, as
//! on Windows 7 SP1.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use mcl_changes::{NamedValue, RegKey, RegRoot, RegValue, RegView, StartType};
use mcl_uninstall::{Item, Kind, Pc, Place, Real, Service, Task, Unread};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT,
};
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonStartMenu, FOLDERID_Contacts, FOLDERID_Desktop, FOLDERID_Documents,
    FOLDERID_Downloads, FOLDERID_Favorites, FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_PublicDesktop, FOLDERID_RoamingAppData,
    FOLDERID_SavedGames, FOLDERID_SkyDrive, FOLDERID_StartMenu, FOLDERID_Videos,
    SHGetKnownFolderPath,
};
use windows_sys::core::GUID;

use super::programs::ThisPc;
use crate::appicons::is_local;
use crate::tools::startup::exact::Reader;
use crate::tools::{self, Found, Hive, MOST_ITEMS, Pc as _, Stored, lnk, local_dir, local_file};

/// The most files and folders read of one folder, and folders and tasks of Task Scheduler.
const MOST_FILES: usize = 100_000;
const MOST_TASKS: usize = 10_000;

/// A file kept online only: reading it would download it.
const AWAY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;

/// This PC, for the search for leftovers.
pub struct ThisPcsPrograms;

/// A folder of the account or of everyone, from Windows itself; none when this Windows has no such
/// folder.
fn known_folder(id: &GUID) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    let mut at: *mut u16 = std::ptr::null_mut();
    // SAFETY: `id` is a folder's id; no token: this process's account; `at` receives the path, or
    // null.
    let r = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut at) };
    let path = (r >= 0 && !at.is_null()).then(|| {
        // SAFETY: Windows gave a NUL-terminated path; it is read up to its NUL.
        let units = unsafe {
            let len = (0..).take_while(|i| *at.add(*i) != 0).count();
            std::slice::from_raw_parts(at, len)
        };
        PathBuf::from(std::ffi::OsString::from_wide(units))
    });
    // SAFETY: Windows allocated it, also when it failed (null then, which is allowed).
    unsafe { CoTaskMemFree(at.cast()) };
    path.filter(|p| p.is_absolute())
}

fn text(path: PathBuf) -> Option<String> {
    path.into_os_string().into_string().ok()
}

fn hive(key: &RegKey) -> Result<Hive, Unread> {
    match (key.root, key.view) {
        (RegRoot::LocalMachine, RegView::Native) => Ok(Hive::Machine),
        (RegRoot::LocalMachine, RegView::Bits32) => Ok(Hive::Machine32),
        (RegRoot::CurrentUser, _) => Ok(Hive::Account),
        _ => Err(Unread),
    }
}

/// `path` as Windows spells it once it is opened, for one that leads to no other computer.
fn spelled(path: &Path) -> Option<String> {
    let real = text(std::fs::canonicalize(path).ok()?)?;
    let plain = real.strip_prefix(r"\\?\")?;
    // A disk without a letter, or a share, has another form.
    is_local(Path::new(plain), &ThisPc).then(|| plain.to_owned())
}

/// Windows' numbers for a service's start, and whether an automatic one is delayed.
fn start_type(start: Option<u32>, delayed: bool) -> StartType {
    match start {
        Some(0) => StartType::Boot,
        Some(1) => StartType::System,
        Some(2) if delayed => StartType::AutomaticDelayed,
        Some(2) => StartType::Automatic,
        Some(3) => StartType::Manual,
        // Without one Windows doesn't start it.
        _ => StartType::Disabled,
    }
}

impl Pc for ThisPcsPrograms {
    fn two_views(&self) -> bool {
        ThisPc.has_32_bit_view()
    }

    fn place(&self, place: Place) -> Option<String> {
        let machine = super::machine_folders();
        text(match place {
            Place::Windows => machine.windows?,
            Place::Profile => super::profile_dir().ok()?,
            Place::ProgramFiles => machine.program_files?,
            Place::ProgramFiles32 => machine.program_files_x86?,
            Place::ProgramData => machine.program_data?,
            Place::Roaming => known_folder(&FOLDERID_RoamingAppData)?,
            Place::Local => known_folder(&FOLDERID_LocalAppData)?,
            Place::LocalLow => known_folder(&FOLDERID_LocalAppDataLow)?,
            Place::StartMenu => known_folder(&FOLDERID_StartMenu)?,
            Place::EveryonesStartMenu => known_folder(&FOLDERID_CommonStartMenu)?,
            Place::Desktop => known_folder(&FOLDERID_Desktop)?,
            Place::EveryonesDesktop => known_folder(&FOLDERID_PublicDesktop)?,
        })
    }

    fn personal(&self) -> Result<Vec<String>, Unread> {
        // Every Windows has these; the others came later, or can be missing.
        let always = [FOLDERID_Documents, FOLDERID_Pictures, FOLDERID_Desktop];
        let some = [
            FOLDERID_Music,
            FOLDERID_Videos,
            FOLDERID_Downloads,
            FOLDERID_SavedGames,
            FOLDERID_Contacts,
            FOLDERID_Favorites,
            FOLDERID_SkyDrive,
        ];
        let mut out = Vec::new();
        for id in &always {
            out.push(known_folder(id).and_then(text).ok_or(Unread)?);
        }
        out.extend(some.iter().filter_map(|id| text(known_folder(id)?)));
        out.extend(super::machine_folders().public.and_then(text));
        Ok(out)
    }

    fn expand(&self, text: &str) -> String {
        tools::variables(text, &ThisPc).unwrap_or_else(|| text.to_owned())
    }

    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        // An empty key and none look alike when they are read: the key above says which it is.
        let above = key.parent().ok_or(Unread)?;
        let name = key
            .path
            .rsplit('\\')
            .next()
            .unwrap_or_default()
            .to_lowercase();
        Ok(self.keys(&above)?.iter().any(|k| k.to_lowercase() == name))
    }

    fn keys(&self, key: &RegKey) -> Result<Vec<String>, Unread> {
        let names = ThisPc.keys(hive(key)?, &key.path).map_err(|_| Unread)?;
        // More than is read, or a name that is no valid text.
        let whole = names.len() < MOST_ITEMS && !names.iter().any(|n| n.contains('\u{FFFD}'));
        whole.then_some(names).ok_or(Unread)
    }

    fn values(&self, key: &RegKey) -> Result<Vec<NamedValue>, Unread> {
        let raw = ThisPc.raw_values(hive(key)?, &key.path);
        let raw = raw.map_err(|_| Unread)?;
        if raw.len() >= MOST_ITEMS {
            return Err(Unread);
        }
        raw.into_iter()
            .map(|v| match v.data {
                Stored::Whole { kind, data } => Ok(NamedValue {
                    name: String::from_utf16(&v.name).map_err(|_| Unread)?,
                    value: RegValue { kind, data },
                }),
                Stored::TooLong => Err(Unread),
            })
            .collect()
    }

    fn real(&self, path: &str) -> Real {
        // Each part is judged first, without following it: no link leads to another computer.
        let at = Path::new(path);
        let (found, folder) = match local_file(at, &ThisPc) {
            Found::File(file) => (file, false),
            // Its size and dates can be asked for; its content isn't.
            Found::Online => (at.to_path_buf(), false),
            Found::Folder => match local_dir(at, &ThisPc) {
                Some(dir) => (dir, true),
                // A drive's own folder.
                None => (at.to_path_buf(), true),
            },
            Found::Missing => return Real::Missing,
            _ => return Real::Unknown,
        };
        match spelled(&found) {
            Some(path) => Real::Is { path, folder },
            None => Real::Unknown,
        }
    }

    fn list(&self, folder: &str) -> Result<Vec<Item>, Unread> {
        if !is_local(Path::new(folder), &ThisPc) {
            return Err(Unread);
        }
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(_) => return Err(Unread),
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|_| Unread)?;
            // What the folder itself says of it: the file isn't opened.
            let md = entry.metadata().map_err(|_| Unread)?;
            let has = |flags| md.file_attributes() & flags != 0;
            let kind = match () {
                () if has(AWAY) => Kind::Online,
                () if has(FILE_ATTRIBUTE_REPARSE_POINT) => Kind::Link,
                () if md.is_dir() => Kind::Folder,
                () => Kind::File,
            };
            out.push(Item {
                name: entry.file_name().into_string().map_err(|_| Unread)?,
                kind,
                size: md.file_size(),
            });
            if out.len() > MOST_FILES {
                return Err(Unread);
            }
        }
        Ok(out)
    }

    fn shortcut(&self, file: &str) -> Result<Option<String>, Unread> {
        let Found::File(file) = local_file(Path::new(file), &ThisPc) else {
            return Err(Unread);
        };
        let bytes = ThisPc.read(&file, lnk::MOST_BYTES).ok_or(Unread)?;
        let shortcut = lnk::parse(&bytes, &|b| ThisPc.ansi(b));
        // One of Windows' installer names no file of its own.
        Ok(shortcut.filter(|s| !s.installer).and_then(|s| s.target))
    }

    fn tasks(&self) -> Result<Vec<Task>, Unread> {
        let mut out = Vec::new();
        super::with_com(|| read_tasks(&mut out)).map_err(|_| Unread)?;
        if out.len() >= MOST_TASKS {
            return Err(Unread);
        }
        Ok(out)
    }

    fn sees_all_tasks(&self) -> bool {
        super::is_elevated() == Some(true)
    }

    fn services(&self) -> Result<Vec<Service>, Unread> {
        let top = RegKey::new(RegRoot::LocalMachine, r"SYSTEM\CurrentControlSet\Services");
        let mut out = Vec::new();
        for name in self.keys(&top)? {
            let values = ThisPc
                .values(Hive::Machine, &top.child(&name).path)
                .map_err(|_| Unread)?;
            let find = |n: &str| {
                let v = values.iter().find(|v| v.name.eq_ignore_ascii_case(n));
                v.map(|v| &v.data)
            };
            let number = |n: &str| match find(n) {
                Some(tools::Data::Number(n)) => Some(*n),
                _ => None,
            };
            let words = |n: &str| match find(n) {
                Some(tools::Data::Text(t)) => Some(t.trim().to_owned()),
                _ => None,
            };
            // Without a file it is a driver's or a service's parts, or one Windows brings itself.
            let Some(command) = words("ImagePath").filter(|c| !c.is_empty()) else {
                continue;
            };
            // A name kept in a library (`@file,-1`) isn't looked up here.
            let shown = words("DisplayName").filter(|s| !s.is_empty() && !s.starts_with('@'));
            out.push(Service {
                shown: shown.unwrap_or_else(|| name.clone()),
                command,
                // Kernel and file system drivers; one of no known kind counts as one.
                driver: number("Type").is_none_or(|t| t & 0x0F != 0),
                start: start_type(number("Start"), number("DelayedAutostart") == Some(1)),
                name,
            });
        }
        Ok(out)
    }
}

/// Every task Task Scheduler shows this account, hidden ones too. What is read is copied as plain text:
/// nothing of COM's leaves.
fn read_tasks(out: &mut Vec<Task>) -> windows::core::Result<()> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::TaskScheduler::{
        IRegisteredTask, ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TaskScheduler,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::core::BSTR;

    let empty = VARIANT::default();
    // SAFETY: COM is started by the caller; no server, user or password means this PC and this
    // account.
    let service: ITaskService = unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&empty, &empty, &empty, &empty)?;
        service
    };
    // SAFETY: a COM call on a live interface, with a text that outlives it.
    let mut folders: Vec<ITaskFolder> = vec![unsafe { service.GetFolder(&BSTR::from("\\")) }?];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        seen += 1;
        // SAFETY: calls on live interfaces; an index is a number, counted from 1.
        unsafe {
            let below = folder.GetFolders(0)?;
            for i in 1..=below.Count()? {
                folders.push(below.get_Item(&VARIANT::from(i))?);
            }
            let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
            for i in 1..=tasks.Count()? {
                let task: IRegisteredTask = tasks.get_Item(&VARIANT::from(i))?;
                out.push(Task {
                    path: task.Path()?.to_string(),
                    on: task.Enabled()?.as_bool(),
                    // One whose definition can't be read starts something nobody knows.
                    starts: task_starts(&task).unwrap_or_else(|_| vec![None]),
                });
            }
        }
        if out.len() >= MOST_TASKS || seen + folders.len() >= MOST_TASKS {
            // Told as unread by the caller.
            out.resize(
                MOST_TASKS,
                Task {
                    path: String::new(),
                    on: false,
                    starts: Vec::new(),
                },
            );
            break;
        }
    }
    Ok(())
}

/// The command line of each action of `task`; none for one that starts no program.
fn task_starts(
    task: &windows::Win32::System::TaskScheduler::IRegisteredTask,
) -> windows::core::Result<Vec<Option<String>>> {
    use windows::Win32::System::TaskScheduler::{IExecAction, TASK_ACTION_EXEC, TASK_ACTION_TYPE};
    use windows::core::{BSTR, Interface};
    let mut out = Vec::new();
    // SAFETY: COM is started by the caller; calls on live interfaces; what receives an answer is a
    // local that outlives its call, and an index is counted from 1.
    unsafe {
        let actions = task.Definition()?.Actions()?;
        let mut count = 0;
        actions.Count(&mut count)?;
        for i in 1..=count {
            let action = actions.get_Item(i)?;
            let mut kind = TASK_ACTION_TYPE::default();
            action.Type(&mut kind)?;
            if kind != TASK_ACTION_EXEC {
                out.push(None);
                continue;
            }
            let action: IExecAction = action.cast()?;
            let (mut path, mut arguments) = (BSTR::new(), BSTR::new());
            action.Path(&mut path)?;
            action.Arguments(&mut arguments)?;
            out.push(Some(command_line(
                &path.to_string(),
                &arguments.to_string(),
            )));
        }
    }
    Ok(out)
}

/// A task keeps its program and arguments apart, the program with or without quotes.
fn command_line(path: &str, arguments: &str) -> String {
    let path = path.trim().trim_matches('"');
    format!("\"{path}\" {arguments}").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{junction, scratch};
    use super::*;

    const HERE: ThisPcsPrograms = ThisPcsPrograms;

    #[test]
    fn a_folder_is_listed_as_it_is() {
        let dir = scratch();
        let at = spelled(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join("In")).unwrap();
        std::fs::write(dir.path().join("a.log"), "12345").unwrap();
        junction(&dir.path().join("Link"), &dir.path().join("In"));
        let mut items = HERE.list(&at).unwrap();
        items.sort_by(|a, b| a.name.cmp(&b.name));
        let kinds: Vec<_> = items.iter().map(|i| (i.name.as_str(), i.kind)).collect();
        let all = [
            ("In", Kind::Folder),
            ("Link", Kind::Link),
            ("a.log", Kind::File),
        ];
        assert_eq!(kinds, all);
        assert_eq!(items[2].size, 5);
        assert_eq!(HERE.list(&format!(r"{at}\gone")), Ok(Vec::new()));
        assert_eq!(HERE.list(r"\\localhost\none"), Err(Unread), "never asked");
    }

    #[test]
    fn a_path_is_what_windows_calls_it() {
        let dir = scratch();
        let at = spelled(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join("In")).unwrap();
        std::fs::write(dir.path().join(r"In\File.log"), "1").unwrap();
        junction(&dir.path().join("Link"), &dir.path().join("In"));
        let is = |path: String, folder| Real::Is { path, folder };
        let file = format!(r"{at}\In\File.log");
        assert_eq!(
            HERE.real(&format!(r"{at}\IN\file.LOG")),
            is(file.clone(), false)
        );
        assert_eq!(HERE.real(&format!(r"{at}\Link\file.log")), is(file, false));
        assert_eq!(
            HERE.real(&format!(r"{at}\Link")),
            is(format!(r"{at}\In"), true)
        );
        assert_eq!(HERE.real(&format!(r"{at}\gone")), Real::Missing);
        assert_eq!(HERE.real(r"\\localhost\none"), Real::Unknown);
    }

    #[test]
    fn other_keys_than_the_searched_ones_arent_read() {
        for root in [RegRoot::Users, RegRoot::ClassesRoot, RegRoot::CurrentConfig] {
            assert_eq!(HERE.keys(&RegKey::new(root, "Software")), Err(Unread));
        }
    }

    #[test]
    fn small_answers() {
        assert_eq!(command_line(r#" "C:\a b\c.exe" "#, ""), r#""C:\a b\c.exe""#);
        assert_eq!(
            command_line(r"C:\a b\c.exe", "/x y"),
            r#""C:\a b\c.exe" /x y"#
        );
        assert_eq!(start_type(Some(2), true), StartType::AutomaticDelayed);
        assert_eq!(start_type(Some(3), true), StartType::Manual);
        assert_eq!(start_type(None, false), StartType::Disabled);
        let windows = HERE.place(Place::Windows).unwrap();
        assert!(matches!(HERE.real(&windows), Real::Is { folder: true, .. }));
    }

    /// In a test machine: what is seen around one program, a line each. `MCL_LEFTOVERS_OF` is its
    /// entry's name in the computer's list, `MCL_LEFTOVERS_WAIT` a file that is made once its
    /// uninstaller has ended.
    #[test]
    #[ignore = "reads this PC's programs: in a test machine only"]
    fn vm_what_a_program_leaves() {
        let set = |name: &str| std::env::var(name).unwrap_or_default();
        assert_eq!(set("MCL_TEST_MACHINE"), "1", "only in a test machine");
        let list = RegKey::new(RegRoot::LocalMachine, mcl_uninstall::UNINSTALL);
        let entry = list.child(&set("MCL_LEFTOVERS_OF"));
        let seen = mcl_uninstall::before(&HERE, &entry, &|| true).unwrap();
        println!("BEFORE\t{}\t{:?}", seen.name(), seen.folder());
        let ended = PathBuf::from(set("MCL_LEFTOVERS_WAIT"));
        while !ended.exists() {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        let found = mcl_uninstall::after(&HERE, &seen, &|| true).unwrap();
        for l in &found.leftovers {
            let (kind, place) = (l.what.kind(), l.what.place());
            println!("LEFT\t{}\t{kind}\t{place}\t{}", l.level().word(), l.why());
        }
        println!("STAYS\t{:?}\nUNREAD\t{:?}", found.left, found.unread);
        println!("LIMITS\t{:?}", found.limits());
    }
}
