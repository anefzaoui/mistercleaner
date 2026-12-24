//! What Tools > Startup's other lists ask this PC (#22): Task Scheduler's tasks, the service
//! manager's services, and a text in a file's resources. Everything is read only: tasks are read as
//! their XML, services are opened for their settings alone, a file with a text is mapped as data, so
//! none of its code runs. Every function is in advapi32, kernel32, ole32, oleaut32 or user32 as on
//! Windows 7 SP1.

use std::path::Path;
use std::ptr::{null, null_mut};

use mcl_startup::services::{self, Settings};
use mcl_startup::tasks::{self, MOST_TASKS, MOST_XML};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_MARKED_FOR_DELETE, FreeLibrary, GetLastError,
};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_AS_DATAFILE, LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, ENUM_SERVICE_STATUS_PROCESSW, EnumServicesStatusExW, OpenSCManagerW,
    OpenServiceW, QUERY_SERVICE_CONFIGW, QueryServiceConfig2W, QueryServiceConfigW,
    SC_ENUM_PROCESS_INFO, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_ENUMERATE_SERVICE,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_TRIGGER_INFO,
    SERVICE_DELAYED_AUTO_START_INFO, SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_STATE_ALL,
    SERVICE_TRIGGER_INFO, SERVICE_WIN32,
};
use windows_sys::Win32::UI::WindowsAndMessaging::LoadStringW;

use super::programs::ThisPc;
use super::{wide, with_com};
use crate::tools::{Data, Hive, Pc};

/// The most folders of tasks read.
const MOST_FOLDERS: usize = 5000;

/// Every task Task Scheduler shows this account, hidden ones too.
pub fn tasks() -> Result<tasks::Found, String> {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::System::TaskScheduler::{
        ITaskFolder, ITaskService, TASK_ENUM_HIDDEN, TaskScheduler,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::core::BSTR;

    let mut out = tasks::Found {
        only_allowed: super::is_elevated() != Some(true),
        ..tasks::Found::default()
    };
    let found = &mut out;
    // What is read is copied into `found` as plain text: nothing of COM's leaves (`with_com`).
    with_com(|| {
        let empty = VARIANT::default();
        // SAFETY: COM is started; no server, user or password means this PC and this account.
        let service: ITaskService = unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            service.Connect(&empty, &empty, &empty, &empty)?;
            service
        };
        // SAFETY: a COM call on a live interface, with a text that outlives it.
        let mut folders: Vec<ITaskFolder> = vec![unsafe { service.GetFolder(&BSTR::from("\\")) }?];
        let mut seen = 0;
        while let Some(folder) = folders.pop() {
            seen += 1;
            // SAFETY: as above.
            let path = unsafe { folder.Path() }
                .map(|p| p.to_string())
                .unwrap_or_default();
            if read_folder(&folder, TASK_ENUM_HIDDEN.0, found).is_err() {
                found.refused.push(path.clone());
            }
            // SAFETY: as above; an index is a number, counted from 1.
            let below = unsafe {
                folder.GetFolders(0).and_then(|all| {
                    for i in 1..=all.Count()? {
                        if seen + folders.len() >= MOST_FOLDERS {
                            found.cut = true;
                            break;
                        }
                        folders.push(all.get_Item(&VARIANT::from(i))?);
                    }
                    Ok(())
                })
            };
            if below.is_err() && found.refused.last() != Some(&path) {
                found.refused.push(path);
            }
            if found.tasks.len() >= MOST_TASKS {
                found.cut = true;
                break;
            }
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The tasks directly in `folder`. A task that Windows gives nothing of is counted.
fn read_folder(
    folder: &windows::Win32::System::TaskScheduler::ITaskFolder,
    flags: i32,
    found: &mut tasks::Found,
) -> windows::core::Result<()> {
    use windows::Win32::System::Variant::VARIANT;
    // SAFETY: COM is started by the caller; calls on live interfaces, each argument outlives its
    // call, and an index is a number, counted from 1.
    unsafe {
        let all = folder.GetTasks(flags)?;
        for i in 1..=all.Count()? {
            if found.tasks.len() >= MOST_TASKS {
                return Ok(());
            }
            let Some((task, path)) = all
                .get_Item(&VARIANT::from(i))
                .and_then(|t| t.Path().map(|p| (t, p.to_string())))
                .ok()
                .filter(|(_, p)| !p.is_empty())
            else {
                found.nameless += 1;
                continue;
            };
            // A definition too long to be read is told as damaged, not copied.
            let xml = task.Xml().ok().map(|x| match x.len() <= MOST_XML {
                true => x.to_string(),
                false => String::new(),
            });
            found.tasks.push(tasks::Given {
                path,
                enabled: task.Enabled().ok().map(|on| on.as_bool()),
                xml,
            });
        }
    }
    Ok(())
}

/// A handle of the service manager, closed when dropped.
struct Service(SC_HANDLE);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: a handle the service manager gave, closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn last_error() -> u32 {
    // SAFETY: takes nothing, reads this thread's last error.
    unsafe { GetLastError() }
}

/// A NUL-terminated text of Windows'; none when there is none.
///
/// # Safety
/// `p` is null, or points to a NUL-terminated text that lives through the call.
unsafe fn text(p: *const u16) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let mut n = 0;
    // SAFETY: up to and with its NUL, the text can be read.
    let units = unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        std::slice::from_raw_parts(p, n)
    };
    Some(String::from_utf16_lossy(units))
}

/// Room for an answer of the service manager, aligned for each of its structures.
type Room = Vec<u64>;

/// Every service of this PC, drivers left out.
pub fn services() -> Result<services::Found, String> {
    // SAFETY: this PC's own service manager, asked only to connect and to list.
    let manager = unsafe {
        OpenSCManagerW(
            null(),
            null(),
            SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE,
        )
    };
    if manager.is_null() {
        return Err(format!("the service manager: error {}", last_error()));
    }
    let manager = Service(manager);
    let mut out = services::Found::default();
    let mut resume = 0u32;
    let mut room: Room = vec![0; 8 * 1024];
    // Each round gives as many as fit; a real PC needs one or two.
    for _ in 0..1000 {
        let (mut needed, mut count) = (0u32, 0u32);
        let size = (room.len() * 8) as u32;
        // SAFETY: an open handle; `room` holds `size` bytes, aligned for the structure.
        let ok = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                room.as_mut_ptr().cast(),
                size,
                &mut needed,
                &mut count,
                &mut resume,
                null(),
            )
        };
        let error = if ok == 0 { last_error() } else { 0 };
        if error != 0 && error != ERROR_MORE_DATA {
            return Err(format!("the list of services: error {error}"));
        }
        // SAFETY: Windows filled `count` structures at the start of `room`.
        let these = unsafe {
            std::slice::from_raw_parts(
                room.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for s in these {
            if out.services.len() >= services::MOST_SERVICES {
                out.cut = true;
                return Ok(out);
            }
            // SAFETY: texts in `room`, which stays as it is for this round.
            let (key, display) = unsafe { (text(s.lpServiceName), text(s.lpDisplayName)) };
            let Some(key) = key.filter(|k| !k.is_empty()) else {
                continue;
            };
            let (settings, marked) = settings(&manager, &key);
            out.services.push(services::Given {
                deleted: marked || is_marked(&key),
                key,
                display,
                kind: s.ServiceStatusProcess.dwServiceType,
                running: s.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING,
                settings,
            });
        }
        if error == 0 {
            return Ok(out);
        }
        if count == 0 {
            // Not even one fitted: `needed` says how much is left.
            room.resize((needed as usize / 8 + 1).max(room.len() * 2), 0);
        }
    }
    Err("the list of services didn't end".into())
}

fn service_key(key: &str) -> String {
    format!(r"SYSTEM\CurrentControlSet\Services\{key}")
}

/// Whether the service manager has marked the service for deletion, as it keeps it in the
/// service's key until nothing uses the service any more.
fn is_marked(key: &str) -> bool {
    let values = ThisPc.values(Hive::Machine, &service_key(key));
    values.unwrap_or_default().iter().any(|v| {
        v.name.eq_ignore_ascii_case("DeleteFlag") && matches!(v.data, Data::Number(n) if n != 0)
    })
}

/// The library `svchost` loads for the service: in its `Parameters`, for old ones in its own key.
fn library(key: &str) -> Option<String> {
    let own = service_key(key);
    [format!(r"{own}\Parameters"), own].iter().find_map(|k| {
        let values = ThisPc.values(Hive::Machine, k).ok()?;
        values.into_iter().find_map(|v| match v.data {
            Data::Text(t) if v.name.eq_ignore_ascii_case("ServiceDll") && !t.trim().is_empty() => {
                Some(t)
            }
            _ => None,
        })
    })
}

/// A service's settings, and whether the service manager says that it is marked for deletion.
fn settings(manager: &Service, key: &str) -> (Settings, bool) {
    let refused = |error| match error {
        ERROR_ACCESS_DENIED => (Settings::Refused, false),
        ERROR_SERVICE_DOES_NOT_EXIST => (Settings::Gone, false),
        ERROR_SERVICE_MARKED_FOR_DELETE => (Settings::Unread, true),
        _ => (Settings::Unread, false),
    };
    let name = wide(key);
    // SAFETY: an open manager and a NUL-terminated name; opened for its settings only.
    let service = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_CONFIG) };
    if service.is_null() {
        return refused(last_error());
    }
    let service = Service(service);
    let mut room: Room = vec![0; 1024];
    for _ in 0..4 {
        let mut needed = 0u32;
        // SAFETY: an open service; `room` holds as many bytes as told, aligned.
        let ok = unsafe {
            QueryServiceConfigW(
                service.0,
                room.as_mut_ptr().cast(),
                (room.len() * 8) as u32,
                &mut needed,
            )
        };
        if ok == 0 {
            match last_error() {
                ERROR_INSUFFICIENT_BUFFER => {
                    room.resize(needed as usize / 8 + 1, 0);
                    continue;
                }
                e => return refused(e),
            }
        }
        // SAFETY: Windows filled the structure at the start of `room`; its text lives there.
        let (start, path) = unsafe {
            let c = &*room.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            (c.dwStartType, text(c.lpBinaryPathName))
        };
        return (
            Settings::Are {
                start,
                delayed: more(&service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, |room| {
                    // SAFETY: Windows filled this structure at the start of `room`.
                    unsafe { &*room.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>() }
                        .fDelayedAutostart
                        != 0
                }),
                triggered: more(&service, SERVICE_CONFIG_TRIGGER_INFO, |room| {
                    // SAFETY: as above.
                    unsafe { &*room.as_ptr().cast::<SERVICE_TRIGGER_INFO>() }.cTriggers > 0
                }),
                path: path.unwrap_or_default(),
                library: library(key),
            },
            false,
        );
    }
    (Settings::Unread, false)
}

/// What one more question about a service says; no when it isn't answered.
fn more(service: &Service, what: u32, read: impl Fn(&Room) -> bool) -> bool {
    let mut room: Room = vec![0; 1024];
    for _ in 0..4 {
        let mut needed = 0u32;
        // SAFETY: an open service; `room` holds as many bytes as told, aligned.
        let ok = unsafe {
            QueryServiceConfig2W(
                service.0,
                what,
                room.as_mut_ptr().cast(),
                (room.len() * 8) as u32,
                &mut needed,
            )
        };
        if ok != 0 {
            return read(&room);
        }
        if last_error() != ERROR_INSUFFICIENT_BUFFER {
            return false;
        }
        room.resize(needed as usize / 8 + 1, 0);
    }
    false
}

/// Text number `id` in the resources of the file at `path`, in this account's language. The file
/// is mapped as data: nothing in it runs, and nothing is remembered of it.
pub fn resource_text(path: &Path, id: u32) -> Option<String> {
    let mut path = super::wide_os(super::programs::asked_as(path).as_os_str());
    path.push(0);
    let as_data = LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE;
    // SAFETY: a NUL-terminated whole path; mapped as data, freed below.
    let file = unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), as_data) };
    if file.is_null() {
        return None;
    }
    let mut out = [0u16; 1024];
    // SAFETY: a mapped file, and room for as many characters as told.
    let n = unsafe { LoadStringW(file, id, out.as_mut_ptr(), out.len() as i32) };
    // SAFETY: mapped above, used no more.
    unsafe { FreeLibrary(file) };
    let n = usize::try_from(n).ok().filter(|n| *n > 0)?;
    Some(String::from_utf16_lossy(&out[..n.min(out.len())]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_such_a_text_gives_none() {
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().join("text.dll");
        std::fs::write(&other, "no library").unwrap();
        assert_eq!(resource_text(&other, 1), None);
        assert_eq!(resource_text(&folder.path().join("gone.dll"), 1), None);
    }

    /// GitHub's own Windows machines are nobody's PC: the real questions are asked there. On any
    /// other PC nothing is read, and the test says so.
    #[test]
    fn the_real_answers_are_read_on_a_machine_of_ci() {
        if std::env::var_os("CI").is_none() {
            println!("not checked here: it would read this PC's tasks and services");
            return;
        }
        let tasks = tasks().unwrap();
        let read = tasks.tasks.iter().filter(|t| t.xml.is_some()).count();
        println!(
            "{} tasks, {read} definitions, {} without a name, refused: {:?}",
            tasks.tasks.len(),
            tasks.nameless,
            tasks.refused
        );
        let windows = r"\Microsoft\Windows\";
        assert!(tasks.tasks.iter().any(|t| t.path.starts_with(windows)));
        assert!(read > 0 && tasks.tasks.iter().any(|t| t.enabled == Some(true)));

        let services = services().unwrap().services;
        let log = services
            .iter()
            .find(|s| s.key.eq_ignore_ascii_case("EventLog"));
        let log = log.expect("every Windows has its event log");
        assert!(log.running && !log.deleted, "{log:?}");
        assert!(
            matches!(&log.settings, Settings::Are { start: 2, library: Some(l), .. }
                if l.to_lowercase().ends_with(".dll")),
            "{log:?}"
        );
        // "Desktop", in the language of that Windows.
        let shell = crate::win32::system_dir()
            .unwrap()
            .join(r"System32\shell32.dll");
        assert!(resource_text(&shell, 21_769).is_some());
        assert_eq!(resource_text(&shell, 65_000), None);

        for (what, rows) in crate::tools::startup::more::everything() {
            println!("{what}: {} rows", rows.len());
            assert!(!rows.is_empty(), "{what}");
        }
    }

    /// For a test machine only: the whole of what the three lists read there, printed to compare
    /// with Task Scheduler, Services and the menus themselves.
    #[test]
    #[ignore = "lists the PC it runs on: only in a test machine"]
    fn vm_the_real_lists() {
        for (what, rows) in crate::tools::startup::more::everything() {
            println!("== {what}");
            for row in rows {
                println!("{row}");
            }
        }
    }
}
