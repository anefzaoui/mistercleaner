//! Windows' own "Save as" box (`IFileSaveDialog`, Windows Vista and later), for a text file the
//! user asks for (facts/save.rs). It only says where: nothing is written here.

use std::path::PathBuf;

use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT,
    FileSaveDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, HSTRING, w};

/// The window the box belongs to: the one of this thread that is in use, which takes no input
/// while the box is open. As a number, so that it can go to the box's thread.
pub fn owner() -> isize {
    // SAFETY: a plain call.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() as isize }
}

/// Asks where to save a text file, `name` suggested, and waits for the answer: on a thread of its
/// own, never the window's. None: closed without a place.
pub fn choose(owner: isize, name: &str) -> Result<Option<PathBuf>, String> {
    if cfg!(test) {
        // The person at the computer would have to close it.
        return Err("a test opens no box.".into());
    }
    // A drive without a medium fails quietly in it, never with a second box.
    super::quiet_thread_errors();
    let _com = super::wmi::Com::start().map_err(|_| "Windows' box didn't open.".to_string())?;
    let cancelled = HRESULT::from_win32(ERROR_CANCELLED.0);
    match ask(owner, name) {
        Ok(place) => Ok(Some(place)),
        Err(e) if e.code() == cancelled => Ok(None),
        Err(e) => Err(format!("Windows' box didn't answer: {e}.")),
    }
}

fn ask(owner: isize, name: &str) -> windows::core::Result<PathBuf> {
    let types = [
        COMDLG_FILTERSPEC {
            pszName: w!("Text files"),
            pszSpec: w!("*.txt"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("All files"),
            pszSpec: w!("*.*"),
        },
    ];
    // SAFETY: COM runs on this thread (the caller's `Com`); every text outlives the call it is
    // given to; the path is Windows' own copy, read before it is freed.
    unsafe {
        let ask: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        ask.SetOptions(
            ask.GetOptions()?
                | FOS_OVERWRITEPROMPT
                | FOS_FORCEFILESYSTEM
                | FOS_NOREADONLYRETURN
                | FOS_DONTADDTORECENT,
        )?;
        ask.SetFileTypes(&types)?;
        ask.SetDefaultExtension(w!("txt"))?;
        ask.SetFileName(&HSTRING::from(name))?;
        ask.Show((owner != 0).then_some(HWND(owner as *mut _)))?;
        let path = ask.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let place = PathBuf::from(HSTRING::from_wide(path.as_wide()).to_os_string());
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(place)
    }
}
