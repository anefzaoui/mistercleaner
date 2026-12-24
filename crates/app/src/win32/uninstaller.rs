//! Starting a program's own uninstaller and waiting for its end (#21): the only place that does.
//! What is started, and that the person said yes to it, is settled before
//! ([`crate::tools::uninstall::run`]).
//!
//! - Mister Cleaner never asks for more rights for it: an uninstaller that needs an administrator's
//!   says so itself, and Windows asks the person.
//! - With an administrator's rights of our own, what we start has them too. Then the program is
//!   started by its path alone: how Windows "opens" a program can be changed by any program of the
//!   account, and that change would get those rights.
//! - It goes on when Mister Cleaner closes.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::Ordering;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};

use super::programs::{ThisPc, asked_as};
use crate::tools::uninstall::Program;
use crate::tools::uninstall::run::{self, News, Not, Open, Starter, Yes};
use crate::tools::uninstall::start::{self, Cant, Here, Start};

/// Whether this Mister Cleaner may start an uninstaller: when [`crate::abilities::UNINSTALL`] says
/// so, and until the way is proven only a test build that was asked to, in a test machine
/// ([`may_start`]).
pub fn is_open() -> bool {
    let test_build = cfg!(any(debug_assertions, feature = "dev"));
    may_start(
        crate::abilities::UNINSTALL,
        test_build,
        &asked,
        &in_a_test_machine,
    )
}

/// Once it is opened, everywhere; before, only a test build that was asked to, in a virtual machine:
/// somebody's own work may be in one too.
fn may_start(
    opened: bool,
    test_build: bool,
    asked: &dyn Fn() -> bool,
    in_a_machine: &dyn Fn() -> bool,
) -> bool {
    opened || (test_build && asked() && in_a_machine())
}

/// Whether a test machine's script asked for it. Not in a release, not even the name.
#[cfg(any(debug_assertions, feature = "dev"))]
fn asked() -> bool {
    is_yes(std::env::var_os("MCL_UNINSTALL_START").as_deref())
}

#[cfg(not(any(debug_assertions, feature = "dev")))]
fn asked() -> bool {
    false
}

#[cfg(any(debug_assertions, feature = "dev"))]
fn is_yes(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

/// Whether this Windows runs in a Hyper-V machine, as the machine itself says.
fn in_a_test_machine() -> bool {
    use mcl_sysinfo::cpu::RegValue;
    const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    let says = |name| match super::reg_in(mcl_sysinfo::os::View::Native, BIOS, name) {
        Some(RegValue::Str(s)) => s,
        _ => String::new(),
    };
    is_test_machine(&says("SystemManufacturer"), &says("SystemProductName"))
}

fn is_test_machine(maker: &str, product: &str) -> bool {
    (maker.trim(), product.trim()) == ("Microsoft Corporation", "Virtual Machine")
}

/// What would uninstall `p` on this PC, or why nothing is started. It only reads.
pub fn look(p: &Program) -> Result<Start, Cant> {
    with_here(|here| start::start(p, here, &ThisPc)).unwrap_or(Err(Cant::Unread))
}

/// Starts what was answered with yes, and tells how it goes until its program is gone, nobody
/// listens or it was looked at long enough.
pub fn go(yes: Yes, tell: &dyn Fn(News) -> bool) {
    let went = with_here(|here| {
        run::go(yes, here, &ThisPc, &Windows, &std::thread::sleep, tell);
    });
    if went.is_none() {
        tell(News::Not(Not::Cant(Cant::Unread)));
    }
}

/// `f` with what the rules need to know of this Mister Cleaner; none when Windows doesn't say
/// where it is.
fn with_here<T>(f: impl FnOnce(Here) -> T) -> Option<T> {
    let windows = super::system_dir()?;
    let judge: &dyn Fn(&Path) -> bool = &only_administrators_change;
    Some(f(Here {
        windows: &windows,
        raised: has_more_rights().then_some(judge),
    }))
}

/// Whether this Mister Cleaner has rights that the account's other programs don't have. Not known
/// counts as yes. Where every program of the account is an administrator's, none gains anything.
fn has_more_rights() -> bool {
    super::is_elevated() != Some(false) && !super::admin_without_split_token()
}

/// Whether the account's other programs can neither change `file`, nor put anything beside it (a
/// library it would load), nor put another folder in the place of one it is in.
fn only_administrators_change(file: &Path) -> bool {
    all_kept(file, &seen)
}

/// A file or folder on the way to an uninstaller, and what the account's other programs can do.
#[derive(Clone, Copy)]
struct Seen {
    /// It leads elsewhere.
    link: bool,
    /// They can't change it at all.
    whole: bool,
    /// They can't rename, remove or replace it, nor what is in it; a new entry they may make.
    stays: bool,
}

/// `at` as it is; none when that can't be told.
fn seen(at: &Path) -> Option<Seen> {
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER,
    };
    const REPLACE: u32 = DELETE | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER;
    let h = super::open_entry(&asked_as(at), super::SHARE_ALL).ok()?;
    let owner = super::owner_of(&h)?;
    Some(Seen {
        link: super::entry_kind(&h).ok()? == super::Kind::Link,
        whole: super::kept_from_user_programs(&h).is_ok(),
        stays: super::ADMIN_OWNERS.contains(&owner.as_str())
            && super::user_programs_rights(&h)? & REPLACE == 0,
    })
}

/// Whether `file` and its own folder can't be changed at all, no folder above can be replaced, and
/// none of them is a link.
fn all_kept(file: &Path, see: &dyn Fn(&Path) -> Option<Seen>) -> bool {
    file.ancestors()
        .enumerate()
        .all(|(up, at)| see(at).is_some_and(|s| !s.link && if up < 2 { s.whole } else { s.stays }))
}

/// Windows. It asks by itself whether it may, whoever calls it.
struct Windows;

/// How a program is started.
#[derive(Debug, PartialEq, Eq)]
enum Way {
    /// [`by_the_shell`]
    Shell,
    /// [`by_its_path`]
    Path,
}

/// With more rights than the account's other programs nothing goes by the way those can change.
fn way(more_rights: bool) -> Way {
    if more_rights { Way::Path } else { Way::Shell }
}

impl Starter for Windows {
    fn start(&self, what: &Start) -> Result<Box<dyn Open>, Not> {
        if !is_open() {
            return Err(Not::Closed);
        }
        tracing::info!("Uninstall: starting {}", what.file.display());
        let started = match way(has_more_rights()) {
            Way::Path => by_its_path(what),
            Way::Shell => by_the_shell(what),
        };
        match started {
            Ok(process) => Ok(Box::new(Process(process))),
            Err(ERROR_CANCELLED) => Err(Not::Refused),
            Err(e) => {
                tracing::warn!("Uninstall: not started, error {e}");
                Err(Not::Failed(e))
            }
        }
    }
}

/// Windows starts it, and asks the person for an administrator's rights when it needs them. No
/// process when Windows gives none to wait for.
fn by_the_shell(what: &Start) -> Result<Option<OwnedHandle>, u32> {
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let ended = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain([0]).collect() };
    let file = ended(asked_as(&what.file).as_os_str());
    let folder = ended(what.folder.as_os_str());
    let (verb, arguments) = (super::wide("open"), super::wide(&what.arguments));
    let done = super::with_com(|| {
        // SAFETY: a plain structure for which all zeros is valid.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        // Its process, to wait for; done before the call returns, as this thread ends; and our own
        // words for an error, not a box of Windows'.
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        // The question for rights comes in front of our window, not behind it.
        info.hwnd = super::MAIN_WINDOW.load(Ordering::Relaxed) as _;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = arguments.as_ptr();
        info.lpDirectory = folder.as_ptr();
        info.nShow = SW_SHOWNORMAL;
        // SAFETY: a structure of its own size with NUL-terminated texts, all outliving the call.
        let ok = unsafe { ShellExecuteExW(&mut info) } != 0;
        // SAFETY: right after the call, on its thread.
        let error = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        Ok((ok, error, info.hProcess as isize))
    });
    match done {
        Ok((true, _, 0)) => Ok(None),
        // SAFETY: the process's handle, given to us to close, owned once.
        Ok((true, _, h)) => Ok(Some(unsafe { OwnedHandle::from_raw_handle(h as _) })),
        Ok((false, e, _)) => Err(e),
        Err(e) => Err(code_of(&e)),
    }
}

/// The program at the path itself, with the rights this one has.
fn by_its_path(what: &Start) -> Result<Option<OwnedHandle>, u32> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut command = Command::new(asked_as(&what.file));
    command
        .raw_arg(&what.arguments)
        .current_dir(&what.folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = command.spawn().map_err(|e| code_of(&e))?;
    Ok(Some(child.into()))
}

fn code_of(e: &std::io::Error) -> u32 {
    e.raw_os_error().map_or(0, |e| e as u32)
}

/// A started program, or one that Windows gives no process for.
struct Process(Option<OwnedHandle>);

impl Open for Process {
    fn closed(&mut self) -> Option<u32> {
        let process = self.0.as_ref()?;
        // SAFETY: an open process handle.
        if unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0;
        // SAFETY: an open process handle; `code` receives the number.
        let ok = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) };
        (ok != 0).then_some(code)
    }
}

#[cfg(test)]
mod tests;
