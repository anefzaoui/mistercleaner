//! The Windows session a copy of Mister Cleaner runs in (#178). An account signed in twice (Remote
//! Desktop beside the PC itself, say) has two, each with a desktop of its own. Both come from a
//! process's token, which needs no service to be running.

use super::Token;
use windows_sys::Win32::Security::TokenSessionId;
use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken};

/// This process's session.
pub fn own() -> Option<u32> {
    number(&Token::open()?)
}

/// The session of the process `pid`; none when it has ended or can't be asked.
pub fn of(pid: u32) -> Option<u32> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Security::TOKEN_QUERY;
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: opens a process by its id, nothing else.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    // SAFETY: a handle just opened, owned once.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut token = std::ptr::null_mut();
    // SAFETY: the process's open handle; `token` receives the token's handle.
    let opened = unsafe { OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut token) };
    (opened != 0).then(|| Token(token)).and_then(|t| number(&t))
}

fn number(token: &Token) -> Option<u32> {
    let buf = token.info(TokenSessionId)?;
    // SAFETY: GetTokenInformation wrote the session's number (a u32) at the buffer's start.
    Some(unsafe { *buf.as_ptr().cast::<u32>() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This process asked both ways, and one that isn't there.
    #[test]
    fn a_process_has_its_session() {
        let own = own().expect("this process has a session");
        assert_eq!(of(std::process::id()), Some(own));
        // Windows gives no process an id that isn't a multiple of 4.
        assert_eq!(of(u32::MAX), None);
    }
}
