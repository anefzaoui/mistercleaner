//! Services, for the change engine: read, their start type set and put on the disk, started and
//! stopped, all through Windows' service manager. Only a stopping or starting service is waited for.

use std::time::{Duration, Instant};

use mcl_changes::{
    ErrorKind, RegKey, RegRoot, RegValue, ServiceInfo, StartType, Stays, SysError, SysResult,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DEPENDENT_SERVICES_RUNNING, ERROR_INSUFFICIENT_BUFFER,
    ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, ERROR_SERVICE_ALREADY_RUNNING,
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE, GetLastError,
};
use windows_sys::Win32::System::Services::*;

use super::{flush_key, invalid, last_error, not_found, open_key, query_value, win_error};

/// How long a service may take to start or to stop.
const LONGEST: Duration = Duration::from_secs(60);
/// Between two looks at it.
const PAUSE: Duration = Duration::from_millis(250);

/// A handle of the service manager, closed when dropped.
struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle the service manager gave, closed once.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// A service's own name as Windows takes one: never a path, never longer than 256 characters.
fn checked(service: &str) -> SysResult<()> {
    let bad = |c: char| c.is_control() || matches!(c, '/' | '\\');
    if service.is_empty() || service.encode_utf16().count() > 256 || service.contains(bad) {
        return Err(invalid("not a service's name"));
    }
    Ok(())
}

/// The service opened for `access`; none when there is no such service.
fn open(service: &str, access: u32) -> SysResult<Option<Handle>> {
    checked(service)?;
    // SAFETY: this PC's service manager, asked only to connect.
    let manager = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if manager.is_null() {
        return Err(last_error("the service manager couldn't be asked"));
    }
    let manager = Handle(manager);
    let name = super::super::wide(service);
    // SAFETY: an open manager and a NUL-terminated name.
    let h = unsafe { OpenServiceW(manager.0, name.as_ptr(), access) };
    if !h.is_null() {
        return Ok(Some(Handle(h)));
    }
    // SAFETY: reads this thread's last error.
    match unsafe { GetLastError() } {
        ERROR_SERVICE_DOES_NOT_EXIST => Ok(None),
        code => Err(win_error(code, "the service couldn't be opened")),
    }
}

fn needed(service: &str, access: u32) -> SysResult<Handle> {
    open(service, access)?.ok_or_else(|| not_found("the service"))
}

/// Its type and its start type, without the delay.
fn config(h: &Handle) -> SysResult<(u32, u32)> {
    // Windows never needs more than 8 KB. In numbers of 8 bytes, as the structure is aligned so.
    let mut room = vec![0u64; 1024];
    let mut size = 0;
    // SAFETY: an open service, and `room` with its size in bytes.
    let ok = unsafe {
        QueryServiceConfigW(
            h.0,
            room.as_mut_ptr().cast(),
            (room.len() * 8) as u32,
            &mut size,
        )
    };
    if ok == 0 {
        return Err(last_error("the service couldn't be read"));
    }
    // SAFETY: the call filled the structure at the start of `room`, which is aligned for it.
    let config = unsafe { &*room.as_ptr().cast::<QUERY_SERVICE_CONFIGW>() };
    Ok((config.dwServiceType, config.dwStartType))
}

/// One number of the service's further settings; `None` where this Windows doesn't know it.
fn setting(h: &Handle, level: SERVICE_CONFIG) -> SysResult<Option<u32>> {
    let (mut number, mut size) = (0u32, 0);
    // SAFETY: an open service; both settings asked for here are one 32-bit number.
    let ok = unsafe {
        QueryServiceConfig2W(
            h.0,
            level,
            std::ptr::from_mut(&mut number).cast(),
            4,
            &mut size,
        )
    };
    if ok != 0 {
        return Ok(Some(number));
    }
    // SAFETY: reads this thread's last error.
    match unsafe { GetLastError() } {
        ERROR_INVALID_LEVEL | ERROR_INVALID_PARAMETER => Ok(None),
        code => Err(win_error(code, "the service's settings couldn't be read")),
    }
}

fn status(h: &Handle) -> SysResult<SERVICE_STATUS_PROCESS> {
    // SAFETY: plain data, zero is valid.
    let mut status: SERVICE_STATUS_PROCESS = unsafe { std::mem::zeroed() };
    let mut size = 0;
    // SAFETY: an open service and room for its status.
    let ok = unsafe {
        QueryServiceStatusEx(
            h.0,
            SC_STATUS_PROCESS_INFO,
            std::ptr::from_mut(&mut status).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut size,
        )
    };
    match ok {
        0 => Err(last_error("the service's state couldn't be read")),
        _ => Ok(status),
    }
}

/// The names of the running services that need this one.
fn needed_by(h: &Handle) -> SysResult<Vec<String>> {
    let mut room = vec![0u64; 512];
    // The list can grow between two calls.
    for _ in 0..8 {
        let (mut size, mut count) = (0, 0);
        // SAFETY: an open service, and `room` with its size in bytes.
        let ok = unsafe {
            EnumDependentServicesW(
                h.0,
                SERVICE_ACTIVE,
                room.as_mut_ptr().cast(),
                (room.len() * 8) as u32,
                &mut size,
                &mut count,
            )
        };
        if ok != 0 {
            let first = room.as_ptr().cast::<ENUM_SERVICE_STATUSW>();
            return Ok((0..count as usize)
                .map(|i| {
                    // SAFETY: the call wrote `count` entries, each with a NUL-terminated name in
                    // `room`, which is aligned for them.
                    unsafe { text((*first.add(i)).lpServiceName) }
                })
                .collect());
        }
        // SAFETY: reads this thread's last error.
        match unsafe { GetLastError() } {
            ERROR_MORE_DATA | ERROR_INSUFFICIENT_BUFFER => {
                room = vec![0u64; (size as usize).div_ceil(8) + 128];
            }
            code => return Err(win_error(code, "who needs the service couldn't be read")),
        }
    }
    Err(SysError::new(
        ErrorKind::Other,
        "who needs the service keeps changing",
    ))
}

/// The text at `p`.
///
/// # Safety
/// `p` is a NUL-terminated text that outlives the call.
unsafe fn text(p: *const u16) -> String {
    let mut n = 0;
    // SAFETY: every character up to the NUL is there, as the caller says.
    let chars = unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        std::slice::from_raw_parts(p, n)
    };
    String::from_utf16_lossy(chars)
}

/// The start type that Windows' number and delay say.
fn start_type(number: u32, delayed: bool) -> SysResult<StartType> {
    Ok(match number {
        SERVICE_BOOT_START => StartType::Boot,
        SERVICE_SYSTEM_START => StartType::System,
        SERVICE_AUTO_START if delayed => StartType::AutomaticDelayed,
        SERVICE_AUTO_START => StartType::Automatic,
        SERVICE_DEMAND_START => StartType::Manual,
        SERVICE_DISABLED => StartType::Disabled,
        _ => return Err(SysError::new(ErrorKind::Other, "an unknown start type")),
    })
}

/// Windows' number for a start type a service (no driver) can have, and whether it is delayed.
fn number_of(start: StartType) -> SysResult<(u32, bool)> {
    Ok(match start {
        StartType::Automatic => (SERVICE_AUTO_START, false),
        StartType::AutomaticDelayed => (SERVICE_AUTO_START, true),
        StartType::Manual => (SERVICE_DEMAND_START, false),
        StartType::Disabled => (SERVICE_DISABLED, false),
        StartType::Boot | StartType::System => {
            return Err(invalid("only a driver starts with Windows itself"));
        }
    })
}

fn start_of(h: &Handle) -> SysResult<(u32, StartType)> {
    let (kind, number) = config(h)?;
    let delayed = number == SERVICE_AUTO_START
        && setting(h, SERVICE_CONFIG_DELAYED_AUTO_START_INFO)?.is_some_and(|d| d != 0);
    Ok((kind, start_type(number, delayed)?))
}

/// The service's key in the control set this Windows started with, its real name: the engine's calls
/// follow no link, and `CurrentControlSet` is one.
fn key_of(service: &str) -> SysResult<RegKey> {
    checked(service)?;
    let select = RegKey::new(RegRoot::LocalMachine, r"SYSTEM\Select");
    let set = number(&select, "Current")?
        .filter(|n| (1..=999).contains(n))
        .ok_or_else(|| SysError::new(ErrorKind::Other, "which control set is used isn't known"))?;
    let path = format!(r"SYSTEM\ControlSet{set:03}\Services\{service}");
    Ok(RegKey::new(RegRoot::LocalMachine, &path))
}

/// A `REG_DWORD` of `key`; none when it, or the key, is missing.
fn number(key: &RegKey, name: &str) -> SysResult<Option<u32>> {
    let Some(h) = open_key(key, 0)? else {
        return Ok(None);
    };
    Ok(match query_value(&h, name)? {
        Some(RegValue { kind: 4, data }) => {
            <[u8; 4]>::try_from(&data[..]).ok().map(u32::from_le_bytes)
        }
        _ => None,
    })
}

pub(super) fn read(service: &str) -> SysResult<Option<ServiceInfo>> {
    let look = SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS;
    let Some(h) = open(service, look)? else {
        return Ok(None);
    };
    let (kind, start) = start_of(&h)?;
    let now = status(&h)?;
    let running =
        now.dwCurrentState != SERVICE_STOPPED && now.dwCurrentState != SERVICE_STOP_PENDING;
    // The bit of a service made for each account, with or without the one of a copy in use.
    const PER_USER: u32 = 0x40;
    let stays = if kind & SERVICE_DRIVER != 0 {
        Some(Stays::Driver)
    } else if kind & PER_USER != 0 {
        Some(Stays::PerUser)
    } else if number(&key_of(service)?, "DeleteFlag")?.is_some_and(|flag| flag != 0) {
        Some(Stays::Deleted)
    } else if !may_change(service, &h)? {
        Some(Stays::Protected)
    } else {
        None
    };
    Ok(Some(ServiceInfo {
        start,
        running,
        between: !matches!(now.dwCurrentState, SERVICE_RUNNING | SERVICE_STOPPED),
        stoppable: now.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
        needed_by: if running { needed_by(&h)? } else { Vec::new() },
        stays,
    }))
}

/// Whether Windows lets this process change the service: asked by opening it for that, with nothing
/// changed. One with a launch protection refuses only the change itself, so that is asked too.
fn may_change(service: &str, h: &Handle) -> SysResult<bool> {
    if setting(h, SERVICE_CONFIG_LAUNCH_PROTECTED)?.is_some_and(|p| p != 0) {
        return Ok(false);
    }
    match open(
        service,
        SERVICE_CHANGE_CONFIG | SERVICE_START | SERVICE_STOP,
    ) {
        Ok(h) => Ok(h.is_some()),
        Err(e) if e.code == Some(i64::from(ERROR_ACCESS_DENIED)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Sets the type alone.
fn set_number(h: &Handle, number: u32) -> SysResult<()> {
    let same = std::ptr::null();
    // SAFETY: an open service; everything but the start type stays as it is.
    let ok = unsafe {
        ChangeServiceConfigW(
            h.0,
            SERVICE_NO_CHANGE,
            number,
            SERVICE_NO_CHANGE,
            same,
            same,
            std::ptr::null_mut(),
            same,
            same,
            same,
            same,
        )
    };
    match ok {
        0 => Err(last_error("the start type couldn't be set")),
        _ => Ok(()),
    }
}

pub(super) fn set_start(service: &str, start: StartType) -> SysResult<()> {
    let (number, delayed) = number_of(start)?;
    let h = needed(service, SERVICE_QUERY_CONFIG | SERVICE_CHANGE_CONFIG)?;
    let (_, before) = config(&h)?;
    set_number(&h, number)?;
    if number != SERVICE_AUTO_START {
        return Ok(());
    }
    let delay = SERVICE_DELAYED_AUTO_START_INFO {
        fDelayedAutostart: i32::from(delayed),
    };
    // SAFETY: an open service and the structure this level takes.
    let ok = unsafe {
        ChangeServiceConfig2W(
            h.0,
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            std::ptr::from_ref(&delay).cast(),
        )
    };
    if ok != 0 {
        return Ok(());
    }
    let error = last_error("the delay of its start couldn't be set");
    if let Err(e) = set_number(&h, before) {
        tracing::warn!(error = %e.log_form(), "a start type set in part couldn't be taken back");
    }
    Err(error)
}

pub(super) fn on_disk(service: &str, start: StartType) -> SysResult<()> {
    let key = key_of(service)?;
    flush_key(&key)?;
    // What the key itself says, not the service manager's memory.
    let there = number(&key, "Start")?
        .ok_or_else(|| SysError::new(ErrorKind::Other, "the service has no start type"))?;
    let delayed = number(&key, "DelayedAutostart")?.is_some_and(|d| d != 0);
    if start_type(there, delayed)? != start {
        let why = "another start type is on the disk";
        return Err(SysError::new(ErrorKind::Other, why));
    }
    Ok(())
}

pub(super) fn set_running(service: &str, run: bool) -> SysResult<()> {
    let h = needed(service, SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP)?;
    let wanted = if run {
        SERVICE_RUNNING
    } else {
        SERVICE_STOPPED
    };
    if status(&h)?.dwCurrentState == wanted {
        return Ok(());
    }
    // SAFETY: an open service; no arguments for its start, room for the answer to its stop.
    let ok = unsafe {
        if run {
            StartServiceW(h.0, 0, std::ptr::null())
        } else {
            let mut answer: SERVICE_STATUS = std::mem::zeroed();
            ControlService(h.0, SERVICE_CONTROL_STOP, &mut answer)
        }
    };
    if ok == 0 {
        let (what, so_already) = match run {
            true => (
                "the service couldn't be started",
                ERROR_SERVICE_ALREADY_RUNNING,
            ),
            false => ("the service couldn't be stopped", ERROR_SERVICE_NOT_ACTIVE),
        };
        // SAFETY: reads this thread's last error.
        match unsafe { GetLastError() } {
            code if code == so_already => {}
            ERROR_DEPENDENT_SERVICES_RUNNING => {
                let why = "other services that run need it";
                return Err(SysError::new(ErrorKind::InUse, why)
                    .with_code(i64::from(ERROR_DEPENDENT_SERVICES_RUNNING)));
            }
            code => return Err(win_error(code, what)),
        }
    }
    let asked = Instant::now();
    loop {
        let now = status(&h)?;
        if now.dwCurrentState == wanted {
            return Ok(());
        }
        if run && now.dwCurrentState == SERVICE_STOPPED {
            let why = "the service stopped again as it was started";
            return Err(
                SysError::new(ErrorKind::Other, why).with_code(i64::from(now.dwWin32ExitCode))
            );
        }
        if asked.elapsed() > LONGEST {
            let why = "the service didn't answer in time";
            return Err(SysError::new(ErrorKind::NoAnswer, why));
        }
        std::thread::sleep(PAUSE);
    }
}

/// Tests: the service kept open, so that its deletion waits.
#[cfg(test)]
pub(super) fn hold(service: &str) -> Box<dyn std::any::Any> {
    Box::new(needed(service, SERVICE_QUERY_STATUS).expect("the service opens"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_type_is_its_number_and_its_delay() {
        use StartType::*;
        for start in [Automatic, AutomaticDelayed, Manual, Disabled] {
            let (number, delayed) = number_of(start).unwrap();
            assert_eq!(start_type(number, delayed).unwrap(), start);
        }
        // A delay left from before says nothing of one that isn't automatic.
        assert_eq!(start_type(3, true).unwrap(), Manual);
        for driver in [Boot, System] {
            assert_eq!(number_of(driver).unwrap_err().kind, ErrorKind::Invalid);
        }
        assert!(start_type(9, false).is_err());
    }

    /// Refused before Windows is asked anything.
    #[test]
    fn a_name_that_is_a_path_is_no_service() {
        let long = "x".repeat(257);
        for bad in ["", r"a\b", "a/b", "a\0b", &long] {
            assert_eq!(read(bad).unwrap_err().kind, ErrorKind::Invalid, "{bad:?}");
            assert_eq!(key_of(bad).unwrap_err().kind, ErrorKind::Invalid);
        }
    }
}
