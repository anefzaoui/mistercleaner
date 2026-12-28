//! A plain Windows message box, for when there is no window to say it in (nowindow.rs, #99). It
//! needs no OpenGL and no newer common controls: Windows draws it, at the display's own scale.
//!
//! It opens on a thread of its own, so the window thread goes on taking second launches'
//! commands, and no message the failed window left in its queue closes the box at once.

use std::io;
use std::thread::JoinHandle;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{
    GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, EnumThreadWindows, GWLP_HINSTANCE, GetClassNameW,
    GetWindowLongPtrW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, SetForegroundWindow, WM_CLOSE,
    WSF_VISIBLE,
};

/// A message box that was opened, by its thread.
pub struct MessageBox {
    thread: JoinHandle<()>,
    /// The thread's id as Windows knows it.
    id: u32,
}

/// The icon beside a message's text.
#[derive(Clone, Copy, Debug)]
pub enum Icon {
    /// Something failed.
    Error,
    /// Nothing did: it only tells.
    Information,
}

/// Open a message box with `icon` and an OK button, in front of the other windows.
pub fn open(title: &str, text: &str, icon: Icon) -> io::Result<MessageBox> {
    let (title, text) = (title.to_owned(), text.to_owned());
    let (told, id) = std::sync::mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("message box".into())
        .spawn(move || {
            let _ = told.send(super::thread_id());
            if let Err(e) = show(&title, &text, icon) {
                tracing::error!("the message can't be shown ({e})");
            }
        })?;
    let id = id.recv().map_err(io::Error::other)?;
    Ok(MessageBox { thread, id })
}

/// Show the box until it is closed.
#[cfg(not(test))]
fn show(title: &str, text: &str, icon: Icon) -> io::Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    let icon = match icon {
        Icon::Error => MB_ICONERROR,
        Icon::Information => MB_ICONINFORMATION,
    };
    let (title, text) = (super::wide(title), super::wide(text));
    // SAFETY: both texts are NUL-terminated and outlive the call; the box has no owner.
    let answer = unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | icon | MB_SETFOREGROUND,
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
fn show(_title: &str, _text: &str, _icon: Icon) -> io::Result<()> {
    Err(io::Error::other("a test opens no message box"))
}

impl MessageBox {
    /// Until it is closed.
    pub fn wait(self) {
        let _ = self.thread.join();
    }

    /// The box's window, once Windows has made it: the dialog among its thread's windows.
    fn window(&self) -> Option<HWND> {
        windows_of(self.id).into_iter().find(|hwnd| {
            let mut class = [0u16; 16];
            // SAFETY: the buffer's length is given with it.
            let n = unsafe { GetClassNameW(*hwnd, class.as_mut_ptr(), class.len() as i32) };
            String::from_utf16_lossy(&class[..n.max(0) as usize]) == "#32770"
        })
    }
}

/// The top-level windows of thread `id`.
fn windows_of(id: u32) -> Vec<HWND> {
    /// Adds the window to the list that `found` points to.
    unsafe extern "system" fn add(hwnd: HWND, found: LPARAM) -> windows_sys::core::BOOL {
        // SAFETY: `found` is the address of `windows_of`'s list, alive during the call.
        unsafe { (*(found as *mut Vec<HWND>)).push(hwnd) };
        1
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during the call, and `found` outlives it.
    unsafe { EnumThreadWindows(id, Some(add), &raw mut found as LPARAM) };
    found
}

/// The top-level windows of thread `id` that this program made, not Windows or a library.
fn own_windows_of(id: u32) -> Vec<HWND> {
    // SAFETY: the program's own module, which stays loaded.
    let own = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let mut windows = windows_of(id);
    // SAFETY: a plain call; a window that went meanwhile makes it fail harmlessly.
    // GetWindowLongPtrW is GetWindowLongW on 32-bit Windows, as wide as a handle there: hence the
    // cast.
    windows.retain(|hwnd| unsafe { GetWindowLongPtrW(*hwnd, GWLP_HINSTANCE) as usize == own });
    windows
}

/// Destroy the windows this program made on this thread: a start that failed leaves winit's own
/// window, which lives as long as its event loop, and the main window, whose end winit only
/// posts. Nothing serves them once the event loop has returned. They end through their own
/// procedures, which then only note it. Windows' own on the thread (input methods, COM) stay.
pub fn destroy_left_windows() {
    for hwnd in own_windows_of(super::thread_id()) {
        // SAFETY: this thread's own window; one that went with another makes the call fail
        // harmlessly.
        unsafe { DestroyWindow(hwnd) };
    }
}

/// Answer what other programs and Windows sent to this thread's windows meanwhile. Only after
/// [`destroy_left_windows`]: winit's procedures panic at a paint once their event loop has
/// returned.
pub fn answer_messages() {
    // SAFETY: MSG is plain data, filled by PeekMessageW before it is read; the calls take this
    // thread's messages only.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }
}

/// Can anybody see a window of this process? Not when a service or a task without a desktop
/// started it: its window station is then an invisible one, and a box there waits for ever.
pub fn can_be_seen() -> bool {
    // SAFETY: plain data, all-zero is a valid value; its size is given with it, and the station's
    // handle is the process's own, not to be closed.
    unsafe {
        let mut flags: USEROBJECTFLAGS = std::mem::zeroed();
        let read = GetUserObjectInformationW(
            GetProcessWindowStation(),
            UOI_FLAGS,
            (&raw mut flags).cast(),
            std::mem::size_of::<USEROBJECTFLAGS>() as u32,
            std::ptr::null_mut(),
        );
        // Not told: as on a desktop.
        read == 0 || flags.dwFlags & WSF_VISIBLE as u32 != 0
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nowindow::{self, Message};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::StationsAndDesktops::{
        CreateDesktopW, CreateWindowStationW, HDESK, SetProcessWindowStation, SetThreadDesktop,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, SMTO_NORMAL, SendMessageTimeoutW, WM_NULL, WM_QUERYENDSESSION,
    };

    const GENERIC_ALL: u32 = 0x1000_0000;
    /// How long a window has to answer, in milliseconds: only one that never will takes it all.
    const HANG: u32 = 60_000;

    /// Run the ignored test `name` of this file as a process of its own: what it changes (the
    /// event loop, the window station) is once per process.
    fn run_child(name: &str) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("win32::message::tests::{name}"),
                "--ignored",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
    }

    /// A message nobody sees, open until it is told to close.
    struct Unseen(Arc<AtomicBool>);

    impl Message for Unseen {
        fn is_open(&self) -> bool {
            !self.0.load(Ordering::SeqCst)
        }
        fn come_forward(&self) {}
        fn close(&self) {}
    }

    /// A hidden window of Windows' own on this thread, as the input methods and COM make them:
    /// not this program's, so it stays, and only answers while its messages are taken.
    fn windows_own_window() -> HWND {
        let (class, user32) = (
            super::super::wide("STATIC"),
            super::super::wide("user32.dll"),
        );
        // SAFETY: NUL-terminated names that outlive the calls; the window ends with its thread.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(user32.as_ptr()),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null(), "{}", io::Error::last_os_error());
        hwnd
    }

    /// While the message is open, no window of the failed start is left, and one of Windows' own
    /// on its thread answers what it is sent.
    #[test]
    fn a_failed_start_answers_windows_while_the_message_is_open() {
        run_child("a_failed_start");
    }

    /// The other test's process: eframe's real start, on a desktop of its own that nobody sees,
    /// failing as the app is made (or before, where OpenGL is too old).
    #[test]
    #[ignore = "a test runs it as a process of its own"]
    fn a_failed_start() {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        let name = super::super::wide(&format!("mcl-test-{}", std::process::id()));
        // SAFETY: a NUL-terminated name; kept until the process ends.
        let desktop: HDESK = unsafe {
            CreateDesktopW(
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                GENERIC_ALL,
                std::ptr::null(),
            )
        };
        assert!(!desktop.is_null(), "{}", io::Error::last_os_error());
        let desktop = desktop as usize;
        // SAFETY: the desktop's handle, on a thread that has no window yet. Without it no window
        // may be made: it would be on the desktop people see.
        let enter = move || unsafe {
            assert_ne!(
                SetThreadDesktop(desktop as HDESK),
                0,
                "not on its own desktop"
            );
        };
        let close = Arc::new(AtomicBool::new(false));
        let (told, failed) = std::sync::mpsc::channel();
        let message = close.clone();
        let app = std::thread::spawn(move || {
            enter();
            let options = eframe::NativeOptions {
                event_loop_builder: Some(Box::new(|b| {
                    b.with_any_thread(true);
                })),
                ..Default::default()
            };
            let no = nowindow::open(|_| {
                eframe::run_native("test", options, Box::new(|_| Err("on purpose".into())))
            })
            .expect_err("the start didn't fail");
            let id = crate::win32::thread_id();
            let left = own_windows_of(id).len();
            let windows_own = windows_own_window() as usize;
            let (_tx, inbox) = crate::instance::Inbox::fake();
            nowindow::tell(&no, None, &inbox, |_, _| {
                told.send((id, left, windows_own, no.why.clone())).unwrap();
                Some(Unseen(message.clone()))
            });
        });
        // Told as the message opens.
        let (id, left, windows_own, why) = failed.recv().expect("the message opened");
        assert!(left > 0, "the failed start left no window ({why})");
        enter();
        let still = own_windows_of(id).len();
        let windows_own_stays = windows_of(id).contains(&(windows_own as HWND));
        let mut silent = Vec::new();
        for hwnd in windows_of(id) {
            for message in [WM_NULL, WM_QUERYENDSESSION] {
                let mut answer = 0;
                // SAFETY: a window that went meanwhile makes the call fail; `answer` outlives it.
                let answered = unsafe {
                    SendMessageTimeoutW(hwnd, message, 0, 0, SMTO_NORMAL, HANG, &mut answer)
                };
                let e = io::Error::last_os_error();
                // 1460: no answer in time.
                if answered == 0 && e.raw_os_error() == Some(1460) {
                    silent.push(message);
                }
            }
        }
        close.store(true, Ordering::SeqCst);
        app.join().unwrap();
        assert_eq!(still, 0, "of {left} windows of the failed start ({why})");
        assert!(windows_own_stays, "a window of Windows' own was destroyed");
        assert!(silent.is_empty(), "no answer to {silent:?} ({why})");
    }

    /// A process on an invisible window station, as a service's, shows no message.
    #[test]
    fn a_message_nobody_could_see_is_known() {
        run_child("an_invisible_station");
    }

    #[test]
    #[ignore = "a test runs it as a process of its own"]
    fn an_invisible_station() {
        // SAFETY: a station of the system's naming, kept until the process ends.
        unsafe {
            let station = CreateWindowStationW(std::ptr::null(), 0, GENERIC_ALL, std::ptr::null());
            assert!(!station.is_null(), "{}", io::Error::last_os_error());
            assert_ne!(SetProcessWindowStation(station), 0);
        }
        assert!(!can_be_seen());
    }
}
