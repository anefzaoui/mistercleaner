//! What the tweak pages (#31 to #37) ask Windows: the registry values, services and scheduled tasks
//! that the tweaks of a page name ([`mcl_tweaks::asks`]), and which Windows this is. Only reads,
//! and nothing that no tweak names.
//!
//! Registry values are read as the change engine reads them ([`Win32System`]): in full, with their
//! type, in the system's own view, and through no link key. Windows' own two links are named by
//! where they lead: `CurrentControlSet`, and the person's own classes.

use mcl_changes::{ErrorKind, RegKey, RegRoot, RegValue, StartType, SysResult, System};
use mcl_tweaks::{Ask, Edition, Fact, Facts, Tweak, Windows};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{ITaskService, TaskScheduler};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;

use super::changes::{Win32System, subkeys};

/// The answers for these tweaks. It may wait for the Task Scheduler: never on the window's thread.
pub fn facts(tweaks: &[Tweak]) -> Facts {
    let sys = Win32System::new();
    let person = super::user_sid();
    let windows = this_windows(&sys);
    let asks = mcl_tweaks::asks(tweaks, &windows);
    let mut facts = Facts::new(windows, person.clone());
    let control = control_set(&sys);
    // The Task Scheduler is asked only when a tweak names a task, and connected to once.
    let mut tasks: Option<Result<Tasks, String>> = None;
    for ask in asks {
        let fact = match &ask {
            Ask::Value(place) => match real(&place.key, control, person.as_deref()) {
                Some(key) => value(&sys, &key, &place.name),
                None => Fact::Unread("whose account this is couldn't be read".to_owned()),
            },
            Ask::Service(name) => match control {
                Some(n) => service(&sys, n, name),
                None => Fact::Unread("Windows' current control set couldn't be read".to_owned()),
            },
            Ask::Task(path) => match tasks.get_or_insert_with(Tasks::connect) {
                Ok(tasks) => tasks.enabled(path),
                Err(why) => Fact::Unread(why.clone()),
            },
        };
        facts.put(&ask, fact);
    }
    facts
}

fn hklm(path: &str) -> RegKey {
    RegKey::new(RegRoot::LocalMachine, path)
}

fn dword(v: Option<RegValue>) -> Option<u32> {
    let v = v.filter(|v| v.kind == RegValue::DWORD)?;
    Some(u32::from_le_bytes(v.data.try_into().ok()?))
}

/// The number of the control set Windows runs with (`ControlSet001`).
fn control_set(sys: &Win32System) -> Option<u32> {
    dword(sys.reg_value(&hklm(r"SYSTEM\Select"), "Current").ok()?)
}

/// `key` without a link of Windows' own on its way. None: it can't be told.
fn real(key: &RegKey, control: Option<u32>, person: Option<&str>) -> Option<RegKey> {
    let below = |start: &str| {
        let (head, rest) = key.path.split_at_checked(start.len())?;
        let fits = head.eq_ignore_ascii_case(start) && (rest.is_empty() || rest.starts_with('\\'));
        fits.then(|| rest.to_owned())
    };
    let (root, path) = match key.root {
        RegRoot::LocalMachine => match below(r"SYSTEM\CurrentControlSet") {
            Some(rest) => (key.root, format!(r"SYSTEM\ControlSet{:03}{rest}", control?)),
            None => return Some(key.clone()),
        },
        RegRoot::CurrentUser => match below(r"Software\Classes") {
            Some(rest) => (RegRoot::Users, format!("{}_Classes{rest}", person?)),
            None => return Some(key.clone()),
        },
        _ => return Some(key.clone()),
    };
    Some(RegKey::new(root, &path).in_view(key.view))
}

fn unread(what: &mcl_changes::SysError) -> Fact {
    Fact::Unread(what.to_string())
}

fn value(sys: &Win32System, key: &RegKey, name: &str) -> Fact {
    match sys.reg_value(key, name) {
        Ok(Some(v)) => Fact::Value(v),
        Ok(None) => match sys.reg_key(key) {
            Ok(Some(_)) => Fact::NoValue,
            Ok(None) => Fact::NoKey,
            Err(e) => unread(&e),
        },
        Err(e) => unread(&e),
    }
}

/// How a service starts, from its key: what the Services window shows as its startup type.
fn service(sys: &Win32System, control: u32, name: &str) -> Fact {
    let key = hklm(&format!(r"SYSTEM\ControlSet{control:03}\Services\{name}"));
    let read = || -> SysResult<Option<(Option<RegValue>, Option<RegValue>)>> {
        if sys.reg_key(&key)?.is_none() {
            return Ok(None);
        }
        let start = sys.reg_value(&key, "Start")?;
        Ok(Some((start, sys.reg_value(&key, "DelayedAutostart")?)))
    };
    match read() {
        Ok(None) => Fact::Missing,
        Ok(Some((start, delayed))) => start_type(dword(start), dword(delayed)),
        Err(e) => unread(&e),
    }
}

fn start_type(start: Option<u32>, delayed: Option<u32>) -> Fact {
    Fact::Start(match (start, delayed) {
        (Some(0), _) => StartType::Boot,
        (Some(1), _) => StartType::System,
        (Some(2), Some(1..)) => StartType::AutomaticDelayed,
        (Some(2), _) => StartType::Automatic,
        (Some(3), _) => StartType::Manual,
        (Some(4), _) => StartType::Disabled,
        _ => return Fact::Unread("its start type isn't one Windows knows".to_owned()),
    })
}

/// The Task Scheduler (taskschd.dll, as on Windows 7).
struct Tasks {
    // Before COM: it is released first.
    service: ITaskService,
    _com: super::wmi::Com,
}

impl Tasks {
    fn connect() -> Result<Tasks, String> {
        let com = super::wmi::Com::start()
            .map_err(|_| "the Task Scheduler couldn't be asked".to_owned())?;
        let none = VARIANT::default();
        // SAFETY: COM runs on this thread (`com`); the class and its interface belong together, and
        // the empty VARIANTs, which mean this PC and this account, outlive the call.
        let service = unsafe {
            CoCreateInstance::<_, ITaskService>(&TaskScheduler, None, CLSCTX_INPROC_SERVER)
                .and_then(|s| s.Connect(&none, &none, &none, &none).map(|()| s))
        };
        match service {
            Ok(service) => Ok(Tasks { service, _com: com }),
            Err(e) => Err(format!(
                "the Task Scheduler didn't answer (error {:#x})",
                e.code().0
            )),
        }
    }

    /// Whether the task `path` (`\Folder\Name`) is enabled.
    fn enabled(&self, path: &str) -> Fact {
        let (folder, name) = path.rsplit_once('\\').unwrap_or(("", path));
        let folder = if folder.is_empty() { "\\" } else { folder };
        // SAFETY: interfaces of the connected service, on the thread they were made on; the BSTRs
        // outlive the calls.
        let enabled = unsafe {
            self.service
                .GetFolder(&BSTR::from(folder))
                .and_then(|f| f.GetTask(&BSTR::from(name)))
                .and_then(|t| t.Enabled())
        };
        match enabled {
            Ok(on) => Fact::Enabled(on.as_bool()),
            Err(e) => no_task(e.code().0),
        }
    }
}

fn no_task(code: i32) -> Fact {
    match code as u32 {
        // No such file, no such path: the task or its folder isn't there.
        0x8007_0002 | 0x8007_0003 => Fact::Missing,
        code => Fact::Unread(format!(
            "the Task Scheduler refused to say (error {code:#x})"
        )),
    }
}

fn this_windows(sys: &Win32System) -> Windows {
    let edition = super::reg_string(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "EditionID");
    Windows {
        build: super::build_number(),
        edition: edition.as_deref().and_then(Edition::from_id),
        managed: in_domain() || enrolled(sys),
    }
}

/// Whether the PC is in a domain, whose policies come from there.
fn in_domain() -> bool {
    use mcl_sysinfo::os::Wmi;
    let rows = super::wmi::query(
        r"ROOT\CIMV2",
        "SELECT PartOfDomain FROM Win32_ComputerSystem",
    );
    match rows {
        Ok(rows) => rows
            .first()
            .and_then(|r| r.get("PartOfDomain"))
            .and_then(Wmi::bool)
            .unwrap_or(false),
        Err(e) => {
            tracing::warn!("Debloat: whether this PC is in a domain couldn't be read: {e:?}");
            false
        }
    }
}

/// Whether an organisation manages the PC over the internet (MDM): an enrolment with a server's
/// name, as Windows keeps them.
fn enrolled(sys: &Win32System) -> bool {
    let top = hklm(r"SOFTWARE\Microsoft\Enrollments");
    let ids = match subkeys(&top) {
        Ok(ids) => ids,
        Err(e) if e.kind == ErrorKind::NotFound => return false,
        Err(e) => {
            tracing::warn!("Debloat: the enrolments couldn't be read: {}", e.log_form());
            return false;
        }
    };
    ids.iter().any(|id| {
        let key = top.child(id);
        let text = |name: &str| sys.reg_value(&key, name).ok().flatten().map(|v| v.text());
        text("ProviderID").is_some_and(|p| p == "MS DM Server")
            && text("DiscoveryServiceFullURL").is_some_and(|u| !u.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_of_windows_own_is_named_by_where_it_leads() {
        let to = |key: RegKey, control, person| real(&key, control, person).map(|k| k.to_string());
        let hkcu = |p: &str| RegKey::new(RegRoot::CurrentUser, p);
        assert_eq!(
            to(hklm(r"System\currentcontrolset\Control\X"), Some(2), None).unwrap(),
            r"HKLM\SYSTEM\ControlSet002\Control\X"
        );
        assert_eq!(to(hklm(r"SYSTEM\CurrentControlSet\X"), None, None), None);
        assert_eq!(
            to(
                hkcu(r"Software\Classes\CLSID\{1}"),
                None,
                Some("S-1-5-21-1")
            )
            .unwrap(),
            r"HKU\S-1-5-21-1_Classes\CLSID\{1}"
        );
        assert_eq!(to(hkcu(r"Software\Classes\X"), None, None), None);
        // Only the whole name is the link.
        for key in [
            hkcu(r"Software\ClassesOther\X"),
            hkcu(r"Software\Microsoft"),
            hklm(r"SYSTEM\CurrentControlSetX\Y"),
            hklm("SO"),
        ] {
            assert_eq!(real(&key, None, None), Some(key));
        }
    }

    #[test]
    fn a_services_start_type_from_its_two_values() {
        let of = |s, d| start_type(s, d);
        assert_eq!(of(Some(2), None), Fact::Start(StartType::Automatic));
        assert_eq!(of(Some(2), Some(0)), Fact::Start(StartType::Automatic));
        assert_eq!(
            of(Some(2), Some(1)),
            Fact::Start(StartType::AutomaticDelayed)
        );
        // Left behind from when it started by itself: it says nothing any more.
        assert_eq!(of(Some(4), Some(1)), Fact::Start(StartType::Disabled));
        assert_eq!(of(Some(3), None), Fact::Start(StartType::Manual));
        assert!(matches!(of(Some(9), None), Fact::Unread(_)));
        assert!(matches!(of(None, None), Fact::Unread(_)));
    }

    #[test]
    fn a_task_that_isnt_there_is_missing_and_a_refusal_isnt() {
        assert_eq!(no_task(0x8007_0002_u32 as i32), Fact::Missing);
        assert_eq!(no_task(0x8007_0003_u32 as i32), Fact::Missing);
        assert!(matches!(no_task(0x8007_0005_u32 as i32), Fact::Unread(_)));
    }

    /// In a test machine only: what the shipped tweaks' settings are there, to compare with
    /// `reg query`, `sc qc` and `schtasks /query`.
    #[test]
    #[ignore = "reads the machine's real settings: run in a test machine"]
    fn vm_the_real_facts() {
        let tweaks = mcl_tweaks::Catalog::shipped().unwrap().tweaks;
        let facts = facts(&tweaks);
        println!("WINDOWS\t{:?}", facts.windows);
        for t in &tweaks {
            println!("TWEAK\t{}\t{:?}", t.id, mcl_tweaks::state(t, &facts));
            for d in mcl_tweaks::details(t, &facts) {
                println!("\t{}\t{}", d.place, d.now);
            }
        }
        assert!(facts.windows.build >= 7601);
    }
}
