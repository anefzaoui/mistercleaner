//! Which programs run in this session, by their file names (#19). Read only: Windows lists them, and no
//! handle to any of them is opened. Every function is in kernel32 or user32, as on Windows 7.

use std::collections::HashSet;
use std::io;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};
use windows_sys::core::BOOL;

/// A process that runs now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    /// Its file's name, without the folder.
    pub exe: String,
    /// It shows a window.
    pub window: bool,
}

/// The processes of this session: another person's, signed in beside this one, aren't told. An error
/// when Windows doesn't give the whole list.
pub fn processes() -> io::Result<Vec<Process>> {
    // SAFETY: no pointers.
    let mine = session_of(unsafe { GetCurrentProcessId() });
    let showing = showing()?;
    let mut all = Vec::new();
    for (id, exe) in listed()? {
        let session = session_of(id);
        // One whose session can't be told counts.
        if session.is_some() && mine.is_some() && session != mine {
            continue;
        }
        let window = showing.contains(&id);
        all.push(Process { exe, window });
    }
    Ok(all)
}

fn session_of(process: u32) -> Option<u32> {
    let mut session = 0;
    // SAFETY: `session` receives a number.
    (unsafe { ProcessIdToSessionId(process, &mut session) } != 0).then_some(session)
}

/// The list Windows makes, closed when it is dropped.
struct Snapshot(HANDLE);

impl Drop for Snapshot {
    fn drop(&mut self) {
        // SAFETY: this list's own handle, closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// Every process: its number and its file's name.
fn listed() -> io::Result<Vec<(u32, String)>> {
    // SAFETY: no pointers.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if list == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let list = Snapshot(list);
    // SAFETY: plain data; all-zero is a valid value.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut all = Vec::new();
    // SAFETY: an open list and a sized structure.
    let mut more = unsafe { Process32FirstW(list.0, &mut entry) };
    while more != 0 {
        all.push((
            entry.th32ProcessID,
            super::icon::until_nul(&entry.szExeFile),
        ));
        // SAFETY: as above.
        more = unsafe { Process32NextW(list.0, &mut entry) };
    }
    // SAFETY: reads this thread's last error, right after the call that ended the list.
    match unsafe { GetLastError() } {
        ERROR_NO_MORE_FILES => Ok(all),
        other => Err(io::Error::from_raw_os_error(other as i32)),
    }
}

/// The processes with a window that shows.
fn showing() -> io::Result<HashSet<u32>> {
    unsafe extern "system" fn one(window: HWND, all: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: a window Windows just named.
        let shows = unsafe { IsWindowVisible(window) } != 0;
        // SAFETY: the same; `process` receives a number.
        if shows && unsafe { GetWindowThreadProcessId(window, &mut process) } != 0 {
            // SAFETY: `showing`'s own set, which outlives the calls; nobody else has it meanwhile.
            unsafe { &mut *(all as *mut HashSet<u32>) }.insert(process);
        }
        1
    }
    let mut all: HashSet<u32> = HashSet::new();
    // SAFETY: `one` is called only during this call, with the address of `all`.
    if unsafe { EnumWindows(Some(one), &raw mut all as LPARAM) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This very test program is in the list, by its file's name.
    #[test]
    fn a_running_program_is_listed_by_its_files_name() {
        let me = std::env::current_exe().unwrap();
        let me = me.file_name().unwrap().to_str().unwrap();
        let all = processes().unwrap();
        assert!(all.iter().any(|p| p.exe.eq_ignore_ascii_case(me)), "{me}");
        assert!(!all.iter().any(|p| p.exe == "mcl no such program.exe"));
        assert!(
            all.iter().all(|p| !p.exe.contains('\\')),
            "names, no folders"
        );
    }
}
