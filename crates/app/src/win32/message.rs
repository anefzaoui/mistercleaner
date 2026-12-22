//! A plain Windows message box, for when there is no window to say it in (nowindow.rs, #99). It
//! needs no OpenGL and no newer common controls: Windows draws it, at the display's own scale.
//!
//! It opens on a thread of its own, so the window thread goes on taking second launches'
//! commands, and no message the failed window left in its queue closes the box at once.

use std::io;
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, GetClassNameW, PostMessageW, SetForegroundWindow, WM_CLOSE,
};

/// A message box that was opened, by its thread.
pub struct MessageBox {
    thread: JoinHandle<()>,
    /// The thread's id as Windows knows it.
    id: u32,
}

/// Open a message box with an error's icon and an OK button, in front of the other windows.
pub fn open(title: &str, text: &str) -> io::Result<MessageBox> {
    let (title, text) = (title.to_owned(), text.to_owned());
    let (told, id) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("message box".into())
        .spawn(move || {
            let _ = told.send(super::thread_id());
            if let Err(e) = show(&title, &text) {
                tracing::error!("the message can't be shown ({e})");
            }
        })?;
    let id = id.recv().map_err(io::Error::other)?;
    Ok(MessageBox { thread, id })
}

/// Show the box until it is closed.
#[cfg(not(test))]
fn show(title: &str, text: &str) -> io::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let (title, text) = (super::wide(title), super::wide(text));
    // SAFETY: both texts are NUL-terminated and outlive the call; the box has no owner.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        )
    };
    if answer == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// The tests' programs never open a box: the person at the computer would have to close it.
#[cfg(test)]
fn show(_title: &str, _text: &str) -> io::Result<()> {
    Err(io::Error::other("a test opens no message box"))
}

impl MessageBox {
    /// The box's window, once Windows has made it: the dialog among its thread's windows.
    fn window(&self) -> Option<HWND> {
        /// Keeps the first dialog (class `#32770`) in the `HWND` that `found` points to.
        unsafe extern "system" fn dialog(hwnd: HWND, found: LPARAM) -> windows_sys::core::BOOL {
            let mut class = [0u16; 16];
            // SAFETY: the buffer's length is given with it.
            let n = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
            if String::from_utf16_lossy(&class[..n.max(0) as usize]) != "#32770" {
                return 1;
            }
            // SAFETY: `found` is the address of `window`'s local, alive during the call.
            unsafe { *(found as *mut HWND) = hwnd };
            0
        }
        let mut found: HWND = std::ptr::null_mut();
        // SAFETY: the callback only runs during the call, and `found` outlives it.
        unsafe { EnumThreadWindows(self.id, Some(dialog), &raw mut found as LPARAM) };
        (!found.is_null()).then_some(found)
    }
}

impl crate::nowindow::Message for MessageBox {
    fn is_open(&self) -> bool {
        !self.thread.is_finished()
    }

    fn come_forward(&self) {
        if let Some(hwnd) = self.window() {
            // SAFETY: a plain call; a window closed meanwhile makes it fail harmlessly.
            unsafe { SetForegroundWindow(hwnd) };
        }
    }

    fn close(&self) {
        if let Some(hwnd) = self.window() {
            // SAFETY: a plain call; a window closed meanwhile makes it fail harmlessly.
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
    }
}
