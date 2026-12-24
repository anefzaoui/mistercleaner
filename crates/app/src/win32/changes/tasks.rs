//! Scheduled tasks, for the change engine: read whole, switched, deleted and registered again,
//! through the task scheduler, and put on the disk. The scheduler keeps a task twice, in a file
//! below `System32\Tasks` and in its own registry keys, and takes neither without the other: both
//! are flushed and looked at.

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use mcl_changes::{ErrorKind, RegKey, RegRoot, SysError, SysResult, TaskCopy, TaskInfo};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    ITaskService, TASK_CREATE, TASK_CREATE_OR_UPDATE, TASK_CREATION, TASK_DONT_ADD_PRINCIPAL_ACE,
    TASK_IGNORE_REGISTRATION_TRIGGERS, TASK_LOGON_GROUP, TASK_LOGON_INTERACTIVE_TOKEN,
    TASK_LOGON_SERVICE_ACCOUNT, TASK_LOGON_TYPE, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::BSTR;
use windows_sys::Wdk::Storage::FileSystem::{FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ADD_FILE, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA,
};

use super::{
    LISTING, Parts, Relative, flush_key, invalid, io_error, not_found, open_key, reach, reach_file,
    win_error,
};

/// `DACL_SECURITY_INFORMATION`: of a task's rule, who may do what. (Its owner is the
/// Administrators when it is registered again.)
const DACL: i32 = 4;

/// The largest file of a task that is read: far more than any definition.
const MOST: u64 = 4 * 1024 * 1024;

/// A path from the scheduler's root folder, no other way to write one. The engine checks it too.
fn checked(task: &str) -> SysResult<Vec<&str>> {
    let bad = |part: &&str| {
        part.trim_end_matches(['.', ' ']).is_empty()
            || part.contains(|c: char| c.is_control() || matches!(c, '/' | ':'))
    };
    let parts: Vec<&str> = task.strip_prefix('\\').unwrap_or("").split('\\').collect();
    if parts.iter().any(bad) {
        return Err(invalid("not a scheduled task's path"));
    }
    Ok(parts)
}

/// The scheduler's error as the engine's. Most are Windows' own, in COM's clothes.
fn task_error(e: &windows::core::Error, what: &str) -> SysError {
    let code = e.code().0 as u32;
    match code >> 16 {
        0x8007 => win_error(code & 0xffff, what),
        _ => SysError::new(ErrorKind::Other, what.to_owned()).with_code(i64::from(code)),
    }
}

/// How long the task scheduler may take to answer: a call that hangs doesn't hold up the engine.
const ANSWER: Duration = Duration::from_secs(60);

/// How many calls may be on their way at once, those included that never came back.
const MOST_CALLS: usize = 4;

/// The calls that are on their way.
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// One of [`CALLS`], for as long as it lives.
struct Call;

impl Call {
    fn begin() -> Option<Call> {
        let more = |n| (n < MOST_CALLS).then_some(n + 1);
        CALLS
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, more)
            .is_ok()
            .then_some(Call)
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `f` with the task scheduler of this PC, on a thread of its own, whatever COM the caller's has.
/// What it answers is plain data: no object of COM's leaves the thread. One that hasn't answered after
/// [`ANSWER`] is left behind with all it uses, and may still do what it was asked.
fn ask<T: Send + 'static>(
    what: &'static str,
    f: impl FnOnce(&ITaskService) -> windows::core::Result<T> + Send + 'static,
) -> SysResult<T> {
    in_time(what, ANSWER, move || {
        let mut answer = None;
        let started = super::super::with_com(|| {
            let asked = || {
                let none = VARIANT::default();
                // SAFETY: COM calls with their documented arguments, on this thread, where COM is
                // started; each argument outlives its call.
                let service: ITaskService = unsafe {
                    let s: ITaskService =
                        CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
                    s.Connect(&none, &none, &none, &none)?;
                    s
                };
                f(&service)
            };
            // Plain before COM ends, as `with_com` says.
            answer = Some(asked().map_err(|e| task_error(&e, what)));
            Ok(())
        });
        started.map_err(|e| io_error(&e, what))?;
        answer.unwrap_or_else(|| Err(SysError::new(ErrorKind::Other, what)))
    })
}

/// What `f` answers on a thread of its own within `limit`, else [`ErrorKind::NoAnswer`].
fn in_time<T: Send + 'static>(
    what: &'static str,
    limit: Duration,
    f: impl FnOnce() -> SysResult<T> + Send + 'static,
) -> SysResult<T> {
    let late = || {
        let why = format!("{what}: the task scheduler doesn't answer");
        SysError::new(ErrorKind::NoAnswer, why)
    };
    let Some(call) = Call::begin() else {
        // Nothing was asked, so nothing can still be done.
        let why = format!("{what}: earlier calls to the task scheduler still wait");
        return Err(SysError::new(ErrorKind::InUse, why));
    };
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("task-scheduler".to_owned())
        .spawn(move || {
            let answer = f();
            drop(call);
            // Nobody waits for a late one.
            let _ = tell.send(answer);
        })
        .map_err(|e| io_error(&e, what))?;
    match told.recv_timeout(limit) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => Err(late()),
        Err(RecvTimeoutError::Disconnected) => Err(SysError::new(ErrorKind::Other, what)),
    }
}

/// A task as the scheduler gives it: on or off, and its copy.
fn copy_of(service: &ITaskService, task: &str) -> windows::core::Result<(bool, TaskCopy)> {
    // SAFETY: COM calls on live objects; each argument outlives its call.
    unsafe {
        let task = service
            .GetFolder(&BSTR::from("\\"))?
            .GetTask(&BSTR::from(task))?;
        let copy = TaskCopy {
            xml: task.Xml()?.to_string(),
            security: task.GetSecurityDescriptor(DACL)?.to_string(),
        };
        Ok((task.Enabled()?.as_bool(), copy))
    }
}

/// The text between the first `<name ...>` and its end.
fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let rest = &xml[xml.find(&format!("<{name}>"))? + name.len() + 2..];
    Some(rest[..rest.find(&format!("</{name}>"))?].trim())
}

/// Whether a definition says that its task is on: on unless it says no.
fn on_in(xml: &str) -> bool {
    let said = element(xml, "Settings").and_then(|s| element(s, "Enabled"));
    !matches!(said, Some("false" | "0"))
}

/// How a task signs in when it is registered again from its definition; none for one that would
/// need a password nobody has any more, or that has a start only Windows itself can register.
fn signs_in(xml: &str) -> Option<TASK_LOGON_TYPE> {
    if xml.contains("<WnfStateChangeTrigger") {
        return None;
    }
    // Only of the account it runs as: a trigger can name one too.
    let runs_as = element(xml, "Principals")?;
    match element(runs_as, "LogonType") {
        Some("InteractiveToken") => Some(TASK_LOGON_INTERACTIVE_TOKEN),
        Some(_) => None,
        None if element(runs_as, "GroupId").is_some() => Some(TASK_LOGON_GROUP),
        // The system and its two services, which have no password.
        None => match element(runs_as, "UserId") {
            Some("S-1-5-18" | "S-1-5-19" | "S-1-5-20") => Some(TASK_LOGON_SERVICE_ACCOUNT),
            _ => None,
        },
    }
}

/// The scheduler's file of a task.
fn file_of(task: &str) -> SysResult<PathBuf> {
    let parts = checked(task)?;
    // A 32-bit program on a 64-bit Windows is shown another System32.
    let sees_it = cfg!(target_pointer_width = "64")
        || !super::super::windows_is_64_bit()
            .map_err(|e| io_error(&e, "whether Windows is 64-bit isn't known"))?;
    if !sees_it {
        let why = "scheduled tasks need the 64-bit app on this Windows";
        return Err(SysError::new(ErrorKind::Unsupported, why));
    }
    let windows = super::super::system_dir()
        .ok_or_else(|| SysError::new(ErrorKind::Other, "Windows' own folder isn't known"))?;
    let mut path = windows.join("System32").join("Tasks");
    path.extend(parts);
    Ok(path)
}

/// The scheduler's key of a task.
fn key_of(task: &str) -> SysResult<RegKey> {
    checked(task)?;
    let tree = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree";
    Ok(RegKey::new(RegRoot::LocalMachine, &format!("{tree}{task}")))
}

/// How the file is opened to be flushed: with the right to write it, which nothing uses.
const FLUSHING: Relative<'static> = Relative {
    access: FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES,
    options: FILE_NON_DIRECTORY_FILE,
    ..LISTING
};

/// How it is asked whether the task may be written and deleted: its file has the task's own rule.
const MAY_WRITE: Relative<'static> = Relative {
    access: FILE_WRITE_DATA | DELETE | FILE_READ_ATTRIBUTES,
    options: FILE_NON_DIRECTORY_FILE,
    ..LISTING
};

/// How a folder is opened to be flushed.
const FLUSHING_FOLDER: Relative<'static> = Relative {
    access: FILE_ADD_FILE | FILE_READ_ATTRIBUTES,
    options: FILE_DIRECTORY_FILE,
    ..LISTING
};

pub(super) fn read(task: &str) -> SysResult<Option<TaskInfo>> {
    let file = file_of(task)?;
    let asked = task.to_owned();
    let (enabled, copy) = match ask("the task couldn't be read", move |s| copy_of(s, &asked)) {
        Err(e) if e.kind == ErrorKind::NotFound => return Ok(None),
        read => read?,
    };
    let writable = match reach_file(&Parts::of(&file)?, &MAY_WRITE) {
        Ok(_) => true,
        Err(e) if e.kind == ErrorKind::AccessDenied => false,
        // "Not found" would say that there is no such task.
        Err(e) => {
            let why = format!("the task's file couldn't be opened ({e})");
            return Err(SysError::new(ErrorKind::Other, why));
        }
    };
    Ok(Some(TaskInfo {
        enabled,
        writable,
        comes_back: signs_in(&copy.xml).is_some(),
        copy,
    }))
}

pub(super) fn set_enabled(task: &str, enabled: bool) -> SysResult<()> {
    checked(task)?;
    let task = task.to_owned();
    ask("the task couldn't be turned on or off", move |service| {
        // SAFETY: COM calls on live objects; each argument outlives its call.
        unsafe {
            service
                .GetFolder(&BSTR::from("\\"))?
                .GetTask(&BSTR::from(task.as_str()))?
                .SetEnabled(enabled.into())
        }
    })
}

pub(super) fn delete(task: &str, saved: &TaskCopy) -> SysResult<()> {
    checked(task)?;
    let (task, saved) = (task.to_owned(), saved.clone());
    let as_saved = ask("the task couldn't be deleted", move |service| {
        if copy_of(service, &task)?.1 != saved {
            return Ok(false);
        }
        // SAFETY: COM calls on live objects; each argument outlives its call.
        unsafe {
            service
                .GetFolder(&BSTR::from("\\"))?
                .DeleteTask(&BSTR::from(task.as_str()), 0)?;
        }
        Ok(true)
    })?;
    match as_saved {
        true => Ok(()),
        false => Err(super::changed("the task changed since it was saved")),
    }
}

/// How a task is registered again.
fn how(new: bool) -> i32 {
    let made = if new {
        TASK_CREATE
    } else {
        TASK_CREATE_OR_UPDATE
    };
    // Its rule is the saved one, with nothing added for the account it runs as, and a task that
    // starts when it is registered doesn't start.
    let TASK_CREATION(flags) =
        made | TASK_DONT_ADD_PRINCIPAL_ACE | TASK_IGNORE_REGISTRATION_TRIGGERS;
    flags
}

pub(super) fn put_back(task: &str, saved: &TaskCopy, new: bool) -> SysResult<()> {
    checked(task)?;
    let signs_in = signs_in(&saved.xml)
        .ok_or_else(|| SysError::new(ErrorKind::Unsupported, "the task needs a password"))?;
    let (flags, task, saved) = (how(new), task.to_owned(), saved.clone());
    ask("the task couldn't be put back", move |service| {
        let none = VARIANT::default();
        let rule = VARIANT::from(BSTR::from(saved.security.as_str()));
        // SAFETY: COM calls on live objects; each argument outlives its call.
        unsafe {
            let root = service.GetFolder(&BSTR::from("\\"))?;
            if let Some((folder, _)) = task.rsplit_once('\\').filter(|(f, _)| !f.is_empty())
                && service.GetFolder(&BSTR::from(folder)).is_err()
            {
                root.CreateFolder(&BSTR::from(folder), &none)?;
            }
            root.RegisterTask(
                &BSTR::from(task.as_str()),
                &BSTR::from(saved.xml.as_str()),
                flags,
                &none,
                &none,
                signs_in,
                &rule,
            )?;
        }
        Ok(())
    })
}

/// A definition as its file has it: UTF-16 with its mark, or UTF-8.
fn decode(bytes: &[u8]) -> SysResult<String> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|two| of([two[0], two[1]]))
            .collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
    .ok_or_else(|| SysError::new(ErrorKind::Other, "the task's file isn't text"))
}

pub(super) fn on_disk(task: &str, now: Option<bool>) -> SysResult<()> {
    let other = |why: &str| SysError::new(ErrorKind::Other, why.to_owned());
    // Its key, or the nearest one above it that is there: a flush writes the whole hive.
    let key = key_of(task)?;
    let mut at = key.clone();
    loop {
        match flush_key(&at) {
            Err(e) if e.kind == ErrorKind::NotFound => match at.path.rfind('\\') {
                Some(end) => at.path.truncate(end),
                None => return Err(e),
            },
            done => break done?,
        }
    }
    if open_key(&key, 0)?.is_some() != now.is_some() {
        return Err(other("the scheduler's key of the task says something else"));
    }
    let file = Parts::of(&file_of(task)?)?;
    match (reach_file(&file, &FLUSHING), now) {
        (Err(e), None) if e.kind == ErrorKind::NotFound => {}
        (Ok(_), None) => return Err(other("the file of the task is still there")),
        (Ok(h), Some(on)) => {
            let mut h = std::fs::File::from(h);
            h.sync_all()
                .map_err(|e| io_error(&e, "the task's file couldn't be put on the disk"))?;
            let mut bytes = Vec::new();
            h.by_ref()
                .take(MOST)
                .read_to_end(&mut bytes)
                .map_err(|e| io_error(&e, "the task's file couldn't be read"))?;
            if on_in(&decode(&bytes)?) != on {
                return Err(other("the task's file says something else"));
            }
        }
        (Err(e), Some(_)) if e.kind == ErrorKind::NotFound => {
            return Err(other("the file of the task isn't there"));
        }
        (Err(e), _) => return Err(e),
    }
    // The name in its folder, made or gone; the folder can be gone with it.
    let mut folder = file;
    while folder.names.len() > 1 {
        folder.names.pop();
        match reach(&folder, &FLUSHING_FOLDER) {
            Err(e) if e.kind == ErrorKind::NotFound => {}
            h => {
                return std::fs::File::from(h?)
                    .sync_all()
                    .map_err(|e| io_error(&e, "the task's folder couldn't be put on the disk"));
            }
        }
    }
    Err(not_found("the scheduler's folder"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<Task><Triggers><LogonTrigger><Enabled>false</Enabled>\
        <UserId>PC\\someone</UserId></LogonTrigger>\
        </Triggers><Principals><Principal id=\"Author\"><UserId>S-1-5-18</UserId></Principal>\
        </Principals><Settings><IdleSettings><StopOnIdleEnd>true</StopOnIdleEnd></IdleSettings>\
        <Enabled>true</Enabled></Settings></Task>";

    #[test]
    fn a_definition_says_whether_its_task_is_on() {
        // A trigger's own switch isn't the task's.
        assert!(on_in(XML));
        assert!(!on_in(&XML.replace("<Enabled>true", "<Enabled>false")));
        assert!(on_in("<Task><Settings></Settings></Task>"));
    }

    #[test]
    fn only_a_task_without_a_stored_password_comes_back() {
        assert_eq!(signs_in(XML), Some(TASK_LOGON_SERVICE_ACCOUNT));
        let with = |inside: &str| XML.replace("<UserId>S-1-5-18</UserId>", inside);
        let person = |kind: &str| {
            with(&format!(
                "<UserId>S-1-5-21-1-2-3-1001</UserId><LogonType>{kind}</LogonType>"
            ))
        };
        let token = signs_in(&person("InteractiveToken"));
        assert_eq!(token, Some(TASK_LOGON_INTERACTIVE_TOKEN));
        let group = signs_in(&with("<GroupId>S-1-5-32-545</GroupId>"));
        assert_eq!(group, Some(TASK_LOGON_GROUP));
        for kind in ["Password", "S4U", "InteractiveTokenOrPassword"] {
            assert_eq!(signs_in(&person(kind)), None, "{kind}");
        }
        // Nobody named, or one of whom nothing is said.
        assert_eq!(signs_in(&with("")), None);
        assert_eq!(signs_in(&with("<UserId>PC\\someone</UserId>")), None);
        let own = XML.replace("<Triggers>", "<Triggers><WnfStateChangeTrigger/>");
        assert_eq!(signs_in(&own), None);
    }

    /// A scheduler that hangs doesn't hang the engine; and only so many calls are left behind.
    #[test]
    fn a_call_that_never_answers_is_given_up() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let wait = std::sync::Arc::new(std::sync::Mutex::new(wait));
        let ask = |limit| {
            let wait = wait.clone();
            in_time("a test", limit, move || {
                let _ = wait.lock().map(|w| w.recv());
                Ok(())
            })
        };
        for _ in 0..MOST_CALLS {
            let e = ask(Duration::from_millis(20)).unwrap_err();
            assert_eq!(e.kind, ErrorKind::NoAnswer);
        }
        // Not asked at all: this isn't "it may still be done".
        assert_eq!(ask(Duration::ZERO).unwrap_err().kind, ErrorKind::InUse);
        // All come back once they can, and a new one is answered.
        drop(go);
        while CALLS.load(Ordering::SeqCst) > 0 {
            std::thread::yield_now();
        }
        in_time("a test", ANSWER, || Ok(())).unwrap();
    }

    /// A task that starts when it is registered doesn't run because an undo puts it back.
    #[test]
    fn a_task_put_back_isnt_started_by_that() {
        for new in [true, false] {
            assert_ne!(how(new) & TASK_IGNORE_REGISTRATION_TRIGGERS.0, 0);
            assert_ne!(how(new) & TASK_DONT_ADD_PRINCIPAL_ACE.0, 0);
        }
        // Only a new one: one that is there isn't written over.
        assert_eq!(how(true) & TASK_CREATE_OR_UPDATE.0, TASK_CREATE.0);
    }

    /// Refused before Windows is asked anything.
    #[test]
    fn only_a_path_from_the_root_folder_is_a_task() {
        for bad in [
            "", "T", r"\", r"\\a", r"\a\", r"\a\..\b", r"\a:b", r"\a/b", "\\a\0",
        ] {
            assert_eq!(read(bad).unwrap_err().kind, ErrorKind::Invalid, "{bad:?}");
            assert_eq!(on_disk(bad, None).unwrap_err().kind, ErrorKind::Invalid);
        }
        let file = file_of(r"\Paper Boat\Up.date").unwrap();
        assert!(file.ends_with(r"System32\Tasks\Paper Boat\Up.date"));
        let key = key_of(r"\Paper Boat\Update").unwrap();
        assert!(key.path.ends_with(r"\TaskCache\Tree\Paper Boat\Update"));
    }

    #[test]
    fn a_tasks_file_is_read_in_its_own_letters() {
        let wide: Vec<u8> = "\u{feff}<Täsk>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(decode(&wide).unwrap(), "<Täsk>");
        assert_eq!(decode("<Täsk>".as_bytes()).unwrap(), "<Täsk>");
        assert!(decode(&[0xff, 0xfe, 0, 0xd8]).is_err());
        assert!(decode(&[0xc3, 0x28]).is_err());
    }
}
