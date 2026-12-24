//! The first step of every start ([`step`]), whatever the program is started as: where it looks for
//! the libraries it asks for. The ones meant here are Windows' own, so they come from Windows' folder.
//! The few in tests/start.rs' list are loaded by Windows before this, and so is whatever they pass
//! the program's imports on to: that test follows both.
//!
//! - One asked for by its name alone comes from there ([`system_dlls_only`]).
//! - One the linker leaves for its first use (build.rs, `LATE`) is loaded by its full path
//!   ([`late`]), on every Windows.
//! - OpenGL's is loaded by its full path before the window is made ([`opengl`]): Windows' own, or
//!   the software one of a test copy.
//!
//! All of this is for this program alone. A helper is a run of it and does the same for itself.
//! Somebody else's program that is started from here takes none of it over (seen on Windows 7 and
//! 11): it looks for its libraries as it always does, and nothing here watches over that.

use std::ffi::{CStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_WITH_ALTERED_SEARCH_PATH,
    LoadLibraryExW, SetDllDirectoryW,
};

use crate::nowindow::{Cause, NoWindow};

/// What the first step came to, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    /// Windows' folder only.
    Windows,
    /// This Windows can't be told so (Windows 7 without its update KB2533623).
    AsBefore,
    /// This Windows has the setting and refused it.
    Refused,
    /// Left out on purpose (`MCL_FIRST_STEP=off`, debug and `dev` builds).
    LeftOut,
}

/// What [`step`] came to; empty before it.
static SEARCH: OnceLock<Search> = OnceLock::new();

/// The library [`opengl`] loaded (its handle).
static OPENGL: OnceLock<usize> = OnceLock::new();

/// Names another OpenGL library for the window; a setting of the account's, not of the person's.
const OPENGL_NAME: &str = "GLUTIN_WGL_OPENGL_DLL";

const OPENGL_FILE: &str = "opengl32.dll";

/// Windows' own libraries that the crates used here, or Windows for them, ask for by name (glutin's
/// OpenGL apart, see [`opengl`]): advapi32 passes the random numbers on to cryptbase, and a message
/// box asks for dwmapi and uxtheme. Loaded ahead, each is the one they get.
const BY_NAME: [&str; 4] = ["cryptbase.dll", "dbghelp.dll", "dwmapi.dll", "uxtheme.dll"];

/// The very first line of the program, before it reads its command line or has a second thread.
/// [`may_start`] says whether the run goes on.
pub fn step() -> Search {
    if without_the_update() {
        return step_with(|_| None);
    }
    step_with(super::own::kernel32)
}

/// A function of kernel32, by its name; none when this Windows lacks it.
type LookUp = fn(&CStr) -> Option<unsafe extern "system" fn() -> isize>;

fn step_with(look_up: LookUp) -> Search {
    *SEARCH.get_or_init(|| {
        if switched("off") {
            return Search::LeftOut;
        }
        // SAFETY: on Windows, `remove_var` is safe with other threads too.
        unsafe { std::env::remove_var(OPENGL_NAME) };
        let search = system_dlls_only(look_up);
        if search != Search::Windows {
            not_in_the_working_folder();
            for name in BY_NAME {
                windows_own(name);
            }
        }
        search
    })
}

/// Whether this run may go on, asked right after [`step`], before anything else is done: with
/// administrator rights, or when Windows doesn't say, only on a Windows that took the setting.
pub fn may_start() -> Result<(), NoWindow> {
    let elevated = if without_the_update() {
        Some(true)
    } else {
        super::is_elevated()
    };
    allowed(SEARCH.get().copied(), elevated)
}

fn allowed(search: Option<Search>, elevated: Option<bool>) -> Result<(), NoWindow> {
    let (cause, why) = match search {
        Some(Search::Windows | Search::LeftOut) => return Ok(()),
        Some(_) if elevated == Some(false) => return Ok(()),
        Some(Search::AsBefore) => (
            Cause::Update,
            "started as administrator on a Windows without KB2533623",
        ),
        Some(Search::Refused) => (
            Cause::Other,
            "started as administrator, and Windows refused where to look for libraries",
        ),
        None => (Cause::Other, "the first step wasn't taken"),
    };
    Err(NoWindow {
        cause,
        why: why.into(),
    })
}

/// A library asked for by its name isn't looked for in the working folder any more. Every Windows has
/// this one.
fn not_in_the_working_folder() {
    let nothing = super::wide("");
    // SAFETY: a NUL-terminated text.
    unsafe { SetDllDirectoryW(nothing.as_ptr()) };
}

/// `MCL_FIRST_STEP` (debug and `dev` builds): `off` is a copy to compare with, when a driver or
/// another program's part in ours goes wrong; `update` is for [`without_the_update`].
fn switched(to: &str) -> bool {
    cfg!(any(debug_assertions, feature = "dev"))
        && std::env::var_os("MCL_FIRST_STEP").is_some_and(|v| v == to)
}

/// A test copy that starts as an administrator's does on a Windows 7 without the update.
fn without_the_update() -> bool {
    switched("update")
}

/// A library asked for by its name from now on comes from Windows' folder alone, when this Windows
/// has the setting (Windows 7 needs its update KB2533623) and takes it.
/// It is looked up, never imported: the program has to start without it.
fn system_dlls_only(look_up: LookUp) -> Search {
    type SetDirectories = unsafe extern "system" fn(u32) -> i32;
    let Some(f) = look_up(c"SetDefaultDllDirectories") else {
        return Search::AsBefore;
    };
    // SAFETY: SetDefaultDllDirectories' signature: flags in, a BOOL out.
    let taken = unsafe {
        let set = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetDirectories>(f);
        set(LOAD_LIBRARY_SEARCH_SYSTEM32) != 0
    };
    if taken {
        Search::Windows
    } else {
        Search::Refused
    }
}

/// Windows' own folder of libraries, from Windows, never from a variable.
fn windows_folder() -> Option<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 260];
    // SAFETY: `buf` holds its length in characters.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n != 0 && n < buf.len()).then(|| OsString::from_wide(&buf[..n]).into())
}

/// The library at `path` (a full one), loaded for the rest of the run. The ones it needs come from
/// its own folder, then from Windows'.
fn load(path: &Path) -> std::io::Result<HMODULE> {
    let flags = if SEARCH.get() == Some(&Search::Windows) {
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32
    } else {
        // Every Windows has this one.
        LOAD_WITH_ALTERED_SEARCH_PATH
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated full path; the library is never let go of.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), flags) };
    if module.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    Ok(module)
}

/// Windows' own library `name` (a file name), by its full path; none when this Windows lacks it.
pub fn windows_own(name: &str) -> Option<HMODULE> {
    load(&windows_folder()?.join(name)).ok()
}

/// Loads OpenGL's library for the window, before the window is made: Windows' own, or the one in
/// `folder` (a full path). The window's code asks for it by its name and gets this one, since it
/// is loaded already. The first call that works counts.
pub fn opengl(folder: Option<&Path>) -> Result<(), String> {
    if SEARCH.get() == Some(&Search::LeftOut) {
        return Ok(());
    }
    let folder = match folder {
        Some(folder) if folder.is_absolute() => folder.to_path_buf(),
        Some(folder) => return Err(format!("{}: not a full path", folder.display())),
        None => windows_folder().ok_or("Windows' folder isn't known")?,
    };
    let path = folder.join(OPENGL_FILE);
    let module = load(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    OPENGL.get_or_init(|| module as usize);
    Ok(())
}

/// `MCL_OPENGL=<folder>` (debug and `dev` builds): the folder of the OpenGL library a test copy
/// draws with, for a test machine without a graphics driver.
pub fn test_opengl() -> Option<PathBuf> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var_os("MCL_OPENGL")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The app's part, before its window is made. An error: there is to be no window.
pub fn before_the_window() -> Result<(), NoWindow> {
    tracing::info!("the first step: {:?}", SEARCH.get());
    opengl(test_opengl().as_deref()).map_err(|why| NoWindow {
        cause: Cause::Graphics,
        why: format!("OpenGL's library can't be loaded: {why}"),
    })
}

/// Which OpenGL library the window that was just made draws with, for the log.
pub fn log_the_window_s() {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let name = super::wide(OPENGL_FILE);
    let mut path = [0u16; 1024];
    // SAFETY: a NUL-terminated name; `path` holds its length. The library is never let go of.
    let n = unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            0
        } else {
            GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32)
        }
    };
    tracing::info!(
        "the window draws with {}; libraries loaded at their first use so far: {}",
        String::from_utf16_lossy(&path[..n as usize]),
        LATE.load(Ordering::Relaxed)
    );
}

/// How many libraries [`late`] was asked for.
static LATE: AtomicU32 = AtomicU32::new(0);

/// What the linker's helper tells of a library at its first use (delayimp.h, `DelayLoadInfo`), as
/// far as it is read here.
#[repr(C)]
struct Late {
    size: u32,
    table: *const c_void,
    function: *const c_void,
    /// Its file name, NUL-terminated.
    name: *const std::ffi::c_char,
}

type Hook = unsafe extern "system" fn(u32, *const Late) -> *mut c_void;

/// The linker's helper asks this before it loads a library: it goes by the variable's name, which
/// build.rs has the linker look for here before it takes the helper's own, empty one.
#[cfg(target_env = "msvc")]
#[allow(non_upper_case_globals)]
#[unsafe(no_mangle)]
#[used]
static __pfnDliNotifyHook2: Option<Hook> = Some(late);

/// A library at its first use: the one [`opengl`] loaded, or Windows' own by its full path. Null
/// leaves it to the helper, which looks for it by its name.
unsafe extern "system" fn late(what: u32, info: *const Late) -> *mut c_void {
    /// `dliNotePreLoadLibrary`.
    const BEFORE_IT_LOADS: u32 = 1;
    if what != BEFORE_IT_LOADS || SEARCH.get() == Some(&Search::LeftOut) {
        return std::ptr::null_mut();
    }
    LATE.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the helper's own structure, valid during the call; the name is NUL-terminated.
    let name = unsafe { CStr::from_ptr((*info).name) };
    let Ok(name) = name.to_str() else {
        return std::ptr::null_mut();
    };
    if name.eq_ignore_ascii_case(OPENGL_FILE)
        && let Some(module) = OPENGL.get()
    {
        return *module as *mut c_void;
    }
    match windows_folder().map(|folder| load(&folder.join(name))) {
        Some(Ok(module)) => module,
        // By name it can only come from Windows' folder too.
        _ if SEARCH.get() == Some(&Search::Windows) => std::ptr::null_mut(),
        // The program can't go on without it: the panic says so (in a crash
        // report too, once the app makes them) and ends it: nothing unwinds into the helper.
        Some(Err(e)) => panic!("Windows' own library {name} can't be loaded: {e}"),
        None => panic!("{name} can't be loaded: Windows' folder isn't known"),
    }
}

#[cfg(test)]
mod tests;
