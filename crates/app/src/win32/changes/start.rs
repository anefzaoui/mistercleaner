//! How the restore point helper is started, and who may end it.
//!
//! Windows may let a normal program of the same sign-in end an elevated process: its own access
//! rule for one gives them that right. A helper ended while Windows makes a restore point can cost
//! that point and the oldest one, and no code of its own can prevent that. So an elevated app
//! starts it with a rule on its process and first thread: only administrators and the system have
//! any right to them. Windows sets it as it makes them, so there is no moment without it; the app
//! works through the handle it gets, which the rule doesn't limit. Nothing else relies on the
//! rule: a helper that is ended all the same is an ordinary end for the app. Tried in test machines
//! with Windows 7 SP1, 10 and 11: a normal program of the same sign-in ended an elevated process
//! without the rule, and was refused at each helper it tried.
//!
//! An app that isn't elevated starts the helper as any program would: it has no more rights than
//! the programs around it.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
};

/// Everything for the Administrators, who own it, and the system; nothing for anyone else.
pub(in crate::win32) const ADMINS_ONLY: &str = "O:BAD:P(A;;GA;;;BA)(A;;GA;;;SY)";

/// A helper started.
pub(in crate::win32) struct Started {
    pub(in crate::win32) process: OwnedHandle,
    /// Its standard input.
    pub(super) input: std::fs::File,
    /// What it says.
    pub(super) said: Box<dyn io::Read + Send>,
}

/// `exe` started as a helper with `args`, each an argument of its own (no shell): no window, no
/// console, its input and output the app's. By an `elevated` app, with the rule [`ADMINS_ONLY`].
pub(super) fn start(exe: &Path, args: &[&str], elevated: bool) -> io::Result<Started> {
    if elevated {
        ruled(exe, args, ADMINS_ONLY).map(|(started, _)| started)
    } else {
        let mut command = Command::new(exe);
        command.args(args);
        piped(command)
    }
}

/// `command` started as a helper: no window, no console, its input and output the app's.
pub(super) fn piped(mut command: Command) -> io::Result<Started> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let (Some(input), Some(said)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("it has no input or output"));
    };
    Ok(Started {
        process: child.into(),
        input: std::fs::File::from(OwnedHandle::from(input)),
        said: Box::new(said),
    })
}

/// [`piped`], `exe` (a full path) with `args`, its process and first thread made with `rule`
/// (SDDL), which `Command` has no way to say. With that thread.
pub(in crate::win32) fn ruled(
    exe: &Path,
    args: &[&str],
    rule: &str,
) -> io::Result<(Started, OwnedHandle)> {
    let rule = super::super::Descriptor::of(rule)?;
    // Neither handle is the child's to pass on.
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: rule.0,
        bInheritHandle: 0,
    };
    let (its_input, input) = io::pipe()?;
    let (said, its_output) = io::pipe()?;
    let its = [OwnedHandle::from(its_input), OwnedHandle::from(its_output)];
    for end in &its {
        // SAFETY: a live handle.
        if unsafe { SetHandleInformation(end.as_raw_handle(), HANDLE_FLAG_INHERIT, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // These two and nothing else of the app's, whatever another thread starts meanwhile.
    let handles: [HANDLE; 2] = [its[0].as_raw_handle(), its[1].as_raw_handle()];
    let list = Inherited::of(&handles)?;
    // SAFETY: a plain structure, all zeros is how it starts.
    let mut info: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = handles[0];
    info.StartupInfo.hStdOutput = handles[1];
    info.lpAttributeList = list.0.as_ptr().cast_mut().cast();
    let program: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut line = command_line(exe.as_os_str(), args);
    // SAFETY: a plain structure, filled by the call.
    let mut made: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: NUL-terminated strings, the line's own to write to; the rule, the list and the
    // handles in it outlive the call; `info` says by its size that the list is there.
    let ok = unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            &security,
            &security,
            1,
            CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            std::ptr::null(),
            std::ptr::null(),
            &info.StartupInfo,
            &mut made,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: two handles just made, each owned once.
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(made.hProcess),
            OwnedHandle::from_raw_handle(made.hThread),
        )
    };
    let started = Started {
        process,
        input: std::fs::File::from(OwnedHandle::from(input)),
        said: Box::new(said),
    };
    Ok((started, thread))
}

/// The list of the handles a process inherits; the handles themselves have to outlive it.
struct Inherited(Vec<usize>);

impl Inherited {
    fn of(handles: &[HANDLE]) -> io::Result<Inherited> {
        let mut size = 0;
        // SAFETY: asks for the size only; the call "fails" as it says it.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = buffer.as_mut_ptr().cast();
        // SAFETY: a buffer of the size Windows asked for.
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // Freed from here on, whatever the next call says.
        let made = Inherited(buffer);
        // SAFETY: a list just made, with room for one attribute; `handles` outlives it.
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(handles),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(made)
    }
}

impl Drop for Inherited {
    fn drop(&mut self) {
        // SAFETY: a list that was made, deleted once.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) };
    }
}

/// The command line that a program splits into `exe` and `args` again (`CommandLineToArgvW`'s
/// rules, which Rust's `args` follows): each in quotes, a quote in it and the backslashes before
/// one escaped. NUL-terminated.
pub(super) fn command_line(exe: &OsStr, args: &[&str]) -> Vec<u16> {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    // A path has no quotes, and is taken as it is up to the closing one.
    let mut line = vec![QUOTE];
    line.extend(exe.encode_wide());
    line.push(QUOTE);
    for arg in args {
        line.extend([u16::from(b' '), QUOTE]);
        let mut backslashes = 0;
        for c in arg.encode_utf16() {
            if c == QUOTE {
                line.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = if c == BACKSLASH { backslashes + 1 } else { 0 };
            line.push(c);
        }
        line.extend(std::iter::repeat_n(BACKSLASH, backslashes));
        line.push(QUOTE);
    }
    line.push(0);
    line
}
