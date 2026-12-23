//! The job with administrator rights on Windows (adminjob.rs): the helper's first steps, and the
//! two ways the app starts it, through Windows' prompt or, already an administrator, without one.
//!
//! The helper believes nothing around it: a program of the same account may have started it, with
//! any words. Until it has closed itself to them ([`only_for`]) such a program can open it, as
//! Windows lets it open any program of the account; what the helper does has to stay harmless then,
//! a crash at any moment included.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use windows_sys::Win32::Foundation::{ERROR_CANCELLED, HANDLE};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    SetKernelObjectSecurity,
};

use super::changes::start::{ADMINS_ONLY, ruled};
use super::programs::ThisPc;
use super::{Descriptor, is_elevated, own, wide};
use crate::adminjob::entries::meant;
use crate::adminjob::{Asked, Code, Fingerprint, Job, SWITCH, read};
use crate::tools::startup::exact::Reader;

/// The helper: `words` follow its switch. It has no window, starts no crash monitor and writes
/// nothing; how it ended is its exit code.
pub fn main(words: Vec<OsString>) -> ExitCode {
    // A panic is a code too, and says nothing anywhere.
    std::panic::set_hook(Box::new(|_| {}));
    let code = std::panic::catch_unwind(|| {
        // First of all: only administrators and the system may change or end this process.
        let ready = only_for(ADMINS_ONLY);
        answer(words, is_elevated(), ready.is_ok(), &ThisPc)
    });
    ExitCode::from(code.unwrap_or(Code::Failed) as u8)
}

/// What the helper does with `words`: it is `elevated` or not (`None`: Windows doesn't say), and
/// `ready` once only administrators can change it. The entries are read from `pc`.
fn answer(words: Vec<OsString>, elevated: Option<bool>, ready: bool, pc: &dyn Reader) -> Code {
    if elevated != Some(true) {
        return Code::NoRights;
    }
    if !ready {
        return Code::Failed;
    }
    match read(words) {
        Err(_) => Code::Refused,
        Ok(Asked { job, .. }) => match job {
            Job::Look { entries } => look(pc, &entries),
            // No version changes anything yet.
            Job::Startup { .. } | Job::StartupUndo { .. } => Code::NotHere,
        },
    }
}

/// The counting job: whether all of the entries `asked` for, some or none are there, exactly as
/// they were seen.
fn look(pc: &dyn Reader, asked: &[Fingerprint]) -> Code {
    let meant = meant(pc, asked);
    match (meant.missing, meant.entries.len()) {
        (0, _) => Code::Done,
        // It may be in what wasn't read.
        _ if meant.unsure => Code::Unread,
        (_, 0) => Code::NothingFits,
        _ => Code::SomeFit,
    }
}

/// `--ask-admin-job <how many> [<made up>]` (debug and `dev` builds), for a test machine only: asks
/// through Windows' real prompt for the counting job, of the first entries of this PC and of others
/// that aren't there, and says how it ended.
#[cfg(any(debug_assertions, feature = "dev"))]
pub fn try_out(args: &[String]) -> ExitCode {
    use crate::adminjob::{Number, Place, Starts, entries::known_by, fingerprint};
    use crate::tools::startup::exact::whole_computers;
    let count = |i: usize| {
        args.get(i)
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0)
    };
    let there = whole_computers(&ThisPc).entries;
    let mut entries: Vec<Fingerprint> = there
        .iter()
        .filter_map(|e| known_by(&ThisPc, e).ok().flatten())
        .take(count(2))
        .collect();
    println!(
        "entries here: {}, asked for: {}",
        there.len(),
        entries.len()
    );
    entries.extend(
        (0..count(3)).map(|i| fingerprint(Place::Run, &[i as u16], Starts::File(b"made up"), None)),
    );
    let asked = Asked {
        number: Number::of(*b"a test machine's"),
        job: Job::Look { entries },
    };
    println!("ended: {:?}", run(&asked, None));
    ExitCode::SUCCESS
}

/// `rule` (an owner and rights, as SDDL) on this process, on this thread, and on every thread made
/// from now on.
fn only_for(rule: &str) -> io::Result<()> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
    let rule = Descriptor::of(rule)?;
    // SAFETY: they return this process's and this thread's own pseudo-handles.
    let (process, thread) = unsafe { (GetCurrentProcess(), GetCurrentThread()) };
    // Each of them, also when one fails.
    let done = [
        set_rule(process, &rule),
        set_rule(thread, &rule),
        set_default(&rule),
    ];
    done.into_iter().collect()
}

/// `rule`'s owner and rights on the process or thread open as `object`.
fn set_rule(object: HANDLE, rule: &Descriptor) -> io::Result<()> {
    let parts = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    // SAFETY: a live handle; the descriptor outlives the call.
    done(unsafe { SetKernelObjectSecurity(object, parts, rule.0) })
}

/// `rule`'s owner and rights as this process's default: what a thread or another object it makes
/// without a rule gets. The owner too: an object's owner may always change its rights, and
/// Windows can be set to make that the person's account.
fn set_default(rule: &Descriptor) -> io::Result<()> {
    use windows_sys::Win32::Security::{
        SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_DEFAULT_DACL, TOKEN_OWNER,
        TokenDefaultDacl, TokenOwner,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let (owner, dacl) = parts_of(rule.0)?;
    let mut token = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle; `token` receives a handle, owned below.
    done(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_DEFAULT, &mut token) })?;
    // SAFETY: the handle just opened, owned once.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let owner = TOKEN_OWNER { Owner: owner };
    let dacl = TOKEN_DEFAULT_DACL { DefaultDacl: dacl };
    // SAFETY: the structure this class takes; what it points to is `rule`'s, which outlives the
    // call.
    done(unsafe {
        SetTokenInformation(
            token.as_raw_handle(),
            TokenOwner,
            (&raw const owner).cast(),
            size_of::<TOKEN_OWNER>() as u32,
        )
    })?;
    // SAFETY: as above.
    done(unsafe {
        SetTokenInformation(
            token.as_raw_handle(),
            TokenDefaultDacl,
            (&raw const dacl).cast(),
            size_of::<TOKEN_DEFAULT_DACL>() as u32,
        )
    })
}

/// The owner and the rights in `rule`; they live as long as it does.
fn parts_of(
    rule: PSECURITY_DESCRIPTOR,
) -> io::Result<(
    windows_sys::Win32::Security::PSID,
    *mut windows_sys::Win32::Security::ACL,
)> {
    use windows_sys::Win32::Security::{GetSecurityDescriptorDacl, GetSecurityDescriptorOwner};
    let (mut owner, mut dacl) = (std::ptr::null_mut(), std::ptr::null_mut());
    let (mut there, mut default) = (0, 0);
    // SAFETY: a valid descriptor; each pointer receives its part.
    done(unsafe { GetSecurityDescriptorOwner(rule, &mut owner, &mut default) })?;
    // SAFETY: as above.
    done(unsafe { GetSecurityDescriptorDacl(rule, &mut there, &mut dacl, &mut default) })?;
    // A missing rule would let everyone in.
    if owner.is_null() || there == 0 || dacl.is_null() {
        return Err(io::Error::other("the rule has no owner or no rights"));
    }
    Ok((owner, dacl))
}

/// A BOOL of Windows', as a result.
fn done(ok: i32) -> io::Result<()> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// How the helper ended, as the app that started it sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// With one of its codes.
    Said(Code),
    /// The person said no, or the prompt went away by itself: it never ran.
    No,
    /// Windows didn't start it, nor ask: its error.
    NotStarted(u32),
    /// Nothing was asked: the program's file can't be held, or isn't the one that runs. Why.
    NotOurs(String),
    /// Nothing was asked: the helper would refuse this job.
    NoJob,
    /// It isn't known whether it did its job: no process to wait for, or a code that isn't ours.
    Unknown,
}

/// Have the helper do `asked`, and wait until it has ended, however long the person takes to
/// answer: for a thread of its own. `window`: the app's, which the prompt belongs to.
// No page asks for a job yet.
#[allow(dead_code)]
pub fn run(asked: &Asked, window: Option<isize>) -> Ended {
    // A copy already an administrator has the same helper and no prompt. Its file has to be held
    // in both cases; that copy also minds its folder (own.rs).
    if is_elevated() == Some(true) {
        run_with(own::to_start(), asked, |exe, words| {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let (started, _) = ruled(exe, &words, ADMINS_ONLY).map_err(|e| error_of(&e))?;
            Ok(exit_of(&started.process))
        })
    } else {
        run_with(own::held_program(), asked, |exe, words| {
            prompt(exe, words, window).map(|process| process.and_then(|p| exit_of(&p)))
        })
    }
}

/// [`run`], the helper started and waited for by `start`: its exit code (`None` when it isn't
/// known), or Windows' error.
fn run_with(
    program: Result<PathBuf, String>,
    asked: &Asked,
    start: impl FnOnce(&Path, &[String]) -> Result<Option<u32>, u32>,
) -> Ended {
    // Before the person is asked anything.
    if read(asked.words().into_iter().map(OsString::from)).as_ref() != Ok(asked) {
        return Ended::NoJob;
    }
    let program = match program {
        Ok(program) => program,
        Err(why) => return Ended::NotOurs(why),
    };
    let mut words = vec![SWITCH.to_owned()];
    words.extend(asked.words());
    match start(&program, &words) {
        Ok(exit) => exit.and_then(Code::of).map_or(Ended::Unknown, Ended::Said),
        Err(ERROR_CANCELLED) => Ended::No,
        Err(error) => Ended::NotStarted(error),
    }
}

fn error_of(e: &io::Error) -> u32 {
    e.raw_os_error().map_or(0, |n| n as u32)
}

/// `exe` started with `words` as administrator, through Windows' prompt. `None`: it runs, and
/// Windows gave no process to wait for. Err: Windows' error.
fn prompt(exe: &Path, words: &[String], window: Option<isize>) -> Result<Option<OwnedHandle>, u32> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_CLASSKEY, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW, ShellExecuteExW,
    };
    let text = |s: &OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, exe) = (wide("runas"), text(exe.as_os_str()));
    // Digits, letters and dashes only (adminjob.rs): nothing to quote.
    let words = wide(&words.join(" "));
    let programs = computers_programs()?;
    // SAFETY: a plain structure, all zeros is how it starts.
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    // Windows shows no message of its own for an error: the page says it.
    info.fMask =
        SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_CLASSKEY;
    info.hkeyClass = programs.0;
    info.hwnd = window.map_or(std::ptr::null_mut(), |w| w as *mut _);
    info.lpVerb = verb.as_ptr();
    info.lpFile = exe.as_ptr();
    info.lpParameters = words.as_ptr();
    // SAFETY: COM for this thread, which the shell may need; let go of below when it was given.
    let com = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    // SAFETY: a filled structure; its NUL-terminated texts outlive the call.
    let result = if unsafe { ShellExecuteExW(&mut info) } != 0 {
        // SAFETY: the process's handle, the caller's to close (NOCLOSEPROCESS), owned once.
        Ok((!info.hProcess.is_null())
            .then(|| unsafe { OwnedHandle::from_raw_handle(info.hProcess) }))
    } else {
        Err(error_of(&io::Error::last_os_error()))
    };
    if com >= 0 {
        // SAFETY: once for the CoInitializeEx that succeeded.
        unsafe { CoUninitialize() };
    }
    result
}

/// An open registry key.
struct Key(windows_sys::Win32::System::Registry::HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key that was opened, closed once.
        unsafe { windows_sys::Win32::System::Registry::RegCloseKey(self.0) };
    }
}

/// How the computer starts a program, whatever is set for the account: what the prompt goes by.
fn computers_programs() -> Result<Key, u32> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ, RegOpenKeyExW};
    let path = wide(r"SOFTWARE\Classes\exefile");
    let mut key = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path; `key` receives a key, owned below.
    match unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.as_ptr(), 0, KEY_READ, &mut key) } {
        0 => Ok(Key(key)),
        error => Err(error),
    }
}

/// The exit code of `process` once it has ended, however long that takes; None when Windows
/// doesn't say.
fn exit_of(process: &OwnedHandle) -> Option<u32> {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, INFINITE, WaitForSingleObject,
    };
    // SAFETY: a live handle.
    if unsafe { WaitForSingleObject(process.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
        return None;
    }
    let mut code = 0;
    // SAFETY: a live handle; `code` receives the code.
    (unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) } != 0).then_some(code)
}

#[cfg(test)]
mod tests;
