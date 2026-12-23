//! Windows-only calls (the one module allowed `unsafe`): what the header's system line shows,
//! GDI text, the title bar's theme and Windows' app theme, and System Info's readers (the
//! traits of mcl-sysinfo, answered here).
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// The change engine's Windows side (#18): `mcl_changes::System` for real, in a file of its own
/// (`win32/changes.rs`), part of this module.
pub mod changes;

/// The administrators' folder, for what no other program may change or read (#177, #19), in a file
/// of its own.
// Taken by nothing but its tests until the elevated copy's settings and the engine move there.
#[cfg_attr(not(test), expect(dead_code))]
pub mod admin_home;

/// This program held for the run and started safely as its own helper (#124), in a file of its
/// own (`win32/own.rs`).
pub mod own;

/// A plain message box, for when there is no window (#99), in a file of its own too.
pub mod message;

/// What System Info's Network page asks Windows (#77), in a file of its own too.
pub mod network;
/// What the Tools pages' lists ask Windows (#22), in a file of its own too.
pub mod programs;
/// What System Info's Storage page asks Windows (#77), in a file of its own too.
pub mod storage;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A REG_SZ value under HKEY_LOCAL_MACHINE, if present.
fn reg_string(key: &str, value: &str) -> Option<String> {
    reg_string_in(HKEY_LOCAL_MACHINE, key, value)
}

/// A REG_SZ value under `root`, if present.
fn reg_string_in(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (k, v) = (wide(key), wide(value));
    let mut buf = vec![0u16; 512];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: k and v are NUL-terminated; buf is `len` bytes long and outlives the call.
    let r = unsafe {
        RegGetValueW(
            root,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    let n = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]).trim().to_string())
}

fn ram_gb() -> Option<f64> {
    // SAFETY: MEMORYSTATUSEX is plain data; all-zero is a valid value.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: m is a valid, sized MEMORYSTATUSEX.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    Some(m.ullTotalPhys as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// A processor's name without trademark marks or doubled spaces: "Intel(R) Core(TM) i5" reads
/// "Intel Core i5".
fn clean_cpu_name(s: &str) -> String {
    let s = s
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .replace("(r)", "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Windows 11 Pro 64-bit" and "CPU, RAM, GPU" for the header's right side.
pub fn system_lines() -> (String, String) {
    let cur = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let mut os = reg_string(cur, "ProductName").unwrap_or_else(|| "Windows".into());
    // Windows 11 still says "Windows 10" in ProductName; its build number tells.
    let build: u32 = reg_string(cur, "CurrentBuildNumber")
        .and_then(|b| b.parse().ok())
        .unwrap_or(0);
    if build >= 22000 {
        os = os.replacen("Windows 10", "Windows 11", 1);
    }
    let bits = if cfg!(target_pointer_width = "64") {
        "64-bit"
    } else {
        "32-bit"
    };
    let cpu = reg_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .map(|c| clean_cpu_name(&c))
    .unwrap_or_default();
    let gpu = reg_string(
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000",
        "DriverDesc",
    )
    .unwrap_or_default();
    let ram = ram_gb()
        .map(|g| format!("{:.1}GB RAM", g.round()))
        .unwrap_or_default();
    let parts: Vec<String> = [cpu, ram, gpu]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    (format!("{os} {bits}"), parts.join(", "))
}

// ---- Text drawn by GDI, as classic Win32 controls draw it (ClearType), for exact pixels. ----

use std::ffi::c_void;
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, FF_DONTCARE, GdiFlush, GetTextExtentPoint32W,
    GetTextMetricsW, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor,
    TEXTMETRICW, TRANSPARENT, TextOutW,
};

/// One string drawn by GDI on an opaque background: RGBA pixels, `pad` px of margin on each side
/// of the text cell (ClearType fringes may spill one pixel past it), the advance width and the
/// cell's height and ascent. Every size is in device pixels: the font's own.
pub struct GdiText {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub pad: i32,
    pub advance: i32,
    pub ascent: i32,
}

/// The margin at 100 % scale.
pub const GDI_PAD: i32 = 2;

#[allow(clippy::too_many_arguments)]
pub fn gdi_text(
    text: &str,
    face: &str,
    px: i32,
    bold: bool,
    underline: bool,
    fg: [u8; 3],
    bg: [u8; 3],
    pad: i32,
) -> GdiText {
    let t: Vec<u16> = text.encode_utf16().collect();
    let facew = wide(face);
    // SAFETY: every handle created here is selected out and deleted before returning; the DIB's
    // bits are read only while the DIB is alive, within its w*h size.
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let font = CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { 700 } else { 400 },
            0,
            u32::from(underline),
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            facew.as_ptr(),
        );
        let old_font = SelectObject(dc, font as HGDIOBJ);
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(dc, &mut tm);
        let w = (sz.cx + 2 * pad).max(1);
        let h = tm.tmHeight.max(1);
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h; // top-down
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dib = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        let n = (w * h) as usize;
        let mut rgba = vec![0u8; n * 4];
        if !dib.is_null() && !bits.is_null() {
            let old_bmp = SelectObject(dc, dib as HGDIOBJ);
            let px32 = std::slice::from_raw_parts_mut(bits as *mut u32, n);
            let bgv = (u32::from(bg[0]) << 16) | (u32::from(bg[1]) << 8) | u32::from(bg[2]);
            px32.fill(bgv);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(
                dc,
                u32::from(fg[0]) | (u32::from(fg[1]) << 8) | (u32::from(fg[2]) << 16),
            );
            TextOutW(dc, pad, 0, t.as_ptr(), t.len() as i32);
            GdiFlush();
            for (i, v) in px32.iter().enumerate() {
                rgba[i * 4] = (v >> 16) as u8;
                rgba[i * 4 + 1] = (v >> 8) as u8;
                rgba[i * 4 + 2] = *v as u8;
                rgba[i * 4 + 3] = 255;
            }
            SelectObject(dc, old_bmp);
            DeleteObject(dib as HGDIOBJ);
        }
        SelectObject(dc, old_font);
        DeleteObject(font as HGDIOBJ);
        DeleteDC(dc);
        GdiText {
            w: w as usize,
            h: h as usize,
            rgba,
            pad,
            advance: sz.cx,
            ascent: tm.tmAscent,
        }
    }
}

/// The title bar's theme the app set last, for [`keep_title_bar`].
static TITLE_BAR_DARK: AtomicBool = AtomicBool::new(false);
/// The main window's own window procedure, which [`keep_title_bar`] hands every message to; 0
/// until it is in place.
static WINDOW_PROC: AtomicIsize = AtomicIsize::new(0);
/// The main window's handle once [`title_bar`] has seen it (0 before): the clipboard's owner when
/// the report is copied ([`copy_text`]).
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Draws the main window's title bar dark or light, as the app's theme, and keeps it so
/// ([`keep_title_bar`]). Windows 10 1809+ and 11 only: Windows 7 and 8 have no dark title bar and
/// refuse the attribute, which changes nothing there.
pub fn title_bar(h: &impl raw_window_handle::HasWindowHandle, dark: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_WNDPROC, SetWindowLongPtrW};
    let Some(w) = hwnd_of(h) else {
        return;
    };
    TITLE_BAR_DARK.store(dark, Ordering::Relaxed);
    MAIN_WINDOW.store(w as isize, Ordering::Relaxed);
    set_title_bar(w, dark);
    if WINDOW_PROC.load(Ordering::Relaxed) == 0 {
        let new: KeepTitleBar = keep_title_bar;
        // SAFETY: on the window's own thread (eframe's, the only one that draws it); the new
        // procedure hands every message on to the one it replaces. SetWindowLongPtrW is
        // SetWindowLongW on 32-bit Windows, hence the casts.
        let old = unsafe { SetWindowLongPtrW(w, GWLP_WNDPROC, new as usize as _) };
        WINDOW_PROC.store(old as isize, Ordering::Relaxed);
    }
}

/// Sets DWM's dark title bar attribute of `w`.
fn set_title_bar(w: windows_sys::Win32::Foundation::HWND, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let on: i32 = i32::from(dark);
    // SAFETY: the handle is the live window's; the value is a 4-byte BOOL.
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20; 19 on Windows 10 before 20H1).
        for attr in [20u32, 19] {
            DwmSetWindowAttribute(w, attr, (&on as *const i32).cast(), 4);
        }
    }
}

type KeepTitleBar = unsafe extern "system" fn(
    windows_sys::Win32::Foundation::HWND,
    u32,
    windows_sys::Win32::Foundation::WPARAM,
    windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT;

/// The main window's procedure in front of winit's: after winit has handled a change of Windows'
/// settings (`WM_SETTINGCHANGE`, sent for many settings, not only the theme), where it themes the
/// window as Windows' app mode again and asks for no new frame, the title bar is set back to the
/// app's theme. A real change of Windows' theme then reaches the app as a new frame (app.rs).
///
/// It also hears the session's end for the settings and the crash monitor ([`on_session_end`]):
/// Windows asks (`WM_QUERYENDSESSION`) before it logs off or shuts down, and says when that was called off
/// (`WM_ENDSESSION` with no). winit answers neither itself; the answer stays winit's.
unsafe extern "system" fn keep_title_bar(
    w: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wp: windows_sys::Win32::Foundation::WPARAM,
    lp: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, WM_ENDSESSION, WM_QUERYENDSESSION, WM_SETTINGCHANGE,
        WNDPROC,
    };
    match msg {
        WM_QUERYENDSESSION => session_ending(true),
        // Called off, or going through (once more: something may have changed since the question).
        WM_ENDSESSION => session_ending(wp != 0),
        _ => {}
    }
    let prev = WINDOW_PROC.load(Ordering::Relaxed);
    // SAFETY: `prev` is the procedure SetWindowLongPtrW returned for this window, a WNDPROC.
    let r = unsafe {
        if prev == 0 {
            DefWindowProcW(w, msg, wp, lp)
        } else {
            let prev: WNDPROC = std::mem::transmute::<isize, WNDPROC>(prev);
            CallWindowProcW(prev, w, msg, wp, lp)
        }
    };
    if msg == WM_SETTINGCHANGE {
        set_title_bar(w, TITLE_BAR_DARK.load(Ordering::Relaxed));
    }
    r
}

/// Who hears that Windows is ending the session (`true`) or called it off (`false`).
static SESSION_END: std::sync::Mutex<Vec<fn(bool)>> = std::sync::Mutex::new(Vec::new());

/// Tell `told` when Windows is about to end the session (log off, restart, shut down: `true`)
/// and when that was called off (`false`), from the main window's procedure. The crash monitor
/// then takes the app's end for the session's, not for an unexplained exit; the settings save what
/// waits. In the order they asked to be told. `true` comes twice, before the end and at it.
pub fn on_session_end(told: fn(bool)) {
    let mut all = SESSION_END.lock().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|t| std::ptr::fn_addr_eq(*t, told)) {
        all.push(told);
    }
}

fn session_ending(ending: bool) {
    // Not held while they run: one may take a moment.
    let all = SESSION_END
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    for told in all {
        told(ending);
    }
}

/// Tests: a message-only window (never on a screen) with the main window's procedure, sent
/// Windows' question before the session ends, then what follows it.
#[cfg(test)]
pub fn end_session_of_a_window(between: impl FnOnce()) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GWLP_WNDPROC, HWND_MESSAGE, SendMessageW,
        SetWindowLongPtrW, WM_ENDSESSION, WM_QUERYENDSESSION,
    };
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let none = std::ptr::null_mut();
    // SAFETY: the class is a NUL-terminated system class; the window is this thread's, gets this
    // module's own procedure, is sent two plain messages and is destroyed here.
    unsafe {
        let name = class.as_ptr();
        let w = CreateWindowExW(
            0,
            name,
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            none,
            none,
            std::ptr::null(),
        );
        assert!(!w.is_null(), "no window");
        let new: KeepTitleBar = keep_title_bar;
        SetWindowLongPtrW(w, GWLP_WNDPROC, new as usize as _);
        assert_ne!(SendMessageW(w, WM_QUERYENDSESSION, 0, 0), 0, "refused");
        between();
        SendMessageW(w, WM_ENDSESSION, 1, 0);
        DestroyWindow(w);
    }
}

/// Whether a window's title bar is drawn dark (DWM attribute 20, as [`title_bar`] sets it), read
/// back from DWM. `None` where DWM doesn't know attribute 20: Windows 7 and 8 (no dark title bar
/// at all) and Windows 10 before 20H1 (which used 19); there the attribute is only ever set.
pub fn title_bar_dark(h: &impl raw_window_handle::HasWindowHandle) -> Option<bool> {
    use windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute;
    let w = hwnd_of(h)?;
    let mut on: i32 = 0;
    // SAFETY: the handle is the live window's; `on` is a 4-byte BOOL buffer of the size given.
    let r = unsafe { DwmGetWindowAttribute(w, 20, (&mut on as *mut i32).cast(), 4) };
    (r == 0).then_some(on != 0)
}

/// Whether Windows' apps are dark: `AppsUseLightTheme` is 0 under the user's Personalize key
/// (Windows 10 and 11). Absent (Windows 7 and 8) or unreadable: light.
pub fn apps_use_dark_theme() -> bool {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let k = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let v = wide("AppsUseLightTheme");
    let mut val: u32 = 1;
    let mut len = std::mem::size_of::<u32>() as u32;
    // SAFETY: k and v are NUL-terminated; val is a 4-byte buffer of `len` bytes.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER as HKEY,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut val as *mut u32).cast(),
            &mut len,
        )
    };
    r == 0 && val == 0
}

/// The lines one notch of the mouse wheel scrolls, as Windows is set (Mouse settings, "Choose how
/// many lines to scroll each time"); `None` for "One screen at a time". Read when the wheel
/// turns, so a change of the setting applies at once. Adapted from Mister Download Manager's.
pub fn wheel_lines() -> Option<f32> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETWHEELSCROLLLINES, SystemParametersInfoW,
    };
    let mut lines: u32 = 3;
    // SAFETY: a plain query into a u32 it writes.
    let ok =
        unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0) };
    match lines {
        _ if ok == 0 => Some(3.0),
        // WHEEL_PAGESCROLL
        u32::MAX => None,
        n => Some(n as f32),
    }
}

/// Whose rules a sort key follows: the user's language (the lists), or the same on every PC
/// (tests).
#[derive(Clone, Copy, Debug)]
pub enum Collation {
    User,
    // Only the tests sort by it.
    #[cfg_attr(not(test), allow(dead_code))]
    Invariant,
}

/// `s`'s sort key as the language `by` names sorts text (#111): letters without regard to case,
/// accented letters with their own (É with E, not after Z), and the numbers inside a name by
/// value ("Item 2" before "Item 10"), as Explorer sorts names. Keys compare byte by byte.
/// `LCMapStringW` has been there since Windows 2000, `SORT_DIGITSASNUMBERS` since Windows 7;
/// `None` if Windows can't make the key.
pub fn sort_key(s: &str, by: Collation) -> Option<Vec<u8>> {
    use windows_sys::Win32::Globalization::{
        LCMAP_SORTKEY, LCMapStringW, LOCALE_USER_DEFAULT, NORM_IGNORECASE, SORT_DIGITSASNUMBERS,
    };
    // The invariant locale, MAKELCID(LANG_INVARIANT, SORT_DEFAULT) (windows-sys has no name for
    // it).
    const LOCALE_INVARIANT: u32 = 0x007F;
    let locale = match by {
        Collation::User => LOCALE_USER_DEFAULT,
        Collation::Invariant => LOCALE_INVARIANT,
    };
    let wide: Vec<u16> = s.encode_utf16().collect();
    if wide.is_empty() {
        return Some(Vec::new());
    }
    let len = i32::try_from(wide.len()).ok()?;
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE | SORT_DIGITSASNUMBERS;
    // SAFETY: the source is `len` UTF-16 units; with no destination Windows only counts the
    // key's bytes.
    let need = unsafe { LCMapStringW(locale, flags, wide.as_ptr(), len, std::ptr::null_mut(), 0) };
    if need <= 0 {
        return None;
    }
    let mut key = vec![0u8; need as usize];
    // SAFETY: a sort key is written as bytes into the `need` bytes given (the destination's
    // size counts bytes for LCMAP_SORTKEY).
    let got = unsafe {
        LCMapStringW(
            locale,
            flags,
            wide.as_ptr(),
            len,
            key.as_mut_ptr().cast(),
            need,
        )
    };
    if got <= 0 {
        return None;
    }
    key.truncate(got as usize);
    Some(key)
}

// ---- System Info's readers (#77): read-only, nothing here writes. ----

/// The quick facts the Summary shows for categories without their own readers yet: the
/// registry and one system call each, well under 50 ms.
pub fn basics() -> mcl_sysinfo::summary::Basics {
    use mcl_sysinfo::summary::Device;
    let join = |parts: [Option<String>; 3]| {
        parts
            .into_iter()
            .flatten()
            .filter(|s| !mcl_sysinfo::smbios::placeholder(s))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
    // SAFETY: MEMORYSTATUSEX is plain data; all-zero is a valid value.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: m is a valid, sized MEMORYSTATUSEX.
    let mem = (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(m);
    // Each display adapter's driver (the class's numbered subkeys).
    let mut gpus: Vec<Device> = Vec::new();
    for n in 0..16 {
        let key = format!(
            r"SYSTEM\CurrentControlSet\Control\Class\{{4d36e968-e325-11ce-bfc1-08002be10318}}\{n:04}"
        );
        if let Some(d) = reg_string(&key, "DriverDesc")
            && !gpus.iter().any(|g| g.name == d)
        {
            gpus.push(Device::new(d, None));
        }
    }
    // The disk driver lists its disks as device ids ("SCSI\Disk&Ven_X&Prod_MODEL\..."); the model
    // is the Prod_ part.
    let model = |id: &str| -> Option<String> {
        let p = id.split('&').find_map(|part| part.strip_prefix("Prod_"))?;
        let p = p.split('\\').next()?.replace('_', " ");
        Some(p.trim().to_string())
    };
    // Each with its own icon, by its device id (#87).
    let list = |service: &str, max: u32| -> Vec<Device> {
        (0..max)
            .filter_map(|i| {
                reg_string(
                    &format!(r"SYSTEM\CurrentControlSet\Services\{service}\Enum"),
                    &i.to_string(),
                )
            })
            .filter_map(|id| {
                let name = model(&id)?;
                Some(Device::new(
                    name,
                    Some(mcl_sysinfo::model::icon::device(&id)),
                ))
            })
            .collect()
    };
    mcl_sysinfo::summary::Basics {
        os: windows_version(),
        ram_total: mem.map(|m| m.ullTotalPhys),
        ram_free: mem.map(|m| m.ullAvailPhys),
        board: join([
            reg_string(bios, "BaseBoardManufacturer"),
            reg_string(bios, "BaseBoardProduct"),
            reg_string(bios, "BaseBoardVersion"),
        ]),
        system: join([
            reg_string(bios, "SystemManufacturer"),
            reg_string(bios, "SystemProductName"),
            None,
        ]),
        bios: join([
            reg_string(bios, "BIOSVendor"),
            reg_string(bios, "BIOSVersion"),
            reg_string(bios, "BIOSReleaseDate"),
        ]),
        gpus,
        disks: list("disk", 16),
        optical: list("cdrom", 8),
    }
}

/// Any value under HKEY_LOCAL_MACHINE: a string, a number or bytes.
fn reg_any(key: &str, value: &str) -> Option<mcl_sysinfo::cpu::RegValue> {
    use windows_sys::Win32::System::Registry::{RRF_NOEXPAND, RRF_RT_ANY};
    let (k, v) = (wide(key), wide(value));
    let mut kind = 0u32;
    let mut len = 0u32;
    // SAFETY: k and v are NUL-terminated; asks for the type and size only (no buffer).
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE as HKEY,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_ANY | RRF_NOEXPAND,
            &mut kind,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if r != 0 || len > 1 << 16 {
        return None;
    }
    let mut buf = vec![0u8; len as usize + 2];
    let mut len = buf.len() as u32;
    // SAFETY: as above, with `buf` of `len` bytes, which outlives the call.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE as HKEY,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_ANY | RRF_NOEXPAND,
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    buf.truncate(len as usize);
    reg_decode(kind, buf)
}

/// A registry value's bytes as what they hold, by their type: text (one or a list), a 32- or
/// 64-bit number, or bytes. A list stops at 256 entries.
fn reg_decode(kind: u32, buf: Vec<u8>) -> Option<mcl_sysinfo::cpu::RegValue> {
    use mcl_sysinfo::cpu::RegValue;
    use windows_sys::Win32::System::Registry::{
        REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_MULTI_SZ, REG_QWORD, REG_SZ,
    };
    let units = || -> Vec<u16> {
        buf.as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect()
    };
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let w: Vec<u16> = units().into_iter().take_while(|&c| c != 0).collect();
            Some(RegValue::Str(String::from_utf16_lossy(&w)))
        }
        REG_MULTI_SZ => Some(RegValue::Multi(
            units()
                .split(|&c| c == 0)
                .filter(|s| !s.is_empty())
                .take(256)
                .map(String::from_utf16_lossy)
                .collect(),
        )),
        REG_DWORD if buf.len() >= 4 => Some(RegValue::Dword(u32::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3],
        ]))),
        REG_QWORD if buf.len() >= 8 => {
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[..8]);
            Some(RegValue::Qword(u64::from_le_bytes(b)))
        }
        REG_BINARY => Some(RegValue::Binary(buf)),
        _ => None,
    }
}

/// What the CPU page asks Windows (mcl-sysinfo's cpu.rs). Every call exists on Windows 7 SP1.
pub struct CpuWin;

impl mcl_sysinfo::cpu::CpuSystem for CpuWin {
    fn build(&self) -> u32 {
        reg_string(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|b| b.parse().ok())
        .unwrap_or(0)
    }

    fn processor_info(&self) -> Option<Vec<u8>> {
        use windows_sys::Win32::System::SystemInformation::{
            GetLogicalProcessorInformationEx, RelationAll,
        };
        let mut len = 0u32;
        // SAFETY: asks for the size only (no buffer).
        unsafe { GetLogicalProcessorInformationEx(RelationAll, std::ptr::null_mut(), &mut len) };
        if len == 0 {
            return None;
        }
        // 8-byte aligned, as the records' affinity masks need.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: `buf` holds at least `len` bytes, aligned, and outlives the call.
        let ok = unsafe {
            GetLogicalProcessorInformationEx(RelationAll, buf.as_mut_ptr().cast(), &mut len)
        };
        if ok == 0 {
            return None;
        }
        let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
        Some(bytes[..len as usize].to_vec())
    }

    fn reg(&self, key: &str, value: &str) -> Option<mcl_sysinfo::cpu::RegValue> {
        reg_any(key, value)
    }

    fn feature(&self, pf: u32) -> bool {
        use windows_sys::Win32::System::Threading::IsProcessorFeaturePresent;
        // SAFETY: takes a number, returns a flag.
        unsafe { IsProcessorFeaturePresent(pf) != 0 }
    }

    fn smbios(&self) -> Option<Vec<u8>> {
        smbios_table()
    }

    fn on_processor(&self, lp: mcl_sysinfo::topology::Lp, f: &mut (dyn FnMut() + Send)) -> bool {
        use windows_sys::Win32::System::SystemInformation::GROUP_AFFINITY;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadGroupAffinity};
        // A short-lived thread of its own, so the caller's affinity is never changed.
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let ga = GROUP_AFFINITY {
                        Mask: 1usize << lp.number,
                        Group: lp.group,
                        Reserved: [0; 3],
                    };
                    // SAFETY: this thread's pseudo-handle and a valid GROUP_AFFINITY.
                    let ok = unsafe {
                        SetThreadGroupAffinity(GetCurrentThread(), &ga, std::ptr::null_mut())
                    };
                    if ok == 0 {
                        return false;
                    }
                    // Let the scheduler move the thread before it reads.
                    std::thread::yield_now();
                    f();
                    true
                })
                .join()
                .unwrap_or(false)
        })
    }

    fn clocks(&self) -> Option<(Vec<mcl_sysinfo::cpu::ClockSample>, bool)> {
        processor_clocks()
    }

    fn code_integrity(&self) -> Option<u32> {
        code_integrity_options()
    }
}

/// The firmware's SMBIOS tables as Windows keeps them (`GetSystemFirmwareTable('RSMB')`).
fn smbios_table() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;
    let rsmb = u32::from_be_bytes(*b"RSMB");
    // SAFETY: asks for the size only (no buffer).
    let len = unsafe { GetSystemFirmwareTable(rsmb, 0, std::ptr::null_mut(), 0) };
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: `buf` is `len` bytes long and outlives the call.
    let got = unsafe { GetSystemFirmwareTable(rsmb, 0, buf.as_mut_ptr(), len) };
    (got == len).then_some(buf)
}

/// The code integrity options (`SystemCodeIntegrityInformation`): test signing, memory
/// integrity and the others.
fn code_integrity_options() -> Option<u32> {
    use windows_sys::Wdk::System::SystemInformation::{
        NtQuerySystemInformation, SystemCodeIntegrityInformation,
    };
    // SYSTEM_CODEINTEGRITY_INFORMATION: its length, then the options.
    let mut info = [8u32, 0];
    // SAFETY: `info` is the 8-byte structure the class fills, and outlives the call.
    let st = unsafe {
        NtQuerySystemInformation(
            SystemCodeIntegrityInformation,
            info.as_mut_ptr().cast(),
            8,
            std::ptr::null_mut(),
        )
    };
    (st >= 0).then_some(info[1])
}

/// Each processor's effective clock from the performance counters (`\Processor Information`),
/// sampled twice 250 ms apart: `% Processor Performance` (Windows 8 on: includes boost), else
/// `% of Maximum Frequency` (Windows 7), times `Processor Frequency`.
fn processor_clocks() -> Option<(Vec<mcl_sysinfo::cpu::ClockSample>, bool)> {
    use windows_sys::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhOpenQueryW,
    };
    struct Query(isize);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: the query opened below, closed once.
            unsafe { PdhCloseQuery(self.0 as _) };
        }
    }
    let mut q = std::ptr::null_mut();
    // SAFETY: a real-time query (no log file); `q` receives its handle.
    if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut q) } != 0 {
        return None;
    }
    let query = Query(q as isize);
    let add = |path: &str| {
        let w = wide(path);
        let mut c = std::ptr::null_mut();
        // SAFETY: the open query, a NUL-terminated path; `c` receives the counter.
        (unsafe { PdhAddEnglishCounterW(query.0 as _, w.as_ptr(), 0, &mut c) } == 0).then_some(c)
    };
    let (pct, boost) = match add(r"\Processor Information(*)\% Processor Performance") {
        Some(c) => (c, true),
        None => (
            add(r"\Processor Information(*)\% of Maximum Frequency")?,
            false,
        ),
    };
    let freq = add(r"\Processor Information(*)\Processor Frequency")?;
    // SAFETY: the open query.
    unsafe { PdhCollectQueryData(query.0 as _) };
    std::thread::sleep(std::time::Duration::from_millis(250));
    // SAFETY: the open query.
    if unsafe { PdhCollectQueryData(query.0 as _) } != 0 {
        return None;
    }
    let read = |c: *mut core::ffi::c_void| pdh_array(c as isize);
    let pcts = read(pct as _)?;
    let freqs = read(freq as _)?;
    let samples = pcts
        .into_iter()
        .filter_map(|(instance, percent)| {
            let nominal = freqs.iter().find(|(n, _)| *n == instance)?.1;
            Some(mcl_sysinfo::cpu::ClockSample {
                instance,
                percent,
                nominal_mhz: nominal,
            })
        })
        .collect();
    Some((samples, boost))
}

/// A NUL-terminated UTF-16 string, copied.
///
/// # Safety
/// `p` is null or points at a NUL-terminated UTF-16 string.
unsafe fn take_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: the caller's promise: the string ends with a NUL.
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: `n` characters were just read.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}

/// One `\Processor Information`-style counter's values by instance, from the last two collects.
fn pdh_array(counter: isize) -> Option<Vec<(String, f64)>> {
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PdhGetFormattedCounterArrayW,
    };
    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    // Percentages past 100 (a core boosting past its nominal clock) stay as they are.
    const PDH_FMT_NOCAP100: u32 = 0x8000;
    let (mut size, mut count) = (0u32, 0u32);
    let fmt = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
    // SAFETY: asks for the size only.
    let r = unsafe {
        PdhGetFormattedCounterArrayW(
            counter as _,
            fmt,
            &mut size,
            &mut count,
            std::ptr::null_mut(),
        )
    };
    if r != PDH_MORE_DATA || size == 0 {
        return None;
    }
    // Items first, their names after them, in one buffer (8-byte aligned).
    let mut buf = vec![0u64; (size as usize).div_ceil(8)];
    let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    // SAFETY: `buf` holds `size` bytes, aligned for the items, and outlives the call.
    let r =
        unsafe { PdhGetFormattedCounterArrayW(counter as _, fmt, &mut size, &mut count, items) };
    if r != 0 {
        return None;
    }
    let mut out = Vec::new();
    for k in 0..count as usize {
        // SAFETY: PDH wrote `count` items at the buffer's start; their names point into it.
        let (name, value) = unsafe {
            let it = &*items.add(k);
            (take_wide(it.szName), it.FmtValue.Anonymous.doubleValue)
        };
        out.push((name, value));
    }
    Some(out)
}

/// A network interface's device instance id (for its own icon), from the connection's entry
/// under the network class, which names its PnP device. Every Windows from 7 keeps it there.
fn net_device(guid: &windows_sys::core::GUID) -> Option<String> {
    let g = format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        guid.data1,
        guid.data2,
        guid.data3,
        guid.data4[0],
        guid.data4[1],
        guid.data4[2],
        guid.data4[3],
        guid.data4[4],
        guid.data4[5],
        guid.data4[6],
        guid.data4[7]
    );
    reg_string(
        &format!(
            r"SYSTEM\CurrentControlSet\Control\Network\{{4D36E972-E325-11CE-BFC1-08002BE10318}}\{g}\Connection"
        ),
        "PnPInstanceId",
    )
    .filter(|id| !id.trim().is_empty())
}

/// Memory now: in use, available, committed and the commit limit.
fn live_memory() -> Option<mcl_sysinfo::live::Memory> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: MEMORYSTATUSEX is plain data; all-zero is a valid value.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: m is a valid, sized MEMORYSTATUSEX.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    Some(mcl_sysinfo::live::Memory {
        total: m.ullTotalPhys,
        available: m.ullAvailPhys,
        committed: m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile),
        commit_limit: m.ullTotalPageFile,
    })
}

/// The battery, if the PC has one.
fn live_battery() -> Option<mcl_sysinfo::live::Battery> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    // SAFETY: SYSTEM_POWER_STATUS is plain data; all-zero is a valid value.
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    // SAFETY: `s` is written.
    if unsafe { GetSystemPowerStatus(&mut s) } == 0
        || s.BatteryFlag & 128 != 0
        || s.BatteryFlag == 255
    {
        return None;
    }
    Some(mcl_sysinfo::live::Battery {
        percent: (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
        charging: s.BatteryFlag & 8 != 0,
        on_ac: s.ACLineStatus == 1,
    })
}

/// A graphics adapter as the kernel's graphics interface describes it.
struct Adapter {
    name: String,
    /// "luid_0x00000000_0x0000d1b4", as the GPU counters name it.
    luid: String,
    dedicated: Option<u64>,
    shared: Option<u64>,
    temperature: Option<f64>,
}

/// The graphics adapters (D3DKMTEnumAdapters2, Windows 8 on, looked up at run time so the
/// program still starts on Windows 7): names, memory sizes, and the temperature where the
/// driver reports it (Windows 10 1803 on).
fn adapters() -> Vec<Adapter> {
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO,
        D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO,
        D3DKMTCloseAdapter, D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERPERFDATA,
        KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_GETSEGMENTSIZE,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Enum2 = unsafe extern "system" fn(*mut D3DKMT_ENUMADAPTERS2) -> i32;
    let gdi = wide("gdi32.dll");
    // SAFETY: gdi32 is loaded in every GUI process; the name is NUL-terminated.
    let module = unsafe { GetModuleHandleW(gdi.as_ptr()) };
    if module.is_null() {
        return Vec::new();
    }
    // SAFETY: a loaded module and a NUL-terminated ASCII name.
    let Some(f) = (unsafe { GetProcAddress(module, c"D3DKMTEnumAdapters2".as_ptr().cast()) })
    else {
        return Vec::new();
    };
    // SAFETY: D3DKMTEnumAdapters2's documented signature.
    let enum2: Enum2 = unsafe { std::mem::transmute(f) };
    let mut e = D3DKMT_ENUMADAPTERS2::default();
    // SAFETY: a null list asks for the count.
    if unsafe { enum2(&mut e) } < 0 || e.NumAdapters == 0 {
        return Vec::new();
    }
    // SAFETY: D3DKMT_ADAPTERINFO is plain data; all-zero is a valid value.
    let mut list =
        vec![unsafe { std::mem::zeroed::<D3DKMT_ADAPTERINFO>() }; e.NumAdapters as usize];
    e.pAdapters = list.as_mut_ptr();
    // SAFETY: `list` holds `NumAdapters` entries and outlives the call.
    if unsafe { enum2(&mut e) } < 0 {
        return Vec::new();
    }
    list.truncate(e.NumAdapters as usize);
    let query = |h: u32, kind, data: *mut core::ffi::c_void, size: usize| {
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: h,
            Type: kind,
            pPrivateDriverData: data,
            PrivateDriverDataSize: size as u32,
        };
        // SAFETY: `data` points at `size` bytes of the structure `kind` asks for.
        unsafe { D3DKMTQueryAdapterInfo(&mut q) >= 0 }
    };
    let mut out = Vec::new();
    for a in &list {
        let mut reg = D3DKMT_ADAPTERREGISTRYINFO::default();
        let name = if query(
            a.hAdapter,
            KMTQAITYPE_ADAPTERREGISTRYINFO,
            (&mut reg as *mut D3DKMT_ADAPTERREGISTRYINFO).cast(),
            std::mem::size_of_val(&reg),
        ) {
            let end = reg
                .AdapterString
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(260);
            String::from_utf16_lossy(&reg.AdapterString[..end])
        } else {
            String::new()
        };
        let mut seg = D3DKMT_SEGMENTSIZEINFO::default();
        let sizes = query(
            a.hAdapter,
            KMTQAITYPE_GETSEGMENTSIZE,
            (&mut seg as *mut D3DKMT_SEGMENTSIZEINFO).cast(),
            std::mem::size_of_val(&seg),
        );
        // SAFETY: plain data; all-zero is a valid value.
        let mut perf: D3DKMT_ADAPTER_PERFDATA = unsafe { std::mem::zeroed() };
        let temperature = query(
            a.hAdapter,
            KMTQAITYPE_ADAPTERPERFDATA,
            (&mut perf as *mut D3DKMT_ADAPTER_PERFDATA).cast(),
            std::mem::size_of_val(&perf),
        )
        .then_some(perf.Temperature)
        .filter(|&t| t > 0)
        .map(|t| t as f64 / 10.0);
        let close = D3DKMT_CLOSEADAPTER {
            hAdapter: a.hAdapter,
        };
        // SAFETY: the handle the enumeration opened.
        unsafe { D3DKMTCloseAdapter(&close) };
        // Windows' software renderer has no hardware to show.
        if name.is_empty()
            || (sizes && seg.DedicatedVideoMemorySize == 0 && name.contains("Microsoft"))
        {
            continue;
        }
        out.push(Adapter {
            name,
            luid: format!(
                "luid_0x{:08x}_0x{:08x}",
                a.AdapterLuid.HighPart as u32, a.AdapterLuid.LowPart
            ),
            dedicated: sizes.then_some(seg.DedicatedVideoMemorySize),
            shared: sizes.then_some(seg.SharedSystemMemorySize),
            temperature,
        });
    }
    out
}

/// System Info's live values (#77), read about once a second by the thread that made it (its
/// handles never leave that thread). Every call exists on Windows 7 SP1 but the adapter list,
/// which is looked up at run time (Windows 8 on); the counters a Windows lacks stay empty.
pub struct LiveReader {
    query: isize,
    perf: Option<(isize, bool)>,
    freq: Option<isize>,
    util: Option<isize>,
    gpu_engine: Option<isize>,
    gpu_dedicated: Option<isize>,
    gpu_shared: Option<isize>,
    /// Each network interface's byte counts at the last sample, and when.
    nets: std::collections::HashMap<u64, (u64, u64)>,
    /// Each network interface's device instance id, read once.
    net_devices: std::collections::HashMap<u64, Option<String>>,
    last: Option<std::time::Instant>,
}

impl Drop for LiveReader {
    fn drop(&mut self) {
        if self.query != 0 {
            // SAFETY: the query opened in `new`, closed once.
            unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query as _) };
        }
    }
}

impl Default for LiveReader {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveReader {
    pub fn new() -> LiveReader {
        use windows_sys::Win32::System::Performance::{PdhAddEnglishCounterW, PdhOpenQueryW};
        let mut q = std::ptr::null_mut();
        // SAFETY: a real-time query (no log file); `q` receives its handle.
        let query = if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &mut q) } == 0 {
            q as isize
        } else {
            0
        };
        let add = |path: &str| -> Option<isize> {
            if query == 0 {
                return None;
            }
            let w = wide(path);
            let mut c = std::ptr::null_mut();
            // SAFETY: the open query, a NUL-terminated path; `c` receives the counter.
            (unsafe { PdhAddEnglishCounterW(query as _, w.as_ptr(), 0, &mut c) } == 0)
                .then_some(c as isize)
        };
        let perf = add(r"\Processor Information(*)\% Processor Performance")
            .map(|c| (c, true))
            .or_else(|| {
                add(r"\Processor Information(*)\% of Maximum Frequency").map(|c| (c, false))
            });
        LiveReader {
            query,
            perf,
            freq: add(r"\Processor Information(*)\Processor Frequency"),
            // Task Manager's load (Windows 8 on), else the classic one.
            util: add(r"\Processor Information(*)\% Processor Utility")
                .or_else(|| add(r"\Processor Information(*)\% Processor Time")),
            // Windows 10 1709 on.
            gpu_engine: add(r"\GPU Engine(*)\Utilization Percentage"),
            gpu_dedicated: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            gpu_shared: add(r"\GPU Adapter Memory(*)\Shared Usage"),
            nets: std::collections::HashMap::new(),
            net_devices: std::collections::HashMap::new(),
            last: None,
        }
    }

    /// One sample. The counters' rates need two: the first sample has no loads or clocks. No
    /// drive is asked anything here: the drives' own reader does that (win32/storage.rs).
    pub fn sample(&mut self) -> mcl_sysinfo::live::Live {
        use mcl_sysinfo::live::Live;
        if self.query != 0 {
            // SAFETY: the open query.
            unsafe {
                windows_sys::Win32::System::Performance::PdhCollectQueryData(self.query as _)
            };
        }
        let read = |c: Option<isize>| c.and_then(pdh_array).unwrap_or_default();
        let mut live = Live {
            uptime_s: Some(
                // SAFETY: no arguments.
                unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000,
            ),
            memory: live_memory(),
            perf: live_perf(),
            page_files: live_page_files(),
            battery: live_battery(),
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .map(|d| d.as_secs() as i64),
            ..Live::default()
        };
        // Clocks and loads.
        if let Some((perf, _)) = self.perf {
            let freqs = read(self.freq);
            live.clocks = read(Some(perf))
                .into_iter()
                .filter_map(|(instance, percent)| {
                    let nominal = freqs.iter().find(|(n, _)| *n == instance)?.1;
                    Some(mcl_sysinfo::cpu::ClockSample {
                        instance,
                        percent,
                        nominal_mhz: nominal,
                    })
                })
                .collect();
        }
        for (instance, v) in read(self.util) {
            let v = v.clamp(0.0, 100.0);
            if instance == "_Total" {
                live.load = Some(v);
            } else if !instance.ends_with("_Total") {
                live.loads.push((instance, v));
            }
        }
        live.gpus = self.gpus(&read);
        live.nets = self.nets();
        live
    }

    /// Each graphics adapter: its name and memory sizes and temperature (D3DKMT), its load and
    /// memory in use (the GPU counters, by the adapter's LUID).
    fn gpus(
        &self,
        read: &dyn Fn(Option<isize>) -> Vec<(String, f64)>,
    ) -> Vec<mcl_sysinfo::live::Gpu> {
        let engines = read(self.gpu_engine);
        let dedicated = read(self.gpu_dedicated);
        let shared = read(self.gpu_shared);
        adapters()
            .into_iter()
            .map(|a| {
                let luid = a.luid.to_ascii_lowercase();
                let of = |name: &str| name.to_ascii_lowercase().contains(&luid);
                // The busiest engine type: each type's instances (one per process) add up.
                let mut by_type: std::collections::HashMap<String, f64> = Default::default();
                for (name, v) in engines.iter().filter(|(n, _)| of(n)) {
                    let kind = name.rsplit("engtype_").next().unwrap_or("").to_string();
                    *by_type.entry(kind).or_default() += v;
                }
                let sum = |list: &[(String, f64)]| {
                    let v: Vec<f64> = list.iter().filter(|(n, _)| of(n)).map(|x| x.1).collect();
                    (!v.is_empty()).then(|| v.iter().sum::<f64>() as u64)
                };
                mcl_sysinfo::live::Gpu {
                    name: a.name,
                    load: by_type
                        .values()
                        .cloned()
                        .reduce(f64::max)
                        .map(|v| v.clamp(0.0, 100.0)),
                    dedicated_used: sum(&dedicated),
                    dedicated_total: a.dedicated,
                    shared_used: sum(&shared),
                    shared_total: a.shared,
                    temperature: a.temperature,
                }
            })
            .collect()
    }

    /// Each network adapter that is up, with its link speed and the bytes per second it moved
    /// since the last sample.
    fn nets(&mut self) -> Vec<mcl_sysinfo::live::Net> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2,
        };
        let now = std::time::Instant::now();
        let secs = self
            .last
            .map(|l| now.duration_since(l).as_secs_f64())
            .filter(|s| *s > 0.0);
        self.last = Some(now);
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: `table` receives a table freed below.
        if unsafe { GetIfTable2(&mut table) } != 0 || table.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = std::collections::HashMap::new();
        // SAFETY: GetIfTable2 gave `NumEntries` rows after the count.
        let rows: &[MIB_IF_ROW2] = unsafe {
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
        };
        for r in rows {
            // Up (1), not loopback (24); a real adapter with a connector, not a filter's copy.
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            if r.OperStatus != 1 || r.Type == 24 || flags & 0b101 != 0b101 || flags & 0b10 != 0 {
                continue;
            }
            let text = |w: &[u16]| {
                let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
                String::from_utf16_lossy(&w[..end])
            };
            let description = text(&r.Description);
            // A loopback adapter a capture tool or a test installs says so in its name only.
            if description.contains("Loopback") {
                continue;
            }
            // SAFETY: a union of a number and its parts; the number is always valid.
            let luid = unsafe { r.InterfaceLuid.Value };
            let (rx, tx) = (r.InOctets, r.OutOctets);
            let (receive, send) = match (self.nets.get(&luid), secs) {
                (Some(&(prx, ptx)), Some(s)) => (
                    rx.saturating_sub(prx) as f64 / s,
                    tx.saturating_sub(ptx) as f64 / s,
                ),
                _ => (0.0, 0.0),
            };
            seen.insert(luid, (rx, tx));
            let device = self
                .net_devices
                .entry(luid)
                .or_insert_with(|| net_device(&r.InterfaceGuid))
                .clone();
            out.push(mcl_sysinfo::live::Net {
                alias: text(&r.Alias),
                description,
                link_bps: r.ReceiveLinkSpeed.max(r.TransmitLinkSpeed),
                receive,
                send,
                device,
            });
        }
        // SAFETY: the table GetIfTable2 made.
        unsafe { FreeMibTable(table.cast()) };
        self.nets = seen;
        out
    }
}

// ---- System Info's Operating System, RAM and Motherboard pages (#77): what their readers in
// mcl-sysinfo (os.rs, ram.rs, board.rs) ask Windows. Only reads. Every call is in a DLL and
// export Windows 7 SP1 has, but GetFirmwareType and IsWow64Process2, looked up at run time. ----

/// Windows' build number from the registry (7601 is Windows 7 SP1).
fn build_number() -> u32 {
    reg_string(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .and_then(|b| b.parse().ok())
    .unwrap_or(0)
}

/// How Windows was started: `GetFirmwareType` (Windows 8 on); on Windows 7, a firmware
/// variable's read, which a legacy BIOS answers with "invalid function".
fn firmware_kind() -> mcl_sysinfo::board::Firmware {
    use mcl_sysinfo::board::Firmware;
    use windows_sys::Win32::Foundation::{ERROR_INVALID_FUNCTION, GetLastError};
    use windows_sys::Win32::System::WindowsProgramming::GetFirmwareEnvironmentVariableW;
    if let Some(f) = icon::late(c"GetFirmwareType") {
        type GetFirmwareType = unsafe extern "system" fn(*mut i32) -> i32;
        // SAFETY: GetFirmwareType has this signature (winbase.h).
        let f: GetFirmwareType = unsafe { std::mem::transmute(f) };
        let mut kind = 0i32;
        // SAFETY: `kind` receives the type.
        if unsafe { f(&mut kind) } != 0 {
            return match kind {
                1 => Firmware::Bios,
                2 => Firmware::Uefi,
                _ => Firmware::Unknown,
            };
        }
    }
    let (name, guid) = (wide(""), wide("{00000000-0000-0000-0000-000000000000}"));
    // SAFETY: NUL-terminated name and GUID, no buffer: the call only fails, saying why.
    let n = unsafe {
        GetFirmwareEnvironmentVariableW(name.as_ptr(), guid.as_ptr(), std::ptr::null_mut(), 0)
    };
    // SAFETY: no arguments; this thread's last error, just set.
    if n == 0 && unsafe { GetLastError() } == ERROR_INVALID_FUNCTION {
        Firmware::Bios
    } else {
        Firmware::Uefi
    }
}

/// A key under HKEY_LOCAL_MACHINE opened in a registry view for `access`, closed when dropped.
fn reg_open(view: mcl_sysinfo::os::View, key: &str, access: u32) -> Option<RegKeyHandle> {
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    use windows_sys::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegOpenKeyExW};
    let (root, flag) = match view {
        mcl_sysinfo::os::View::Native => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        mcl_sysinfo::os::View::Wow32 => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        mcl_sysinfo::os::View::User => (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
    };
    let path = wide(key);
    let mut h: HKEY = std::ptr::null_mut();
    // SAFETY: `path` is NUL-terminated and outlives the call; `h` receives the opened key,
    // which RegKeyHandle closes.
    let r = unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access | flag, &mut h) };
    (r == 0).then_some(RegKeyHandle(h))
}

/// Whether a key in a registry view is there and has no such value; false when that can't be told.
fn reg_missing(view: mcl_sysinfo::os::View, key: &str, value: &str) -> bool {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{KEY_QUERY_VALUE, RegQueryValueExW};
    let Some(h) = reg_open(view, key, KEY_QUERY_VALUE) else {
        return false;
    };
    let name = wide(value);
    // SAFETY: an open key and a NUL-terminated name; nothing is written.
    let r = unsafe {
        RegQueryValueExW(
            h.0,
            name.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    r == ERROR_FILE_NOT_FOUND
}

/// A value of a key in a registry view: text, a list of texts, a number or bytes (64 KB at
/// most).
fn reg_in(
    view: mcl_sysinfo::os::View,
    key: &str,
    value: &str,
) -> Option<mcl_sysinfo::cpu::RegValue> {
    use windows_sys::Win32::System::Registry::{KEY_QUERY_VALUE, RegQueryValueExW};
    let h = reg_open(view, key, KEY_QUERY_VALUE)?;
    let name = wide(value);
    let (mut kind, mut len) = (0u32, 0u32);
    // SAFETY: an open key, a NUL-terminated name; asks for the type and size only.
    let r = unsafe {
        RegQueryValueExW(
            h.0,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if r != 0 || len > 1 << 16 {
        return None;
    }
    // Room for the NUL a string may lack.
    let mut buf = vec![0u8; len as usize + 2];
    // SAFETY: as above, with `buf` of at least `len` bytes, which outlives the call.
    let r = unsafe {
        RegQueryValueExW(
            h.0,
            name.as_ptr(),
            std::ptr::null(),
            &mut kind,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    buf.truncate((len as usize).min(buf.len()));
    reg_decode(kind, buf)
}

/// The names of a key's subkeys (`values` false) or values (true), 1024 at most.
fn reg_names(view: mcl_sysinfo::os::View, key: &str, values: bool) -> Vec<String> {
    use windows_sys::Win32::System::Registry::{
        KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, RegEnumKeyExW, RegEnumValueW,
    };
    let access = if values {
        KEY_QUERY_VALUE
    } else {
        KEY_ENUMERATE_SUB_KEYS
    };
    let Some(h) = reg_open(view, key, access) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // A value's name is 16383 characters at most, a key's 255.
    let mut buf = vec![0u16; 16384];
    for i in 0..1024u32 {
        let mut len = buf.len() as u32;
        // SAFETY: an open key; `buf` holds `len` characters; nothing else is asked for.
        let r = unsafe {
            if values {
                RegEnumValueW(
                    h.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } else {
                RegEnumKeyExW(
                    h.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            }
        };
        if r != 0 {
            break;
        }
        let n = (len as usize).min(buf.len());
        out.push(String::from_utf16_lossy(&buf[..n]));
    }
    out
}

/// Text a function writes into a buffer of `cap` characters, returning its length (with or
/// without the NUL): up to the first NUL.
fn text_from(cap: usize, f: impl FnOnce(*mut u16, u32) -> i64) -> Option<String> {
    let mut buf = vec![0u16; cap];
    let n = f(buf.as_mut_ptr(), cap as u32);
    if n <= 0 {
        return None;
    }
    let s = icon::until_nul(&buf[..(n as usize).min(cap)]);
    (!s.trim().is_empty()).then_some(s)
}

/// A language's tag with its English name: "en-US: English (United States)".
fn locale_text(tag: &str) -> Option<String> {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SENGLISHDISPLAYNAME};
    let t = wide(tag);
    // SAFETY: a NUL-terminated tag and a buffer of the given length.
    let name = text_from(128, |p, n| unsafe {
        GetLocaleInfoEx(t.as_ptr(), LOCALE_SENGLISHDISPLAYNAME, p, n as i32) as i64
    });
    Some(match name {
        Some(n) => format!("{tag}: {n}"),
        None => tag.to_string(),
    })
}

/// A language id's tag (`0x0409` is "en-US").
fn lcid_tag(lcid: u32) -> Option<String> {
    use windows_sys::Win32::Globalization::LCIDToLocaleName;
    // SAFETY: a buffer of the given length.
    text_from(85, |p, n| unsafe {
        LCIDToLocaleName(lcid, p, n as i32, 0) as i64
    })
}

/// A keyboard layout's name ("French") by its id (`0000040C`).
fn layout_text(klid: &str) -> Option<String> {
    let key = format!(r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\{klid}");
    match reg_in(mcl_sysinfo::os::View::Native, &key, "Layout Text") {
        Some(mcl_sysinfo::cpu::RegValue::Str(s)) if !s.trim().is_empty() => Some(s),
        _ => None,
    }
}

/// The id of the layout whose "Layout Id" is `id` (a layout word of `0xFnnn` names it so).
fn layout_by_id(id: u32) -> Option<String> {
    let layouts = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
    let native = mcl_sysinfo::os::View::Native;
    let id = format!("{id:04x}");
    reg_names(native, layouts, false).into_iter().find(|k| {
        matches!(reg_in(native, &format!(r"{layouts}\{k}"), "Layout Id"),
            Some(mcl_sysinfo::cpu::RegValue::Str(s)) if s.trim().eq_ignore_ascii_case(&id))
    })
}

/// Each keyboard layout this account has loaded: "French (France): French".
fn keyboards() -> Vec<String> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
    let mut list: [HKL; 64] = [std::ptr::null_mut(); 64];
    // SAFETY: `list` holds the count given.
    let n = unsafe { GetKeyboardLayoutList(list.len() as i32, list.as_mut_ptr()) };
    let n = (n.max(0) as usize).min(list.len());
    let mut out: Vec<String> = Vec::new();
    for &h in &list[..n] {
        let h = h as usize;
        let (lang, layout) = ((h & 0xFFFF) as u32, ((h >> 16) & 0xFFFF) as u32);
        let klid = if layout & 0xF000 == 0xF000 {
            layout_by_id(layout & 0x0FFF)
        } else {
            Some(format!("{layout:08X}"))
        };
        let language = lcid_tag(lang)
            .and_then(|t| locale_text(&t))
            .map(|t| match t.split_once(": ") {
                Some((_, name)) => name.to_string(),
                None => t,
            })
            .unwrap_or_else(|| format!("language {lang:04X}"));
        let text = match klid.as_deref().and_then(layout_text) {
            Some(l) => format!("{language}: {l}"),
            None => language,
        };
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// A name from `GetComputerNameExW` (the NetBIOS name, or the DNS domain).
fn computer_name(kind: i32) -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::GetComputerNameExW;
    let mut buf = vec![0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` characters.
    let ok = unsafe { GetComputerNameExW(kind, buf.as_mut_ptr(), &mut len) };
    if ok == 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    (!s.trim().is_empty()).then_some(s)
}

/// What the Operating System page asks Windows (mcl-sysinfo's os.rs).
pub struct OsWin;

/// A file's version from its version resource ("10.0.19041.1"); none when the file isn't
/// there or has none.
fn file_version(path: &str) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let name = wide(path);
    // SAFETY: a NUL-terminated name; asks for the resource's size only.
    let len = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut()) };
    if len == 0 || len > 1 << 20 {
        return None;
    }
    let mut data = vec![0u8; len as usize];
    // SAFETY: `data` is `len` bytes long and outlives the call.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, len, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let root = wide("\\");
    let mut at: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut size = 0u32;
    // SAFETY: the resource read above; `at` receives a pointer into it.
    if unsafe { VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut at, &mut size) } == 0
        || at.is_null()
        || (size as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
    {
        return None;
    }
    // The pointer is inside `data` (VerQueryValueW's contract), checked for its size; read
    // unaligned, as a resource gives no alignment promise.
    let offset = (at as usize).checked_sub(data.as_ptr() as usize)?;
    if offset + std::mem::size_of::<VS_FIXEDFILEINFO>() > data.len() {
        return None;
    }
    // SAFETY: in bounds of `data` (checked above); VS_FIXEDFILEINFO is plain data.
    let info: VS_FIXEDFILEINFO = unsafe { std::ptr::read_unaligned(at.cast()) };
    let (ms, ls) = (info.dwFileVersionMS, info.dwFileVersionLS);
    (info.dwSignature == 0xFEEF04BD)
        .then(|| format!("{}.{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF))
}

impl mcl_sysinfo::os::OsSystem for OsWin {
    fn version(&self) -> (u32, u32, u32) {
        use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
        use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
        // SAFETY: OSVERSIONINFOW is plain data; all-zero is a valid value.
        let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
        v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
        // SAFETY: a sized OSVERSIONINFOW; RtlGetVersion tells the truth whatever the manifest.
        if unsafe { RtlGetVersion(&mut v) } < 0 {
            return (0, 0, build_number());
        }
        (v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
    }

    fn reg(
        &self,
        view: mcl_sysinfo::os::View,
        key: &str,
        value: &str,
    ) -> Option<mcl_sysinfo::cpu::RegValue> {
        reg_in(view, key, value)
    }

    fn subkeys(&self, view: mcl_sysinfo::os::View, key: &str) -> Vec<String> {
        reg_names(view, key, false)
    }

    fn value_names(&self, view: mcl_sysinfo::os::View, key: &str) -> Vec<String> {
        reg_names(view, key, true)
    }

    fn product_type(&self) -> Option<u32> {
        use windows_sys::Win32::System::SystemInformation::GetProductInfo;
        let (major, minor, _) = self.version();
        let mut kind = 0u32;
        // SAFETY: `kind` receives the product type.
        (unsafe { GetProductInfo(major, minor, 0, 0, &mut kind) } != 0).then_some(kind)
    }

    fn arch(&self) -> mcl_sysinfo::os::Arch {
        use windows_sys::Win32::System::SystemInformation::{GetNativeSystemInfo, SYSTEM_INFO};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let program = if cfg!(target_arch = "x86_64") {
            "x64"
        } else if cfg!(target_arch = "aarch64") {
            "ARM64"
        } else {
            "x86"
        };
        // IsWow64Process2 (Windows 10 1511 on) tells an ARM64 PC that runs x64 programs.
        let mut native = None;
        if let Some(f) = icon::late(c"IsWow64Process2") {
            type IsWow64Process2 = unsafe extern "system" fn(
                windows_sys::Win32::Foundation::HANDLE,
                *mut u16,
                *mut u16,
            ) -> i32;
            // SAFETY: IsWow64Process2 has this signature (wow64apiset.h).
            let f: IsWow64Process2 = unsafe { std::mem::transmute(f) };
            let (mut process, mut machine) = (0u16, 0u16);
            // SAFETY: this process's pseudo-handle; both numbers are written.
            if unsafe { f(GetCurrentProcess(), &mut process, &mut machine) } != 0 {
                native = match machine {
                    0x8664 => Some("x64"),
                    0xAA64 => Some("ARM64"),
                    0x014C => Some("x86"),
                    _ => None,
                };
            }
        }
        let windows = native.unwrap_or_else(|| {
            // SAFETY: SYSTEM_INFO is plain data, filled by the call.
            let mut si: SYSTEM_INFO = unsafe { std::mem::zeroed() };
            // SAFETY: as above.
            unsafe { GetNativeSystemInfo(&mut si) };
            // SAFETY: a union of a number and its two halves; the halves are always valid.
            match unsafe { si.Anonymous.Anonymous.wProcessorArchitecture } {
                9 => "x64",
                12 => "ARM64",
                0 => "x86",
                _ => "",
            }
        });
        mcl_sysinfo::os::Arch { windows, program }
    }

    fn firmware(&self) -> mcl_sysinfo::board::Firmware {
        firmware_kind()
    }

    fn clean_boot(&self) -> u32 {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CLEANBOOT};
        // SAFETY: takes an index, returns a number.
        unsafe { GetSystemMetrics(SM_CLEANBOOT) }.max(0) as u32
    }

    fn computer(&self) -> Option<String> {
        computer_name(windows_sys::Win32::System::SystemInformation::ComputerNameNetBIOS)
    }

    fn dns_domain(&self) -> Option<String> {
        computer_name(windows_sys::Win32::System::SystemInformation::ComputerNameDnsDomain)
    }

    fn user(&self) -> Option<String> {
        user_name()
    }

    fn locales(&self) -> mcl_sysinfo::os::Locales {
        use windows_sys::Win32::Globalization::{
            GetSystemDefaultLocaleName, GetSystemDefaultUILanguage, GetUserDefaultLocaleName,
            GetUserDefaultUILanguage,
        };
        // SAFETY: each fills a buffer of the given length.
        let system = text_from(85, |p, n| unsafe {
            GetSystemDefaultLocaleName(p, n as i32) as i64
        });
        // SAFETY: as above.
        let user = text_from(85, |p, n| unsafe {
            GetUserDefaultLocaleName(p, n as i32) as i64
        });
        // SAFETY: no arguments.
        let (ui_system, ui_user) =
            unsafe { (GetSystemDefaultUILanguage(), GetUserDefaultUILanguage()) };
        mcl_sysinfo::os::Locales {
            system: system.and_then(|t| locale_text(&t)),
            user: user.and_then(|t| locale_text(&t)),
            ui_system: lcid_tag(ui_system as u32).and_then(|t| locale_text(&t)),
            ui_user: lcid_tag(ui_user as u32).and_then(|t| locale_text(&t)),
            keyboards: keyboards(),
        }
    }

    fn zone(&self) -> Option<mcl_sysinfo::os::Zone> {
        use windows_sys::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, GetDynamicTimeZoneInformation,
        };
        // SAFETY: plain data, filled by the call.
        let mut z: DYNAMIC_TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        let r = unsafe { GetDynamicTimeZoneInformation(&mut z) };
        if r == u32::MAX {
            return None;
        }
        let daylight_now = r == 2;
        let extra = if daylight_now {
            z.DaylightBias
        } else {
            z.StandardBias
        };
        // The flag's byte as a number: Windows writes a BOOLEAN there.
        // SAFETY: the field is one byte inside `z`.
        let dst_off = unsafe {
            std::ptr::addr_of!(z.DynamicDaylightTimeDisabled)
                .cast::<u8>()
                .read()
        } != 0;
        let key = icon::until_nul(&z.TimeZoneKeyName);
        (!key.is_empty()).then(|| mcl_sysinfo::os::Zone {
            key,
            bias: z.Bias.saturating_add(extra),
            daylight_now,
            dst_off,
        })
    }

    fn windows_dir(&self) -> Option<String> {
        use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
        // SAFETY: a buffer of the given length.
        text_from(520, |p, n| unsafe {
            GetSystemWindowsDirectoryW(p, n) as i64
        })
    }

    fn system_dir(&self) -> Option<String> {
        use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
        // SAFETY: a buffer of the given length.
        text_from(520, |p, n| unsafe { GetSystemDirectoryW(p, n) as i64 })
    }

    fn dep_policy(&self) -> Option<u32> {
        use windows_sys::Win32::System::SystemInformation::GetSystemDEPPolicy;
        // SAFETY: no arguments.
        Some(unsafe { GetSystemDEPPolicy() } as u32)
    }

    fn code_integrity(&self) -> Option<u32> {
        code_integrity_options()
    }

    fn dma_protection(&self) -> Option<bool> {
        use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
        // SystemDmaGuardPolicyInformation (Windows 10 1803 on): one BOOLEAN. Earlier Windows
        // refuse the class.
        let mut on = 0u8;
        // SAFETY: `on` is the one-byte structure the class fills.
        let st = unsafe {
            NtQuerySystemInformation(202, (&mut on as *mut u8).cast(), 1, std::ptr::null_mut())
        };
        (st >= 0).then_some(on != 0)
    }

    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    fn uptime_ms(&self) -> u64 {
        // SAFETY: no arguments.
        unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
    }

    fn local(&self, unix: i64) -> Option<mcl_sysinfo::os::Stamp> {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        // 100-nanosecond steps since 1601.
        let ticks = unix
            .checked_add(11_644_473_600)?
            .checked_mul(10_000_000)
            .filter(|t| *t >= 0)? as u64;
        let ft = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        // SAFETY: plain data, filled by the calls.
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = unsafe { std::mem::zeroed() };
        // SAFETY: valid in and out structures.
        if unsafe { FileTimeToSystemTime(&ft, &mut utc) } == 0 {
            return None;
        }
        // SAFETY: the current time zone (null), valid in and out structures.
        if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } == 0 {
            return None;
        }
        Some(mcl_sysinfo::os::Stamp {
            year: local.wYear,
            month: local.wMonth as u8,
            day: local.wDay as u8,
            hour: local.wHour as u8,
            minute: local.wMinute as u8,
        })
    }

    fn acpi_table(&self, sig: [u8; 4]) -> Option<bool> {
        use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
        use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;
        // The provider as Windows spells it ('ACPI'), the table by its signature in memory
        // order. Asks for the size only: the table's contents (a key) are never read.
        let acpi = u32::from_be_bytes(*b"ACPI");
        // SAFETY: no buffer, a zero size: the call only answers how big the table is.
        let len = unsafe {
            GetSystemFirmwareTable(acpi, u32::from_le_bytes(sig), std::ptr::null_mut(), 0)
        };
        if len > 0 {
            return Some(true);
        }
        // SAFETY: reads this thread's last error, right after the call.
        (unsafe { GetLastError() } == ERROR_NOT_FOUND).then_some(false)
    }

    fn file_version(&self, path: &str) -> Option<String> {
        file_version(path)
    }

    fn code_pages(&self) -> (u32, u32) {
        use windows_sys::Win32::Globalization::{GetACP, GetOEMCP};
        // SAFETY: no arguments.
        unsafe { (GetACP(), GetOEMCP()) }
    }

    fn region(&self) -> Option<String> {
        use windows_sys::Win32::Globalization::{
            GEO_FRIENDLYNAME, GEOCLASS_NATION, GetGeoInfoW, GetUserGeoID,
        };
        // SAFETY: a class constant; answers the user's nation's id, or GEOID_NOT_AVAILABLE.
        let id = unsafe { GetUserGeoID(GEOCLASS_NATION as _) };
        if id == -1 {
            return None;
        }
        // SAFETY: a buffer of `n` UTF-16 units; the call writes at most that, NUL included.
        text_from(128, |p, n| unsafe {
            GetGeoInfoW(id, GEO_FRIENDLYNAME as _, p, n as i32, 0) as i64
        })
    }

    fn power_plan(&self) -> Option<String> {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::System::Power::{PowerGetActiveScheme, PowerReadFriendlyName};
        let mut guid: *mut windows_sys::core::GUID = std::ptr::null_mut();
        // SAFETY: the system's power settings (null); `guid` receives a GUID Windows allocates,
        // freed below with LocalFree.
        if unsafe { PowerGetActiveScheme(std::ptr::null_mut(), &mut guid) } != 0 || guid.is_null() {
            return None;
        }
        /// Frees the GUID PowerGetActiveScheme allocated.
        struct Freed(*mut windows_sys::core::GUID);
        impl Drop for Freed {
            fn drop(&mut self) {
                // SAFETY: allocated by PowerGetActiveScheme, freed once.
                unsafe { LocalFree(self.0.cast()) };
            }
        }
        let guid = Freed(guid);
        text_from(256, |p, n| {
            let mut size = n * 2;
            // SAFETY: the plan's GUID; a buffer of `size` bytes; the plan's own name (no
            // subgroup or setting).
            let r = unsafe {
                PowerReadFriendlyName(
                    std::ptr::null_mut(),
                    guid.0,
                    std::ptr::null(),
                    std::ptr::null(),
                    p.cast(),
                    &mut size,
                )
            };
            if r == 0 { i64::from(size / 2) } else { 0 }
        })
    }

    fn service_running(&self, name: &str) -> Option<bool> {
        use windows_sys::Win32::System::Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
            SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
        };
        /// Closes a service manager or service handle when dropped.
        struct Sc(windows_sys::Win32::System::Services::SC_HANDLE);
        impl Drop for Sc {
            fn drop(&mut self) {
                // SAFETY: a handle the service manager gave, closed once.
                unsafe { CloseServiceHandle(self.0) };
            }
        }
        let name = wide(name);
        // SAFETY: this PC's service manager, asked only to connect (no administrator needed).
        let manager =
            unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
        if manager.is_null() {
            return None;
        }
        let manager = Sc(manager);
        // SAFETY: a NUL-terminated name; asks for the service's status only.
        let service = unsafe { OpenServiceW(manager.0, name.as_ptr(), SERVICE_QUERY_STATUS) };
        if service.is_null() {
            return None;
        }
        let service = Sc(service);
        // SAFETY: plain data, zero is valid.
        let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        // SAFETY: an open service handle and room for its status.
        let ok = unsafe { QueryServiceStatus(service.0, &mut status) };
        (ok != 0).then_some(status.dwCurrentState == SERVICE_RUNNING)
    }

    fn hibernation(&self) -> Option<mcl_sysinfo::os_more::Hibernation> {
        use windows_sys::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES};
        // SAFETY: plain data, zero is valid.
        let mut caps: SYSTEM_POWER_CAPABILITIES = unsafe { std::mem::zeroed() };
        // SAFETY: room for the power manager's capabilities.
        let ok = unsafe { GetPwrCapabilities(&mut caps) };
        // Copied out before use (the structure is packed on some targets).
        let (s4, file, kind) = (caps.SystemS4, caps.HiberFilePresent, caps.HiberFileType);
        ok.then(|| mcl_sysinfo::os_more::Hibernation::of(s4, file, kind))
    }

    fn update_times(&self) -> Result<mcl_sysinfo::os_more::UpdateTimes, mcl_sysinfo::os::WmiError> {
        wmi::update_times()
    }

    fn wmi(
        &self,
        namespace: &str,
        query: &str,
    ) -> Result<Vec<mcl_sysinfo::os::WmiRow>, mcl_sysinfo::os::WmiError> {
        wmi::query(namespace, query)
    }

    fn wmi_call(
        &self,
        namespace: &str,
        path: &str,
        method: &str,
    ) -> Result<mcl_sysinfo::os::WmiRow, mcl_sysinfo::os::WmiError> {
        wmi::call(namespace, path, method)
    }
}

/// What the RAM page asks Windows (mcl-sysinfo's ram.rs).
pub struct RamWin;

impl mcl_sysinfo::ram::RamSystem for RamWin {
    fn smbios(&self) -> Option<Vec<u8>> {
        smbios_table()
    }

    fn installed(&self) -> Option<u64> {
        use windows_sys::Win32::System::SystemInformation::GetPhysicallyInstalledSystemMemory;
        let mut kb = 0u64;
        // SAFETY: `kb` receives the size.
        (unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0)
            .then(|| kb.saturating_mul(1024))
    }
}

/// What the Motherboard page asks Windows (mcl-sysinfo's board.rs).
pub struct BoardWin;

impl mcl_sysinfo::board::BoardSystem for BoardWin {
    fn build(&self) -> u32 {
        build_number()
    }

    fn smbios(&self) -> Option<Vec<u8>> {
        smbios_table()
    }

    fn pci_devices(&self) -> Option<Vec<mcl_sysinfo::pci::Device>> {
        pci_devices()
    }

    fn firmware(&self) -> mcl_sysinfo::board::Firmware {
        firmware_kind()
    }

    fn reg(&self, key: &str, value: &str) -> Option<mcl_sysinfo::cpu::RegValue> {
        reg_any(key, value)
    }
}

/// Every PCI device that is present, as SetupAPI describes it (the "PCI" enumerator); 512 at
/// most. The PCI Express link's properties exist from Windows 8 on: Windows 7 leaves them out.
fn pci_devices() -> Option<Vec<mcl_sysinfo::pci::Device>> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_Address, DEVPKEY_Device_BusNumber, DEVPKEY_Device_Class,
        DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverVersion,
        DEVPKEY_Device_FriendlyName, DEVPKEY_Device_HardwareIds, DEVPKEY_Device_Manufacturer,
        DEVPKEY_Device_ProblemCode, DEVPKEY_Device_Service,
    };
    use windows_sys::Win32::Foundation::DEVPROPKEY;
    // DEVPKEY_PciDevice_*: the device's kind (1), the link's speed and width now (9, 10) and at
    // most (11, 12).
    let pci = |pid: u32| DEVPROPKEY {
        fmtid: windows_sys::core::GUID::from_u128(0x3ab22e31_8264_4b4e_9af5_a8d2d8e33e62),
        pid,
    };
    let enumerator = wide("PCI");
    // SAFETY: every class's present devices under the "PCI" enumerator, no window.
    let list = icon::dev_list(unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            enumerator.as_ptr(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    })?;
    let mut out = Vec::new();
    for i in 0..mcl_sysinfo::board::MAX_PCI as u32 {
        let mut d = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: d's size is set; the call fails past the last member.
        if unsafe { SetupDiEnumDeviceInfo(list.0, i, &mut d) } == 0 {
            break;
        }
        let mut buf = [0u16; 512];
        // SAFETY: buf's length in characters is given.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                list.0,
                &d,
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        let prop = |key: &DEVPROPKEY| device_property(list.0, &d, key);
        let text = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| property_text(t, &b));
        let texts = |key: &DEVPROPKEY| {
            prop(key)
                .map(|(t, b)| property_list(t, &b))
                .unwrap_or_default()
        };
        let number = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| property_u32(t, &b));
        let pair = |a: u32, b: u32| Some((number(&pci(a))?, number(&pci(b))?));
        out.push(mcl_sysinfo::pci::Device {
            instance: icon::until_nul(&buf),
            name: text(&DEVPKEY_Device_FriendlyName)
                .or_else(|| text(&DEVPKEY_Device_DeviceDesc))
                .unwrap_or_default(),
            hardware_ids: texts(&DEVPKEY_Device_HardwareIds),
            compatible_ids: texts(&DEVPKEY_Device_CompatibleIds),
            bus: number(&DEVPKEY_Device_BusNumber),
            address: number(&DEVPKEY_Device_Address),
            service: text(&DEVPKEY_Device_Service),
            driver_version: text(&DEVPKEY_Device_DriverVersion),
            maker: text(&DEVPKEY_Device_Manufacturer),
            class_name: text(&DEVPKEY_Device_Class),
            kind: number(&pci(1)),
            link: pair(9, 10),
            link_max: pair(11, 12),
            problem: number(&DEVPKEY_Device_ProblemCode),
        });
    }
    Some(out)
}

/// A device property's type and bytes (64 KB at most).
fn device_property(
    set: windows_sys::Win32::Devices::DeviceAndDriverInstallation::HDEVINFO,
    d: &windows_sys::Win32::Devices::DeviceAndDriverInstallation::SP_DEVINFO_DATA,
    key: &windows_sys::Win32::Foundation::DEVPROPKEY,
) -> Option<(u32, Vec<u8>)> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::SetupDiGetDevicePropertyW;
    let mut buf = vec![0u8; 512];
    for _ in 0..2 {
        let (mut kind, mut need) = (0u32, 0u32);
        // SAFETY: a member of the set, a property key; `buf` has the byte size given.
        let ok = unsafe {
            SetupDiGetDevicePropertyW(
                set,
                d,
                key,
                &mut kind,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut need,
                0,
            )
        };
        if ok != 0 {
            buf.truncate((need as usize).min(buf.len()));
            return Some((kind, buf));
        }
        if need as usize <= buf.len() || need > 1 << 16 {
            return None;
        }
        buf = vec![0u8; need as usize];
    }
    None
}

fn utf16_units(b: &[u8]) -> Vec<u16> {
    b.as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect()
}

/// A device property that is text.
fn property_text(kind: u32, b: &[u8]) -> Option<String> {
    use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_STRING;
    (kind == DEVPROP_TYPE_STRING)
        .then(|| icon::until_nul(&utf16_units(b)))
        .filter(|s| !s.trim().is_empty())
}

/// A device property that is a list of texts (64 at most).
fn property_list(kind: u32, b: &[u8]) -> Vec<String> {
    use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_STRING_LIST;
    if kind != DEVPROP_TYPE_STRING_LIST {
        return Vec::new();
    }
    utf16_units(b)
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .take(64)
        .map(String::from_utf16_lossy)
        .collect()
}

/// A device property that is a 32-bit number.
fn property_u32(kind: u32, b: &[u8]) -> Option<u32> {
    use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_UINT32;
    (kind == DEVPROP_TYPE_UINT32 && b.len() >= 4)
        .then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// WMI, for the Operating System page's slow facts (#77): one query, or one method that only
/// reads, at a time, on the calling thread (never the UI's), with COM started for it and ended
/// after ([`with_com`]). A query's answers are waited for [`wmi::WAIT`] at most. `Win32_Product`
/// is refused: querying it makes Windows Installer check, and sometimes repair, every package.
mod wmi {
    use mcl_sysinfo::os::{Wmi, WmiError, WmiRow};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE,
        RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
    };
    use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayUnaccessData};
    use windows::Win32::System::Variant::{VARIANT, VariantClear};
    use windows::Win32::System::Wmi::{
        IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices,
        WBEM_FLAG_CONNECT_USE_MAX_WAIT, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
        WBEM_GENERIC_FLAG_TYPE, WBEM_S_TIMEDOUT, WbemLocator,
    };
    use windows::core::{BSTR, PCWSTR};

    /// The longest a query's answers are waited for, all together.
    pub const WAIT: std::time::Duration = std::time::Duration::from_secs(15);
    /// Objects, properties, list entries and characters kept at most.
    const MAX_ROWS: usize = 1024;
    const MAX_PROPS: usize = 256;
    const MAX_LIST: usize = 256;
    const MAX_TEXT: usize = 4096;

    /// A query that must never run.
    pub fn refused(query: &str) -> bool {
        query.to_ascii_lowercase().contains("win32_product")
    }

    /// Why a call failed, as the page says it.
    pub fn error(code: i32) -> WmiError {
        match code as u32 {
            // Invalid namespace or class, not found, not supported.
            0x8004_100E | 0x8004_1010 | 0x8004_1002 | 0x8004_100C => WmiError::Missing,
            // Access denied (WMI's own, and Windows').
            0x8004_1003 | 0x8007_0005 => WmiError::Denied,
            // Timed out (WMI's own, Windows' wait, and a call COM gave up on: what connecting
            // with a limit answers when WMI's service doesn't, after a minute on Windows 11).
            0x8004_3001 | 0x8007_0102 | 0x8001_0002 => WmiError::TimedOut,
            _ => WmiError::Failed(code),
        }
    }

    fn fail(e: windows::core::Error) -> WmiError {
        error(e.code().0)
    }

    /// The namespace's services, allowed to act as this account (impersonation).
    pub fn connect(namespace: &str) -> Result<IWbemServices, WmiError> {
        let none = BSTR::new();
        // SAFETY: COM calls with their documented arguments, each a local that outlives them;
        // every interface is released when dropped.
        unsafe {
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
            let services = locator
                .ConnectServer(
                    &BSTR::from(namespace),
                    &none,
                    &none,
                    &none,
                    WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                    &none,
                    None,
                )
                .map_err(fail)?;
            CoSetProxyBlanket(
                &services,
                10, // RPC_C_AUTHN_WINNT
                0,  // RPC_C_AUTHZ_NONE
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(fail)?;
            Ok(services)
        }
    }

    /// The longest a question to WMI takes, all together: connecting (two minutes at most, by
    /// `WBEM_FLAG_CONNECT_USE_MAX_WAIT`), starting the query (which Windows gives no limit of its
    /// own: half a minute here), its answers ([`WAIT`]).
    pub const LIMIT: std::time::Duration =
        std::time::Duration::from_secs(2 * 60 + 30 + WAIT.as_secs());

    /// The places for calls to Windows, each on a thread of its own: at most `most` threads at
    /// once, those left behind in a call that didn't come back among them. A call can't be ended
    /// from outside (a thread killed inside COM would leave its locks held for the whole
    /// process), so whoever asked goes on without it, and its place stays taken until it is back.
    pub struct Places {
        most: usize,
        now: std::sync::Mutex<Taken>,
        freed: std::sync::Condvar,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Taken {
        /// Every thread there is.
        pub all: usize,
        /// Those nobody waits for any more.
        pub behind: usize,
    }

    impl Places {
        pub const fn new(most: usize) -> Places {
            Places {
                most,
                now: std::sync::Mutex::new(Taken { all: 0, behind: 0 }),
                freed: std::sync::Condvar::new(),
            }
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, Taken> {
            self.now.lock().unwrap_or_else(|e| e.into_inner())
        }

        #[cfg(test)]
        pub fn taken(&self) -> Taken {
            *self.lock()
        }
    }

    /// WMI's.
    static PLACES: Places = Places::new(4);

    /// A place taken, given back when dropped (by the thread at its end, even by a panic).
    struct Place {
        places: &'static Places,
        fate: std::sync::Arc<std::sync::atomic::AtomicU8>,
    }

    /// A [`Place`]'s fate, changed only while its places are locked.
    const RUNNING: u8 = 0;
    const LEFT: u8 = 1;
    const OVER: u8 = 2;

    impl Drop for Place {
        fn drop(&mut self) {
            use std::sync::atomic::Ordering::SeqCst;
            let mut now = self.places.lock();
            now.all -= 1;
            if self.fate.swap(OVER, SeqCst) == LEFT {
                now.behind -= 1;
            }
            drop(now);
            self.places.freed.notify_all();
        }
    }

    /// `f` on a thread of its own, waited for up to `limit` and as long as `stop` says no (looked
    /// at ten times a second). Given up on, it is [`WmiError::TimedOut`] and the thread is left
    /// behind: it owns everything it uses, COM included, ends COM itself when the call comes back,
    /// and its answer goes nowhere. The place is taken before the thread starts: with none free
    /// one is waited for, within the same limit; with every one held by a call left behind, `f`
    /// isn't run and the answer is `TimedOut` at once.
    pub fn within<T: Send + 'static>(
        places: &'static Places,
        limit: std::time::Duration,
        stop: &dyn Fn() -> bool,
        f: impl FnOnce() -> Result<T, WmiError> + Send + 'static,
    ) -> Result<T, WmiError> {
        use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
        use std::sync::mpsc::RecvTimeoutError;
        const LOOK: std::time::Duration = std::time::Duration::from_millis(100);
        let started = std::time::Instant::now();
        let fate = std::sync::Arc::new(AtomicU8::new(RUNNING));
        let mut now = places.lock();
        while now.all >= places.most {
            if now.behind >= places.most || started.elapsed() >= limit || stop() {
                return Err(WmiError::TimedOut);
            }
            now = places
                .freed
                .wait_timeout(now, LOOK)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        now.all += 1;
        drop(now);
        let place = Place {
            places,
            fate: fate.clone(),
        };
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("wmi".into())
            .spawn(move || {
                let _place = place;
                super::quiet_thread_errors();
                let _ = send.send(f());
            })
            // E_OUTOFMEMORY: no thread to be had.
            .map_err(|_| WmiError::Failed(0x8007_000E_u32 as i32))?;
        // E_UNEXPECTED: it ended without an answer.
        let ended = || WmiError::Failed(0x8000_FFFF_u32 as i32);
        loop {
            match answer.recv_timeout(LOOK) {
                Ok(got) => return got,
                Err(RecvTimeoutError::Disconnected) => return Err(ended()),
                Err(RecvTimeoutError::Timeout) if started.elapsed() < limit && !stop() => {}
                Err(RecvTimeoutError::Timeout) => {
                    let mut now = places.lock();
                    if fate.load(SeqCst) == RUNNING {
                        fate.store(LEFT, SeqCst);
                        now.behind += 1;
                        return Err(WmiError::TimedOut);
                    }
                    drop(now);
                    // It came back at the last moment: its answer is there.
                    return answer.recv().unwrap_or_else(|_| Err(ended()));
                }
            }
        }
    }

    /// Runs `f` on a thread of its own ([`within`] [`LIMIT`], in one of WMI's places) with COM started on
    /// it (a single-threaded apartment, as [`super::with_com`] starts it): the caller's thread and
    /// its COM, whatever kind it is, aren't touched. Everything COM made (interfaces, BSTRs,
    /// VARIANTs, and `windows::core::Error`s, which hold the call's error object) is dropped
    /// inside `f`, before COM ends: only plain data ([`WmiError`], rows) leaves it. An error
    /// object released after `CoUninitialize` may call into an unloaded library. Not `with_com`
    /// itself: its answers must be `Copy` (#108), which a query's rows aren't, and its errors
    /// lose the HRESULT a [`WmiError`] keeps.
    fn on_com<T: Send + 'static>(
        stop: &dyn Fn() -> bool,
        f: impl FnOnce() -> Result<T, WmiError> + Send + 'static,
    ) -> Result<T, WmiError> {
        within(&PLACES, LIMIT, stop, || {
            let _com = Com::start()?;
            f()
        })
    }

    /// COM started on this thread, ended when dropped.
    pub struct Com;

    impl Com {
        pub fn start() -> Result<Com, WmiError> {
            use windows::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
            };
            // SAFETY: no arguments but the apartment's kind; balanced by the drop when it
            // succeeds.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                .ok()
                .map_err(fail)?;
            Ok(Com)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: paired with the successful CoInitializeEx above, on the same thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() };
        }
    }

    /// A WQL query's objects, each with its properties (the system ones too, such as
    /// `__PATH`).
    pub fn query(namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        if refused(query) {
            return Err(WmiError::Denied);
        }
        let (namespace, query) = (namespace.to_owned(), query.to_owned());
        on_com(&|| false, move || {
            rows(&connect(&namespace)?, &query, Cut::Kept)
        })
    }

    /// Connects, then runs `f`, which may ask `query` with what it is given: for one that needs a
    /// last look right before it. An error: the connection didn't come about.
    pub fn connected<T: Send + 'static>(
        namespace: &str,
        query: &'static str,
        f: impl FnOnce(&dyn Fn() -> Result<Vec<WmiRow>, WmiError>) -> T + Send + 'static,
    ) -> Result<T, WmiError> {
        if refused(query) {
            return Err(WmiError::Denied);
        }
        let namespace = namespace.to_owned();
        on_com(&|| false, move || {
            let services = connect(&namespace)?;
            Ok(f(&|| rows(&services, query, Cut::Kept)))
        })
    }

    /// What becomes of an answer WMI cuts short: an object whose properties can't all be read,
    /// more objects than are taken.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Cut {
        /// What was read is the answer: good enough to show.
        Kept,
        /// An error: for a list something is decided by.
        Refused,
    }

    /// WBEM_E_FAILED: what a cut answer is refused with, WMI having given no reason.
    pub const CUT: WmiError = WmiError::Failed(0x8004_1001_u32 as i32);

    /// [`query`], whole or an error ([`Cut::Refused`]), given up on as soon as `stop` says so
    /// (then [`WmiError::TimedOut`]).
    pub fn query_whole(
        namespace: &str,
        query: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<WmiRow>, WmiError> {
        if refused(query) {
            return Err(WmiError::Denied);
        }
        let (namespace, query) = (namespace.to_owned(), query.to_owned());
        on_com(stop, move || {
            rows(&connect(&namespace)?, &query, Cut::Refused)
        })
    }

    /// A query's objects, asked of a namespace's services, on a thread COM is started on.
    pub fn rows(services: &IWbemServices, query: &str, cut: Cut) -> Result<Vec<WmiRow>, WmiError> {
        let flags =
            WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
        // SAFETY: a COM call with BSTRs that outlive it.
        let found: IEnumWbemClassObject =
            unsafe { services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), flags, None) }
                .map_err(fail)?;
        let deadline = std::time::Instant::now() + WAIT;
        gather(cut, || {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err(WmiError::TimedOut);
            }
            let mut one: [Option<IWbemClassObject>; 1] = [None];
            let mut got = 0u32;
            // SAFETY: room for one object; `got` receives how many came.
            let hr = unsafe { found.Next(left.as_millis() as i32, &mut one, &mut got) };
            if hr.0 == WBEM_S_TIMEDOUT.0 {
                return Err(WmiError::TimedOut);
            }
            hr.ok().map_err(fail)?;
            Ok(match (got, one[0].take()) {
                (1, Some(obj)) => {
                    let mut row = WmiRow::new();
                    let read = read_row(&obj, &mut row);
                    Next::Object(row, read)
                }
                _ if hr.0 == windows::Win32::Foundation::S_FALSE.0 => Next::End,
                _ => Next::Nothing,
            })
        })
    }

    /// What WMI gives when asked for the next object.
    pub enum Next {
        /// An object: what was read of it, and the error that cut it short, when one did.
        Object(WmiRow, Result<(), WmiError>),
        /// There are no more.
        End,
        /// A success with no object, though it isn't said that there are no more.
        Nothing,
    }

    /// The objects `next` gives, to the last one; an answer cut short is what `cut` says.
    pub fn gather(
        cut: Cut,
        mut next: impl FnMut() -> Result<Next, WmiError>,
    ) -> Result<Vec<WmiRow>, WmiError> {
        let mut rows = Vec::new();
        loop {
            // One more than are taken is asked for, to know whether there are more.
            match next()? {
                Next::End => return Ok(rows),
                Next::Object(_, Err(e)) if cut == Cut::Refused => return Err(e),
                Next::Nothing if cut == Cut::Refused => return Err(CUT),
                Next::Object(..) if cut == Cut::Refused && rows.len() >= MAX_ROWS => {
                    return Err(CUT);
                }
                Next::Object(row, _) if rows.len() < MAX_ROWS => rows.push(row),
                Next::Object(..) | Next::Nothing => return Ok(rows),
            }
        }
    }

    /// Windows Update's last successful check and install, from its own COM object
    /// (`IAutomaticUpdates2::Results`): its dates (UTC) become plain numbers inside the COM
    /// scope.
    pub fn update_times() -> Result<mcl_sysinfo::os_more::UpdateTimes, WmiError> {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::Win32::System::UpdateAgent::{AutomaticUpdates, IAutomaticUpdates2};
        use windows::Win32::System::Variant::VT_DATE;
        on_com(&|| false, || {
            // SAFETY: a COM call with a known class and interface.
            let au: IAutomaticUpdates2 =
                unsafe { CoCreateInstance(&AutomaticUpdates, None, CLSCTX_INPROC_SERVER) }
                    .map_err(fail)?;
            // SAFETY: COM calls on a live object; each VARIANT is cleared when dropped.
            let results = unsafe { au.Results() }.map_err(fail)?;
            let date = |v: windows::core::Result<VARIANT>| -> Option<i64> {
                let v = v.ok()?;
                // SAFETY: the VARIANT's type is checked before its date is read.
                let d = unsafe {
                    (v.Anonymous.Anonymous.vt == VT_DATE)
                        .then(|| v.Anonymous.Anonymous.Anonymous.date)
                }?;
                mcl_sysinfo::os_more::ole_date(d)
            };
            // SAFETY: COM calls on a live object.
            let (checked, installed) = unsafe {
                (
                    date(results.LastSearchSuccessDate()),
                    date(results.LastInstallationSuccessDate()),
                )
            };
            Ok(mcl_sysinfo::os_more::UpdateTimes {
                checked,
                installed,
                ..Default::default()
            })
        })
    }

    /// A method of the object at `path` that only reads (Win32_Tpm's `IsReady`), with no
    /// arguments: its answers. Asked semi-synchronously, so the wait for them has the same
    /// limit as a query's ([`WAIT`]), and the whole call the same [`LIMIT`]: a provider that hangs
    /// can't hold the reading thread.
    pub fn call(namespace: &str, path: &str, method: &str) -> Result<WmiRow, WmiError> {
        use windows::Win32::System::Wmi::IWbemCallResult;
        use windows::core::{HRESULT, Interface};
        let (namespace, path, method) = (namespace.to_owned(), path.to_owned(), method.to_owned());
        on_com(&|| false, move || {
            let services = connect(&namespace)?;
            let mut pending: Option<IWbemCallResult> = None;
            // SAFETY: a COM call with BSTRs that outlive it; it returns at once, `pending`
            // receiving the call to wait for (its answers must then not be asked for here).
            unsafe {
                services.ExecMethod(
                    &BSTR::from(path.as_str()),
                    &BSTR::from(method.as_str()),
                    WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_RETURN_IMMEDIATELY.0),
                    None,
                    None,
                    None,
                    Some(&mut pending),
                )
            }
            .map_err(fail)?;
            let pending = pending.ok_or(WmiError::Failed(0))?;
            let mut status = 0i32;
            // SAFETY: the interface's own entry, called on a live object with room for the
            // call's status. Called through its table, as the wrapper can't tell "timed out"
            // (a success code, the status unset) from "done".
            let hr: HRESULT = unsafe {
                (Interface::vtable(&pending).GetCallStatus)(
                    Interface::as_raw(&pending),
                    WAIT.as_millis() as i32,
                    &mut status,
                )
            };
            if hr.0 == WBEM_S_TIMEDOUT.0 {
                return Err(WmiError::TimedOut);
            }
            hr.ok().map_err(fail)?;
            HRESULT(status).ok().map_err(fail)?;
            // SAFETY: the call is over: its answers are there, no wait.
            let out = unsafe { pending.GetResultObject(0) }.map_err(fail)?;
            Ok(row(&out))
        })
    }

    /// Every property of an object, by name; those read before an error, when there is one.
    fn row(obj: &IWbemClassObject) -> WmiRow {
        let mut row = WmiRow::new();
        let _ = read_row(obj, &mut row);
        row
    }

    /// Every property of an object into `row`; the error that cut it short, when one did.
    fn read_row(obj: &IWbemClassObject, row: &mut WmiRow) -> Result<(), WmiError> {
        // SAFETY: COM calls on a live object; each VARIANT is read by its tag, then cleared.
        unsafe {
            obj.BeginEnumeration(0).map_err(fail)?;
            let read = loop {
                if row.len() >= MAX_PROPS {
                    break Err(CUT);
                }
                let mut name = BSTR::new();
                let mut v = VARIANT::default();
                let r = obj.Next(
                    0,
                    &mut name,
                    &mut v,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                // WBEM_S_NO_MORE_DATA leaves the name empty.
                if r.is_err() || name.is_empty() {
                    let _ = VariantClear(&mut v);
                    break r.map_err(fail);
                }
                let value = value(&v);
                let _ = VariantClear(&mut v);
                row.insert(name.to_string(), value);
            };
            let _ = obj.EndEnumeration();
            read
        }
    }

    fn capped(s: String) -> String {
        if s.len() <= MAX_TEXT {
            s
        } else {
            s.chars().take(MAX_TEXT).collect()
        }
    }

    /// A VARIANT's value: nothing, a flag, a number, text, or a list of them.
    ///
    /// # Safety
    /// `v` is a VARIANT as WMI filled it: its type tag says which field holds the value.
    unsafe fn value(v: &VARIANT) -> Wmi {
        // SAFETY: the caller's promise; each arm reads the field its tag names.
        unsafe {
            let inner = &*v.Anonymous.Anonymous;
            let u = &inner.Anonymous;
            let vt = inner.vt.0;
            // A reference (VT_BYREF) points elsewhere: WMI gives none; read as nothing.
            if vt & 0x4000 != 0 {
                return Wmi::Null;
            }
            if vt & 0x2000 != 0 {
                return Wmi::List(list(u.parray, vt & 0x0FFF));
            }
            match vt {
                11 => Wmi::Bool(u.boolVal.0 != 0),
                16 => Wmi::Int(u.cVal as i64),
                17 => Wmi::Int(u.bVal as i64),
                2 => Wmi::Int(u.iVal as i64),
                18 => Wmi::Int(u.uiVal as i64),
                3 | 22 => Wmi::Int(u.lVal as i64),
                19 | 23 => Wmi::Int(u.ulVal as i64),
                20 => Wmi::Int(u.llVal),
                21 => Wmi::Int(i64::try_from(u.ullVal).unwrap_or(i64::MAX)),
                4 => Wmi::Text(u.fltVal.to_string()),
                5 => Wmi::Text(u.dblVal.to_string()),
                8 => Wmi::Text(capped((*u.bstrVal).to_string())),
                _ => Wmi::Null,
            }
        }
    }

    /// A one-dimension SAFEARRAY's entries of type `vt`; another shape or type gives none.
    ///
    /// # Safety
    /// `sa` is null or a SAFEARRAY WMI made, of entries of type `vt`.
    unsafe fn list(sa: *mut SAFEARRAY, vt: u16) -> Vec<Wmi> {
        let mut out = Vec::new();
        // SAFETY: the caller's promise; the array's data is locked while read, and every
        // entry read lies inside its count times its entry size.
        unsafe {
            if sa.is_null() || (*sa).cDims != 1 {
                return out;
            }
            let size = (*sa).cbElements as usize;
            let want = match vt {
                16 | 17 => 1,
                2 | 18 | 11 => 2,
                3 | 19 | 22 | 23 => 4,
                20 | 21 => 8,
                8 => std::mem::size_of::<usize>(),
                _ => return out,
            };
            if size != want {
                return out;
            }
            let n = ((*sa).rgsabound[0].cElements as usize).min(MAX_LIST);
            let mut data = std::ptr::null_mut();
            if SafeArrayAccessData(sa, &mut data).is_err() || data.is_null() {
                return out;
            }
            let base = data as *const u8;
            for i in 0..n {
                let p = base.add(i * size);
                out.push(match vt {
                    16 => Wmi::Int(p.cast::<i8>().read() as i64),
                    17 => Wmi::Int(p.read() as i64),
                    2 => Wmi::Int(p.cast::<i16>().read_unaligned() as i64),
                    18 => Wmi::Int(p.cast::<u16>().read_unaligned() as i64),
                    11 => Wmi::Bool(p.cast::<i16>().read_unaligned() != 0),
                    3 | 22 => Wmi::Int(p.cast::<i32>().read_unaligned() as i64),
                    19 | 23 => Wmi::Int(p.cast::<u32>().read_unaligned() as i64),
                    20 => Wmi::Int(p.cast::<i64>().read_unaligned()),
                    21 => Wmi::Int(
                        i64::try_from(p.cast::<u64>().read_unaligned()).unwrap_or(i64::MAX),
                    ),
                    // A BSTR entry: borrowed from the array, never freed here.
                    _ => {
                        let b = &*p.cast::<std::mem::ManuallyDrop<BSTR>>();
                        Wmi::Text(capped(b.to_string()))
                    }
                });
            }
            let _ = SafeArrayUnaccessData(sa);
        }
        out
    }
}

/// The system's memory figures (`K32GetPerformanceInfo`): commit peak, cache, kernel pools,
/// handles, processes and threads.
fn live_perf() -> Option<mcl_sysinfo::live::Perf> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
    };
    // SAFETY: plain data; all-zero is a valid value.
    let mut p: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
    let cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
    p.cb = cb;
    // SAFETY: a sized structure.
    if unsafe { K32GetPerformanceInfo(&mut p, cb) } == 0 {
        return None;
    }
    let page = p.PageSize as u64;
    let bytes = |pages: usize| (pages as u64).saturating_mul(page);
    Some(mcl_sysinfo::live::Perf {
        commit_peak: bytes(p.CommitPeak),
        cache: bytes(p.SystemCache),
        kernel: bytes(p.KernelTotal),
        paged: bytes(p.KernelPaged),
        nonpaged: bytes(p.KernelNonpaged),
        handles: p.HandleCount,
        processes: p.ProcessCount,
        threads: p.ThreadCount,
    })
}

/// Each page file now: where it is, its size, use and peak use
/// (`NtQuerySystemInformation(SystemPageFileInformation)`).
fn live_page_files() -> Vec<mcl_sysinfo::live::PageFile> {
    use windows_sys::Wdk::System::SystemInformation::NtQuerySystemInformation;
    use windows_sys::Win32::Foundation::STATUS_INFO_LENGTH_MISMATCH;
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    // SAFETY: plain data, filled by the call.
    let mut si: SYSTEM_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    unsafe { GetSystemInfo(&mut si) };
    let page = si.dwPageSize as u64;
    // 8-byte aligned, as the entries' pointers need.
    let mut buf = vec![0u64; 512];
    for _ in 0..4 {
        let size = (buf.len() * 8) as u32;
        let mut got = 0u32;
        // SAFETY: `buf` holds `size` bytes and outlives the call (SystemPageFileInformation).
        let st = unsafe { NtQuerySystemInformation(18, buf.as_mut_ptr().cast(), size, &mut got) };
        if st == STATUS_INFO_LENGTH_MISMATCH && buf.len() < 8192 {
            buf = vec![0u64; buf.len() * 4];
            continue;
        }
        if st < 0 {
            return Vec::new();
        }
        let len = (got as usize).min(buf.len() * 8);
        // SAFETY: the first `len` bytes of `buf`, read as bytes.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len) };
        return mcl_sysinfo::live::page_files(
            bytes,
            buf.as_ptr() as usize,
            std::mem::size_of::<usize>(),
            page,
        );
    }
    Vec::new()
}

// ---- Start-up (startup.rs, instance.rs): the access rule of the folders MCL makes, the mark the
// installer looks for, the window coming forward, and what the log's first line says. ----

/// This process's token, opened for queries and closed when dropped.
struct Token(windows_sys::Win32::Foundation::HANDLE);

impl Token {
    fn open() -> Option<Token> {
        use windows_sys::Win32::Security::TOKEN_QUERY;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut h = std::ptr::null_mut();
        // SAFETY: this process's pseudo-handle; `h` receives the token's handle.
        (unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut h) } != 0)
            .then_some(Token(h))
    }

    /// The token's information of `class`, in a buffer aligned for the structure it holds.
    fn info(
        &self,
        class: windows_sys::Win32::Security::TOKEN_INFORMATION_CLASS,
    ) -> Option<Vec<u64>> {
        use windows_sys::Win32::Security::GetTokenInformation;
        let mut len = 0u32;
        // SAFETY: asks for the size only (no buffer).
        unsafe { GetTokenInformation(self.0, class, std::ptr::null_mut(), 0, &mut len) };
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: `buf` holds at least `len` bytes, 8-byte aligned, and outlives the call.
        let ok =
            unsafe { GetTokenInformation(self.0, class, buf.as_mut_ptr().cast(), len, &mut len) };
        (ok != 0).then_some(buf)
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: the token's handle, opened by `open`, closed once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// Whether this process runs elevated (as administrator); None when Windows doesn't say.
pub fn is_elevated() -> Option<bool> {
    use windows_sys::Win32::Security::{TOKEN_ELEVATION, TokenElevation};
    let buf = Token::open()?.info(TokenElevation)?;
    // SAFETY: GetTokenInformation wrote a TOKEN_ELEVATION at the buffer's start.
    let e = unsafe { &*(buf.as_ptr() as *const TOKEN_ELEVATION) };
    Some(e.TokenIsElevated != 0)
}

/// Whether every program this account runs is an administrator's, so that it has no unelevated
/// programs: this one is elevated, its token is its session's only one ([`one_token`]), and what is
/// set for the whole computer says that this is so for all of the account's ([`all_are_admins`]).
/// False when Windows doesn't say.
pub(crate) fn admin_without_split_token() -> bool {
    const POLICIES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    const SPLITS: &str = "FilterAdministratorToken";
    let native = mcl_sysinfo::os::View::Native;
    let read = |name| reg_in(native, POLICIES, name);
    let uac = Uac::from(
        read("EnableLUA"),
        read(SPLITS),
        reg_missing(native, POLICIES, SPLITS),
    );
    all_are_admins(one_token(), uac, user_sid().as_deref())
}

/// What is set for UAC on this computer, for everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Uac {
    /// UAC is off (`EnableLUA` is 0).
    off: bool,
    /// The built-in Administrator gets a split token too (`FilterAdministratorToken`).
    splits_builtin: bool,
}

impl Uac {
    /// From the two values as they were read (None: not there, or it can't be read). What isn't known
    /// counts as the stricter: only a 0 turns UAC off, and only a 0, or a value that is known to be
    /// missing (`none`), leaves the built-in Administrator unsplit, as Windows does by default.
    fn from(
        lua: Option<mcl_sysinfo::cpu::RegValue>,
        splits: Option<mcl_sysinfo::cpu::RegValue>,
        none: bool,
    ) -> Uac {
        use mcl_sysinfo::cpu::RegValue::Dword;
        Uac {
            off: lua == Some(Dword(0)),
            splits_builtin: !(splits == Some(Dword(0)) || splits.is_none() && none),
        }
    }
}

/// [`admin_without_split_token`], from what Windows says of this process (`one_token`), of UAC and of
/// the account (`sid`). One token isn't enough: a start by a scheduled task or from another computer
/// can have only one too, on an account whose other programs have fewer rights. So UAC must be off
/// for the whole computer, or the account be the built-in Administrator, whose programs Windows
/// doesn't split unless it is told to.
fn all_are_admins(one_token: bool, uac: Uac, sid: Option<&str>) -> bool {
    let builtin = sid.is_some_and(|s| s.starts_with("S-1-5-21-") && s.ends_with("-500"));
    one_token && (uac.off || builtin && !uac.splits_builtin)
}

/// Whether this process is elevated by a token that has no unelevated half
/// (`TokenElevationTypeDefault`). False with a split token (`TokenElevationTypeFull`, the usual
/// administrator), whose unelevated half runs the account's other programs, and when Windows
/// doesn't say.
fn one_token() -> bool {
    use windows_sys::Win32::Security::{TokenElevationType, TokenElevationTypeDefault};
    let Some(buf) = Token::open().and_then(|t| t.info(TokenElevationType)) else {
        return false;
    };
    // SAFETY: GetTokenInformation wrote a TOKEN_ELEVATION_TYPE (an i32) at the buffer's start.
    let kind = unsafe { *(buf.as_ptr() as *const i32) };
    kind == TokenElevationTypeDefault && is_elevated() == Some(true)
}

/// A string Windows allocated (LocalAlloc), read and freed.
///
/// # Safety
/// `p` is a NUL-terminated UTF-16 string from LocalAlloc, used by nothing else afterwards.
unsafe fn take_local_string(p: *mut u16) -> String {
    // SAFETY: as the caller promises; the string is read up to its NUL, then freed once.
    unsafe {
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        windows_sys::Win32::Foundation::LocalFree(p.cast());
        s
    }
}

/// The account this process runs as, as a SID ("S-1-5-21-..."): the owner in the access rule
/// of the folders MCL makes. Not logged.
fn user_sid() -> Option<String> {
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{TOKEN_USER, TokenUser};
    let buf = Token::open()?.info(TokenUser)?;
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start; its SID points into
    // the same buffer, alive for this call.
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut s = std::ptr::null_mut();
    // SAFETY: a valid SID; `s` receives a LocalAlloc'd string.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut s) } == 0 {
        return None;
    }
    // SAFETY: the string ConvertSidToStringSidW allocated, used only here.
    Some(unsafe { take_local_string(s) })
}

/// mcl-ipc's profile folder (`set_profile_folder`, startup.rs): the folder of this account's
/// profile, from the machine's list of profiles (`ProfileImagePath` under
/// `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\<SID>`, by the account's SID
/// from this process's token), which only administrators can change. Not the account's known
/// folders: those come from its own settings (`User Shell Folders` in HKCU), which any of its
/// programs can point elsewhere, unelevated (#83). The value is expanded here, by the system's own
/// folder for `%SystemDrive%` and `%SystemRoot%` (as older systems write it), never by the
/// environment, which the account's programs can set too: any other variable is refused. Why
/// not, in words for the log.
pub fn profile_dir() -> Result<std::path::PathBuf, String> {
    let sid = user_sid().ok_or("this account's SID wasn't given")?;
    let key = format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}");
    let raw = reg_value_unexpanded(&key, "ProfileImagePath")
        .ok_or("the machine's list of profiles has no folder for this account")?;
    let system = system_dir().ok_or("the system's folder wasn't given")?;
    expand_system(&raw, &system)
}

/// The folders every account shares, from the machine's own record of them, which only
/// administrators can change (`HKLM`: the list of profiles, and `Windows\\CurrentVersion`), and
/// the account's name. Never from the environment, which each account can set for itself; what is
/// written with `%SystemDrive%` is expanded as [`profile_dir`] does.
pub fn machine_folders() -> crate::cleaning::account::Machine {
    const PROFILES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
    const VERSION: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion";
    let windows = system_dir();
    let at = |key: &str, value: &str| {
        expand_system(&reg_value_unexpanded(key, value)?, windows.as_deref()?).ok()
    };
    // A 32-bit program on 64-bit Windows is given the 32-bit folders without `W6432`.
    let program = |native: &str, usual: &str| at(VERSION, native).or_else(|| at(VERSION, usual));
    crate::cleaning::account::Machine {
        program_data: at(PROFILES, "ProgramData"),
        public: at(PROFILES, "Public"),
        program_files: program("ProgramW6432Dir", "ProgramFilesDir"),
        program_files_x86: at(VERSION, "ProgramFilesDir (x86)"),
        common_files: program("CommonW6432Dir", "CommonFilesDir"),
        common_files_x86: at(VERSION, "CommonFilesDir (x86)"),
        user: user_name(),
        windows,
    }
}

/// The name of the account this program runs as.
fn user_name() -> Option<String> {
    use windows_sys::Win32::System::WindowsProgramming::GetUserNameW;
    let mut buf = vec![0u16; 257];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` characters.
    let ok = unsafe { GetUserNameW(buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| icon::until_nul(&buf))
}

/// A REG_SZ or REG_EXPAND_SZ value under HKEY_LOCAL_MACHINE as it is written, `%...%` left as they
/// are; None when it isn't there or can't be read.
fn reg_value_unexpanded(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
    use windows_sys::Win32::System::Registry::{RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ};
    let (k, v) = (wide(key), wide(value));
    let mut buf = vec![0u16; 260];
    loop {
        let mut len = (buf.len() * 2) as u32;
        // SAFETY: k and v are NUL-terminated; buf is `len` bytes long and outlives the call.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE as HKEY,
                k.as_ptr(),
                v.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        match r {
            0 => {
                let n = (len as usize / 2).saturating_sub(1);
                return Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]));
            }
            ERROR_MORE_DATA if buf.len() < 32_768 => buf.resize((len as usize).div_ceil(2) + 1, 0),
            _ => return None,
        }
    }
}

/// The system's own folder (`C:\Windows`), from the system (`GetSystemWindowsDirectoryW`), not
/// from the environment.
fn system_dir() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut buf = vec![0u16; 260];
    // SAFETY: `buf` holds `buf.len()` characters.
    let n = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    Some(std::path::PathBuf::from(std::ffi::OsString::from_wide(
        &buf[..n],
    )))
}

/// A profile's folder as the list of profiles writes it (`raw`), with `%SystemDrive%` and
/// `%SystemRoot%` (or `%windir%`, any case) given by `system`, the system's own folder: the full
/// path; else why not (another variable, a path that isn't full).
fn expand_system(raw: &str, system: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let system_text = system.to_string_lossy();
    let drive = system_text
        .get(..2)
        .filter(|d| d.ends_with(':'))
        .ok_or("the system's folder has no drive")?;
    let mut out = String::new();
    let mut rest = raw.trim();
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after
            .find('%')
            .ok_or_else(|| format!("its folder in the list of profiles has a lone `%`: {raw}"))?;
        let name = &after[..end];
        if name.eq_ignore_ascii_case("SystemDrive") {
            out.push_str(drive);
        } else if name.eq_ignore_ascii_case("SystemRoot") || name.eq_ignore_ascii_case("windir") {
            out.push_str(&system_text);
        } else {
            return Err(format!(
                "its folder in the list of profiles names `%{name}%`, which is only the system's \
                 to give: {raw}"
            ));
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    let path = std::path::PathBuf::from(out);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(format!(
            "its folder in the list of profiles isn't a full path: {raw}"
        ))
    }
}

/// The access rule (SDDL) of every folder MCL makes (#13): protected, so nothing is inherited
/// from the folder above (a portable copy's folder may let every user write); full control for
/// the Administrators and the system, passed on to what the folder holds; no one else but this
/// account, whose part depends on how MCL runs:
///
/// - `elevated` (as it always runs once installed): read only. Windows runs the user's other
///   programs unelevated, under the same account, so an access for the account is theirs too:
///   read, they can't add, change or remove anything in the folder (ipc.json rewritten, a file
///   swapped, a link put inside). The owner's own rights, which would let them rewrite the rule,
///   are cut to reading as well (`OW`, the owner's entry). The folder itself can still be renamed
///   through the folder above it, which is theirs: the data folder's hold ([`hold_dir`]) keeps
///   it in place while the app runs, and refuses one that isn't the app's at the next start.
/// - not elevated (development and test copies): full control, as nothing more is MCL's then.
fn private_rule(sid: &str, elevated: bool) -> String {
    if elevated {
        format!("D:P(A;OICI;FRFX;;;{sid})(A;OICI;FRFX;;;OW)(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
    } else {
        format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
    }
}

/// mcl-ipc's folder maker (`set_folder_maker`, startup.rs): `dir` and each missing folder above it,
/// made with [`private_rule`] for how this copy runs, and, by an elevated copy, owned by the
/// Administrators ([`ADMINS_OWN`]). A folder that is there already, in any form, is left as it is
/// (a link among them is mcl-ipc's to refuse, checked after; the data folder's hold checks the
/// rest).
pub fn make_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    let elevated = is_elevated() == Some(true);
    let owner = if elevated { ADMINS_OWN } else { "" };
    make_private_dir_with(dir, elevated, owner)
}

/// The owner an elevated copy gives the folders it makes, in SDDL: the Administrators (by their
/// SID). Who owns what an elevated program makes otherwise depends on the account and the
/// system's settings (the account itself, for one whose programs all run elevated), and the data
/// folder's hold takes, from an elevated copy, only a folder an unelevated program can't have
/// made: one the Administrators, the system or TrustedInstaller own.
const ADMINS_OWN: &str = "O:S-1-5-32-544";

/// [`make_private_dir`] with the rule for an `elevated` copy or not, its owner left to Windows
/// (tests: the rule of an elevated copy made by one that isn't).
#[cfg(test)]
fn make_private_dir_as(dir: &std::path::Path, elevated: bool) -> std::io::Result<()> {
    make_private_dir_with(dir, elevated, "")
}

/// The missing folders of `dir` made with the rule for an `elevated` copy or not, preceded by
/// `owner` (SDDL, empty: Windows' choice).
fn make_private_dir_with(
    dir: &std::path::Path,
    elevated: bool,
    owner: &str,
) -> std::io::Result<()> {
    let sid = user_sid().ok_or_else(|| std::io::Error::other("this account's SID wasn't given"))?;
    make_dirs_ruled(dir, &format!("{owner}{}", private_rule(&sid, elevated)))
}

/// The missing folders of `dir`, each made with the access rule `sddl`.
fn make_dirs_ruled(dir: &std::path::Path, sddl: &str) -> std::io::Result<()> {
    make_dirs_with(dir, &Descriptor::of(sddl)?)
}

/// A security descriptor made from an access rule (SDDL), freed when dropped.
struct Descriptor(windows_sys::Win32::Security::PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn of(sddl: &str) -> std::io::Result<Descriptor> {
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        let rule = wide(sddl);
        let mut sd = std::ptr::null_mut();
        // SAFETY: a NUL-terminated rule; `sd` receives a LocalAlloc'd descriptor, owned below.
        let made = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                rule.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if made == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Descriptor(sd))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor `of` allocated, freed once.
        unsafe { windows_sys::Win32::Foundation::LocalFree(self.0) };
    }
}

/// The missing folders of `dir` (topmost first), each made with the security descriptor `sd`.
fn make_dirs_with(dir: &std::path::Path, sd: &Descriptor) -> std::io::Result<()> {
    let missing: Vec<&std::path::Path> = dir
        .ancestors()
        .take_while(|p| !p.as_os_str().is_empty() && std::fs::symlink_metadata(p).is_err())
        .collect();
    for part in missing.into_iter().rev() {
        make_one(part, sd)?;
    }
    Ok(())
}

/// The rights that let a program change, move or remove a file or folder, or what a folder holds:
/// its data or entries, its attributes, its rule, its owner, the entry itself.
const CHANGE_RIGHTS: u32 = {
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
        FILE_WRITE_EA, WRITE_DAC, WRITE_OWNER,
    };
    DELETE
        | WRITE_DAC
        | WRITE_OWNER
        | FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | FILE_DELETE_CHILD
};

/// The owners an unelevated program can't give what it makes: the Administrators, the system,
/// TrustedInstaller.
const ADMIN_OWNERS: [&str; 3] = [
    "S-1-5-32-544",
    "S-1-5-18",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

/// Whose programs an entry's rights are judged for, so that they can't change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Others {
    /// The account's unelevated programs ([`user_programs_token`]), where it has some.
    UserPrograms,
    /// Programs that aren't administrators' (other accounts'): where the account's own programs
    /// all are ([`admin_without_split_token`]), the account itself is left out as well.
    NotAdmins,
}

/// Whether a link owned by `owner` (a SID) can only have been made by an administrator, and whose
/// programs to judge its rights for then. Owned by the Administrators, the system or
/// TrustedInstaller ([`ADMIN_OWNERS`]), it can; owned by this account itself (`own`), only where
/// every program the account runs is an administrator's (`no_split`,
/// [`admin_without_split_token`]). Elsewhere never: the account's unelevated programs own what they
/// make by the same SID. The programs it is judged for follow from the account alone, not from
/// which of the two owns it: that depends on what started the program that made it (#104).
fn kept_owner(owner: &str, own: Option<&str>, no_split: bool) -> Option<Others> {
    if no_split && (own == Some(owner) || ADMIN_OWNERS.contains(&owner)) {
        Some(Others::NotAdmins)
    } else if ADMIN_OWNERS.contains(&owner) {
        Some(Others::UserPrograms)
    } else {
        None
    }
}

/// The account's unelevated programs, as a token: a copy of this process's token in which the
/// Administrators only deny, with no privilege, no more than medium integrity and the account as
/// the owner of what it makes, as Windows gives the programs a user starts. `level`:
/// identification to check access with it, impersonation to act as it (tests). For
/// [`Others::NotAdmins`] (identification only), the account only denies too: what is left is
/// what programs that aren't administrators' are given through the groups they share.
fn user_programs_token(
    level: windows_sys::Win32::Security::SECURITY_IMPERSONATION_LEVEL,
    others: Others,
) -> Option<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx,
        GetLengthSid, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SetTokenInformation,
        TOKEN_ADJUST_DEFAULT, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenImpersonation, TokenIntegrityLevel, WinBuiltinAdministratorsSid,
        WinMediumLabelSid,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    /// SE_GROUP_INTEGRITY: the label's entry is the integrity level.
    const INTEGRITY: u32 = 0x20;
    let sid = |kind| {
        let mut buf = [0u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
        let mut len = SECURITY_MAX_SID_SIZE;
        // SAFETY: `buf` holds the largest SID; `len` says so.
        let ok = unsafe {
            CreateWellKnownSid(
                kind,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len,
            )
        };
        (ok != 0).then_some(buf)
    };
    let mut admins = sid(WinBuiltinAdministratorsSid)?;
    let mut medium = sid(WinMediumLabelSid)?;
    let user = Token::open()?.info(windows_sys::Win32::Security::TokenUser)?;
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start; its SID points into
    // the same buffer, alive until the end.
    let user_sid = unsafe { &*(user.as_ptr() as *const windows_sys::Win32::Security::TOKEN_USER) }
        .User
        .Sid;
    let mut raw = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle; `raw` receives a handle, owned right after.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut raw) }
        == 0
    {
        return None;
    }
    // SAFETY: a handle just opened, owned once.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let disable = [
        SID_AND_ATTRIBUTES {
            Sid: admins.as_mut_ptr().cast(),
            Attributes: 0,
        },
        SID_AND_ATTRIBUTES {
            Sid: user_sid,
            Attributes: 0,
        },
    ];
    let disabled = match others {
        Others::UserPrograms => 1,
        Others::NotAdmins => 2,
    };
    let mut raw = std::ptr::null_mut();
    // SAFETY: the process token; `disable` (`disabled` entries of it) and the SIDs it points to
    // outlive the call.
    let made = unsafe {
        CreateRestrictedToken(
            std::os::windows::io::AsRawHandle::as_raw_handle(&process),
            DISABLE_MAX_PRIVILEGE,
            disabled,
            disable.as_ptr(),
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            &mut raw,
        )
    };
    if made == 0 {
        return None;
    }
    // SAFETY: a handle just made, owned once.
    let restricted = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut raw = std::ptr::null_mut();
    // SAFETY: the restricted token; `raw` receives a handle, owned right after.
    let copied = unsafe {
        DuplicateTokenEx(
            std::os::windows::io::AsRawHandle::as_raw_handle(&restricted),
            TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_ADJUST_DEFAULT,
            std::ptr::null(),
            level,
            TokenImpersonation,
            &mut raw,
        )
    };
    if copied == 0 {
        return None;
    }
    // SAFETY: a handle just made, owned once.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: medium.as_mut_ptr().cast(),
            Attributes: INTEGRITY,
        },
    };
    // SAFETY: the copy, opened to adjust; `label` and its SID outlive the call. Lowered only: a
    // token at medium already keeps it.
    let set = unsafe {
        let len =
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(label.Label.Sid);
        SetTokenInformation(
            std::os::windows::io::AsRawHandle::as_raw_handle(&token),
            TokenIntegrityLevel,
            (&label as *const TOKEN_MANDATORY_LABEL).cast(),
            len,
        )
    };
    if set == 0 {
        return None;
    }
    if others == Others::NotAdmins {
        // Only checked with: what it would own doesn't matter (nor may an account that only
        // denies own anything).
        return Some(token);
    }
    let owner = windows_sys::Win32::Security::TOKEN_OWNER { Owner: user_sid };
    // SAFETY: the copy, opened to adjust; `owner` and its SID outlive the call.
    let set = unsafe {
        SetTokenInformation(
            std::os::windows::io::AsRawHandle::as_raw_handle(&token),
            windows_sys::Win32::Security::TokenOwner,
            (&owner as *const windows_sys::Win32::Security::TOKEN_OWNER).cast(),
            std::mem::size_of::<windows_sys::Win32::Security::TOKEN_OWNER>() as u32,
        )
    };
    (set != 0).then_some(token)
}

/// The file or folder at `path` itself, a link not followed, opened only to read its rule and
/// attributes; `share`: what others may do meanwhile.
fn open_entry(
    path: &std::path::Path,
    share: u32,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    open_entry_for(path, 0, share)
}

/// [`open_entry`], with the rights `more` asked for as well. Windows keeps a handle's `share`
/// only when it was opened for data (reading, writing, listing): one opened for the rule and
/// attributes alone stops nothing.
fn open_entry_for(
    path: &std::path::Path,
    more: u32,
    share: u32,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    open_with(path, more, share, false)
}

/// [`open_entry_for`], a link at `path` itself followed when `follow`.
fn open_with(
    path: &std::path::Path,
    more: u32,
    share: u32,
    follow: bool,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, READ_CONTROL};
    open_path(
        path,
        READ_CONTROL | FILE_READ_ATTRIBUTES | more,
        share,
        follow,
    )
}

/// The file or folder at `path` opened by its text (CreateFileW, a folder too) for the rights
/// `access` alone, others allowed `share`; a link at `path` itself followed when `follow`, else
/// opened as the link.
fn open_path(
    path: &std::path::Path,
    access: u32,
    share: u32,
    follow: bool,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, OPEN_EXISTING,
    };
    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let flags = if follow {
        FILE_FLAG_BACKUP_SEMANTICS
    } else {
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
    };
    // SAFETY: a NUL-terminated path; the handle is owned right after.
    let h = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            access,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a handle just opened, owned once.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Every sharing mode: the entry is only looked at.
const SHARE_ALL: u32 = {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
};

/// The owner of the file or folder open as `h`, as a SID.
fn owner_of(h: &std::os::windows::io::OwnedHandle) -> Option<String> {
    owner_of_a(
        windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT,
        h,
    )
}

/// The owner of the object of this `kind` open as `h`, as a SID.
fn owner_of_a(
    kind: windows_sys::Win32::Security::Authorization::SE_OBJECT_TYPE,
    h: &std::os::windows::io::OwnedHandle,
) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo};
    use windows_sys::Win32::Security::OWNER_SECURITY_INFORMATION;
    let mut owner = std::ptr::null_mut();
    let mut sd = std::ptr::null_mut();
    // SAFETY: an open handle; `owner` points into `sd`, LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            kind,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if r != 0 {
        return None;
    }
    let mut s = std::ptr::null_mut();
    // SAFETY: the owner SID inside `sd`, alive until `sd` is freed after this.
    let ok = unsafe { ConvertSidToStringSidW(owner, &mut s) };
    // SAFETY: the descriptor GetSecurityInfo allocated, no longer used.
    unsafe { LocalFree(sd) };
    // SAFETY: the string just allocated, used only here.
    (ok != 0).then(|| unsafe { take_local_string(s) })
}

/// What the account's unelevated programs may do to the entry open as `h`: the rights Windows
/// grants their token ([`user_programs_token`]) by the entry's owner, rule and integrity label.
/// None when it can't be told.
fn user_programs_rights(h: &std::os::windows::io::OwnedHandle) -> Option<u32> {
    programs_rights(h, Others::UserPrograms)
}

/// [`user_programs_rights`], for the programs `others` says.
fn programs_rights(h: &std::os::windows::io::OwnedHandle, others: Others) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        AccessCheck, DACL_SECURITY_INFORMATION, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION,
        LABEL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, SecurityIdentification,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    };
    /// Every right the rule grants.
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    let token = user_programs_token(SecurityIdentification, others)?;
    let mut sd = std::ptr::null_mut();
    // SAFETY: an open handle with READ_CONTROL; `sd` is LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION
                | GROUP_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION
                | LABEL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if r != 0 {
        return None;
    }
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    let mut privileges = [0u64; 16];
    let mut privileges_len = std::mem::size_of_val(&privileges) as u32;
    let mut granted = 0u32;
    let mut allowed = 0;
    // SAFETY: the descriptor just read, an identification token, buffers that outlive the call.
    let ok = unsafe {
        AccessCheck(
            sd,
            token.as_raw_handle(),
            MAXIMUM_ALLOWED,
            &mapping,
            privileges.as_mut_ptr().cast(),
            &mut privileges_len,
            &mut granted,
            &mut allowed,
        )
    };
    // SAFETY: the descriptor GetSecurityInfo allocated, no longer used.
    unsafe { LocalFree(sd) };
    (ok != 0).then_some(if allowed != 0 { granted } else { 0 })
}

/// mcl-ipc's link check (`trust::set_link_check`, startup.rs): whether the link at `path` (a
/// junction, symbolic link or mount point; the link itself, not where it points) is one the
/// account's unelevated programs can't have made, changed or moved there: owned by the
/// Administrators, the system or TrustedInstaller (an owner an unelevated program can't give what
/// it makes), giving those programs no right to change, retarget or remove it, in a folder that
/// gives them no right to remove what it holds (so it can't be moved away and another put in its
/// place). Where the account has no unelevated programs (every one it runs is an administrator's,
/// [`admin_without_split_token`]), a link the account owns is one too, and every link is judged
/// for programs that aren't administrators' ([`kept_owner`]). A profile moved to another disk by
/// an administrator, and Windows' own links, are such links; a link an administrator made in the
/// user's own folders isn't, where the account has unelevated programs. False when it can't be
/// told.
pub fn link_kept_by_admin(path: &std::path::Path) -> bool {
    let Ok(link) = open_entry(path, SHARE_ALL) else {
        return false;
    };
    let parent = match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => match open_entry(parent, SHARE_ALL) {
            Ok(h) => Some(h),
            Err(_) => return false,
        },
        None => None,
    };
    link_kept(&link, parent.as_ref())
}

/// [`link_kept_by_admin`] for the link open as `link` (itself, not where it points), in the folder
/// open as `parent` (none: a drive's own folder).
fn link_kept(
    link: &std::os::windows::io::OwnedHandle,
    parent: Option<&std::os::windows::io::OwnedHandle>,
) -> bool {
    use windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD;
    let Some(owner) = owner_of(link) else {
        return false;
    };
    let own = user_sid();
    let Some(others) = kept_owner(&owner, own.as_deref(), admin_without_split_token()) else {
        return false;
    };
    if programs_rights(link, others).is_none_or(|r| r & CHANGE_RIGHTS != 0) {
        return false;
    }
    parent.is_none_or(|h| programs_rights(h, others).is_some_and(|r| r & FILE_DELETE_CHILD == 0))
}

/// What an open entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    /// A junction, symbolic link or mount point (any reparse point).
    Link,
    File,
}

/// What the entry open as `h` is.
fn entry_kind(h: &std::os::windows::io::OwnedHandle) -> std::io::Result<Kind> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` outlives the call.
    if unsafe { GetFileInformationByHandle(h.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(
        if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            Kind::Link
        } else if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            Kind::Folder
        } else {
            Kind::File
        },
    )
}

/// The folder at `path` opened to be held while the handle lives (listed, shared for reading and
/// writing, not for deleting: no one can rename or remove it meanwhile); a link at `path` itself
/// followed when `follow`, else opened as the link.
fn open_dir(
    path: &std::path::Path,
    follow: bool,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    open_with(
        path,
        FILE_LIST_DIRECTORY,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        follow,
    )
}

/// The path of `name` in the folder open as `here`: the path Windows gives that folder (its final
/// path, `\\?\` kept), then the name; a volume with no drive letter is named by its GUID. For the
/// log and the tests' hook only: the walk opens nothing by it ([`open_beneath`] does, relative to
/// the handle), as a link put on a folder above since would send it elsewhere.
fn beneath(
    here: &std::os::windows::io::OwnedHandle,
    name: &std::ffi::OsStr,
) -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::{VOLUME_NAME_DOS, VOLUME_NAME_GUID};
    let mut path =
        final_path_as(here, VOLUME_NAME_DOS).or_else(|_| final_path_as(here, VOLUME_NAME_GUID))?;
    if path.last() != Some(&u16::from(b'\\')) {
        path.push(u16::from(b'\\'));
    }
    path.extend(name.encode_wide());
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(
        &path,
    )))
}

/// The entry `name` in the folder open as `here`, opened relative to that handle (NtCreateFile with
/// the handle as its root directory): only the name is looked up, in that very folder, so no path
/// text is read again and no link above it (one put on a held folder since, say) is followed. A
/// link at `name` itself is opened as the link. Held as [`open_dir`] holds (listed, shared for
/// reading and writing, not for deleting). `make`: the folder is made, with that security
/// descriptor, and fails as `ERROR_ALREADY_EXISTS` when something has the name already.
fn open_beneath(
    here: &std::os::windows::io::OwnedHandle,
    name: &std::ffi::OsStr,
    make: Option<&Descriptor>,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_COMPLETE_IF_OPLOCKED, FILE_CREATE, FILE_DIRECTORY_FILE, FILE_OPEN,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        FILE_SHARE_WRITE, READ_CONTROL,
    };
    let (disposition, options, attributes) = match make {
        Some(_) => (FILE_CREATE, FILE_DIRECTORY_FILE, FILE_ATTRIBUTE_DIRECTORY),
        // Never waiting for a program that holds an oplock on it: busy then ([`busy`]).
        None => (FILE_OPEN, FILE_COMPLETE_IF_OPLOCKED, 0),
    };
    open_relative(
        here,
        name,
        &Relative {
            access: READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY,
            share: FILE_SHARE_READ | FILE_SHARE_WRITE,
            options,
            disposition,
            attributes,
            sd: make,
        },
    )
}

/// How [`open_relative`] opens an entry.
struct Relative<'a> {
    /// The rights asked for (`SYNCHRONIZE` is added).
    access: u32,
    /// What others may do while the handle lives.
    share: u32,
    /// NtCreateFile's options (`FILE_DIRECTORY_FILE`, `FILE_NON_DIRECTORY_FILE`, ...);
    /// `FILE_OPEN_REPARSE_POINT` and `FILE_SYNCHRONOUS_IO_NONALERT` are always added.
    options: u32,
    /// `FILE_OPEN`, `FILE_CREATE`, ...
    disposition: u32,
    /// The attributes of an entry made (`FILE_ATTRIBUTE_DIRECTORY` for a folder).
    attributes: u32,
    /// The security descriptor of an entry made; none: the one its folder passes on.
    sd: Option<&'a Descriptor>,
}

/// The entry `name` in the folder open as `here`, opened (or made) relative to that handle, as
/// `how` says: NtCreateFile with the handle as its root directory, a link at `name` itself opened
/// as the link (`FILE_OPEN_REPARSE_POINT`). Only the name is looked up, in that very folder: no
/// path text is read again and no link above it is followed. A failure is Windows' error code
/// for the NT status.
fn open_relative(
    here: &std::os::windows::io::OwnedHandle,
    name: &std::ffi::OsStr,
    how: &Relative<'_>,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
    };
    use windows_sys::Win32::Foundation::{
        ERROR_OPLOCK_BREAK_IN_PROGRESS, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError,
        STATUS_OPLOCK_BREAK_IN_PROGRESS, UNICODE_STRING,
    };
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    let mut wide: Vec<u16> = name.encode_wide().collect();
    let bytes = u16::try_from(wide.len() * 2)
        .map_err(|_| std::io::Error::other("a name too long for a folder"))?;
    let object = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: here.as_raw_handle(),
        ObjectName: &object,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: how
            .sd
            .map_or(std::ptr::null(), |sd| sd.0.cast_const().cast()),
        SecurityQualityOfService: std::ptr::null(),
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    let mut h = std::ptr::null_mut();
    // SAFETY: `attributes`, the name and the descriptor it points to outlive the call; `h`
    // receives a handle, owned right after.
    let status = unsafe {
        NtCreateFile(
            &mut h,
            how.access | SYNCHRONIZE,
            &attributes,
            &mut status_block,
            std::ptr::null(),
            how.attributes,
            how.share,
            how.disposition,
            how.options | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
            std::ptr::null(),
            0,
        )
    };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(std::io::Error::from_raw_os_error(code as i32));
    }
    // SAFETY: a handle just opened, owned once.
    let opened = unsafe { OwnedHandle::from_raw_handle(h) };
    // Opened without waiting for the program that holds an oplock on it (what
    // `FILE_COMPLETE_IF_OPLOCKED` asks): a success to Windows, but whatever is then asked of the
    // file waits for that program all the same.
    if status == STATUS_OPLOCK_BREAK_IN_PROGRESS {
        return Err(std::io::Error::from_raw_os_error(
            ERROR_OPLOCK_BREAK_IN_PROGRESS as i32,
        ));
    }
    Ok(opened)
}

/// Whether the entry open as `child` is right in the folder open as `parent`, by the paths Windows
/// gives both now (the same form for both: with a drive letter, or the volume's GUID).
fn is_in(
    child: &std::os::windows::io::OwnedHandle,
    parent: &std::os::windows::io::OwnedHandle,
) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{VOLUME_NAME_DOS, VOLUME_NAME_GUID};
    let slash = u16::from(b'\\');
    for volume in [VOLUME_NAME_DOS, VOLUME_NAME_GUID] {
        if let (Ok(c), Ok(p)) = (final_path_as(child, volume), final_path_as(parent, volume)) {
            let p = p.strip_suffix(&[slash]).unwrap_or(&p);
            return c.len() > p.len() + 1
                && c.starts_with(p)
                && c[p.len()] == slash
                && !c[p.len() + 1..].contains(&slash);
        }
    }
    false
}

/// Where the link open as `h` (itself) leads, read from the link (its reparse data, not a path
/// looked up again): a full path. A junction or mount point leads to a folder by its full path
/// (`\??\C:\…`, or a volume by its GUID); a symbolic link may too. Refused: a link of another
/// kind, a symbolic link to a place relative to its own, a target given by a device's name.
fn link_target(h: &std::os::windows::io::OwnedHandle) -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
    const SYMLINK_FLAG_RELATIVE: u32 = 1;
    let other = |why: &str| std::io::Error::other(why.to_owned());
    let mut buf = vec![0u8; 16 * 1024];
    let mut got = 0u32;
    // SAFETY: an open handle; `buf` outlives the call and its length is given; no input.
    let ok = unsafe {
        DeviceIoControl(
            h.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null(),
            0,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut got,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    buf.truncate(got as usize);
    let u16_at = |i: usize| buf.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |i: usize| {
        buf.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let short = || other("its reparse data is cut short");
    let names = match u32_at(0).ok_or_else(short)? {
        IO_REPARSE_TAG_MOUNT_POINT => 16,
        IO_REPARSE_TAG_SYMLINK => {
            if u32_at(16).ok_or_else(short)? & SYMLINK_FLAG_RELATIVE != 0 {
                return Err(other("a symbolic link to a place relative to its own"));
            }
            20
        }
        _ => return Err(other("a link of a kind that isn't followed")),
    };
    let start = names + usize::from(u16_at(8).ok_or_else(short)?);
    let len = usize::from(u16_at(10).ok_or_else(short)?);
    let name: Vec<u16> = buf
        .get(start..start + len)
        .ok_or_else(short)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    let path = nt_to_full(&name).ok_or_else(|| other("a target given by a device's name"))?;
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(
        &path,
    )))
}

/// A link's target as Windows keeps it (`\??\C:\…`, `\??\UNC\server\share\…`,
/// `\??\Volume{…}\…`) as a full path a program opens (`C:\…`, `\\server\share\…`,
/// `\\?\Volume{…}\…`); None for another form (a device's name).
fn nt_to_full(name: &[u16]) -> Option<Vec<u16>> {
    let text: Vec<u16> = r"\??\".encode_utf16().collect();
    let rest = name.strip_prefix(text.as_slice())?;
    let lower = |c: u16| u8::try_from(c).map_or(c, |b| u16::from(b.to_ascii_lowercase()));
    let starts = |with: &str| {
        let with: Vec<u16> = with.encode_utf16().collect();
        rest.len() >= with.len() && rest.iter().zip(&with).all(|(a, b)| lower(*a) == lower(*b))
    };
    let full = if starts(r"UNC\") {
        r"\\"
            .encode_utf16()
            .chain(rest[4..].iter().copied())
            .collect()
    } else if starts("Volume{") {
        r"\\?\".encode_utf16().chain(rest.iter().copied()).collect()
    } else if rest.len() >= 3 && rest[1] == u16::from(b':') && rest[2] == u16::from(b'\\') {
        rest.to_vec()
    } else {
        return None;
    };
    Some(full)
}

/// The folder `path` made, with the security descriptor `sd`; one there already (made at the
/// same moment by another copy) is left as it is.
fn make_one(path: &std::path::Path, sd: &Descriptor) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    };
    // SAFETY: a NUL-terminated path; `sa` and its descriptor outlive the call.
    if unsafe { CreateDirectoryW(wide_path.as_ptr(), &sa) } == 0 {
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(e);
        }
    }
    Ok(())
}

/// Whether `e` says the entry isn't there (nor, maybe, the folder it would be in).
fn missing(e: &std::io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
        .map(|c| Some(c as i32))
        .contains(&e.raw_os_error())
}

/// The folder `dir` reached through held handles, made where it is missing when `make` gives the
/// rule (SDDL) to make it with: every check is made on the handle of what was really opened,
/// never on a second look at the path's text (#83).
///
/// From the root of `dir` (its drive or share), each name on the way is opened relative to the
/// handle of the folder before it ([`open_beneath`]: only the name is looked up, in that very
/// folder, so no link above it is followed), a link not followed, and held until the walk is over:
/// once held, neither it nor a folder above it can be renamed, so nothing on the way can be
/// replaced by a link. A folder held while it is empty could still be made a link itself; once
/// the next one is opened in it, it can't be, and it is checked again then: still a plain folder,
/// with the next one in it ([`is_in`]). A link on the way is judged through its own handle and its
/// folder's ([`link_kept`]): followed when an administrator made it and keeps it, else refused,
/// whenever it was put there (a junction swapped in after the path's text was checked is caught
/// here). A kept link is followed by walking its target ([`link_target`], read from the link) the
/// same way, from its root, each folder on it held and judged. A file on the way is refused. A missing folder is made in the folder held before it,
/// relative to its handle, with `make`'s rule; one made at the same moment by another copy is
/// taken and judged as any other.
///
/// `step` is called with each path once it is held and, before the last, judged (tests: something
/// tried meanwhile). The handle given is the last folder's, opened with a link not followed and not
/// yet judged ([`hold_with`] does). Refused: why, in words for the log, and whether only because
/// something on the way was open in another program that doesn't share it ([`busy`]).
fn walk(
    dir: &std::path::Path,
    make: Option<&str>,
    step: &mut dyn FnMut(&std::path::Path),
) -> Result<std::os::windows::io::OwnedHandle, mcl_ipc::Refused> {
    let full = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    let mut walk = Walk {
        full: &full,
        rule: None,
        step,
        way: Vec::new(),
        links: 0,
    };
    walk.rule = make.map(Descriptor::of).transpose().map_err(|e| {
        walk.refused(
            mcl_ipc::Cause::NotMade,
            format!("can't be made (its access rule: {e})"),
        )
    })?;
    walk.to(&full, true)
}

/// The most links a walk follows, one leading to another included (a data folder needs one at
/// most: a profile moved to another disk).
const MOST_LINKS: u32 = 8;

/// A walk to a folder through held handles ([`walk`]).
struct Walk<'a> {
    /// The path asked for, as the log shows it.
    full: &'a std::path::Path,
    /// The rule a missing folder is made with; none: nothing is made.
    rule: Option<Descriptor>,
    step: &'a mut dyn FnMut(&std::path::Path),
    /// What the walk has opened on the way, held until it is over.
    way: Vec<std::os::windows::io::OwnedHandle>,
    /// The links followed so far.
    links: u32,
}

impl Walk<'_> {
    fn refused(&self, cause: mcl_ipc::Cause, why: impl std::fmt::Display) -> mcl_ipc::Refused {
        mcl_ipc::Refused::new(cause, format!("{} {why}: not used", self.full.display()))
    }

    fn reached(&self, at: &std::path::Path, last: bool, e: &std::io::Error) -> mcl_ipc::Refused {
        let cause = if busy(e) {
            mcl_ipc::Cause::Busy
        } else {
            mcl_ipc::Cause::NotReached
        };
        if last {
            self.refused(cause, not_opened(e))
        } else {
            self.refused(
                cause,
                format!("can't be reached: {} {}", at.display(), not_opened(e)),
            )
        }
    }

    /// The folder at `path` (a full path), from its root, each name opened relative to the folder
    /// held before it ([`open_beneath`]) and made there where it is missing. When `end`, `path` is
    /// the folder asked for: its last entry is given as opened, not judged. Else (a link's target)
    /// every folder on it is judged, the last too.
    fn to(
        &mut self,
        path: &std::path::Path,
        end: bool,
    ) -> Result<std::os::windows::io::OwnedHandle, mcl_ipc::Refused> {
        use mcl_ipc::Cause;
        use std::os::windows::ffi::OsStrExt;
        use std::path::Component;
        use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
        let mut parts = path.components().peekable();
        let mut root = std::path::PathBuf::new();
        for _ in 0..2 {
            match parts.next() {
                Some(part @ (Component::Prefix(_) | Component::RootDir)) => root.push(part),
                _ if end => return Err(self.refused(Cause::Path, "is not a full path")),
                _ => {
                    return Err(self.refused(
                        Cause::LinkNotFollowed,
                        format!(
                            "passes through a link that leads to {}, not a full path",
                            path.display()
                        ),
                    ));
                }
            }
        }
        let mut here = open_dir(&root, true).map_err(|e| self.reached(&root, false, &e))?;
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                return Err(self.refused(Cause::Path, "has `.` or `..` in its path"));
            };
            if name.encode_wide().any(|c| c == u16::from(b':')) {
                return Err(self.refused(Cause::Path, "has a `:` in a folder's name"));
            }
            let last = end && parts.peek().is_none();
            let at = beneath(&here, name).map_err(|e| {
                self.refused(
                    Cause::NotReached,
                    format!("can't be reached (a folder on its way: {e})"),
                )
            })?;
            // As the log shows it: without `\\?\`.
            let shown = {
                use std::os::windows::ffi::OsStringExt;
                let wide: Vec<u16> = at.as_os_str().encode_wide().collect();
                std::path::PathBuf::from(std::ffi::OsString::from_wide(&plain(&wide)))
            };
            // The folder held is still a plain folder, and what was opened is in it: a link put on
            // it while it was empty is caught here, whether the name could then be opened in it or
            // not (once something is in it, no link can be put on it).
            let changed = |walk: &Self| {
                walk.refused(
                    Cause::Changed,
                    format!(
                        "can't be reached: {} was changed into a link while it was walked",
                        shown.parent().unwrap_or(&shown).display()
                    ),
                )
            };
            let still = |next: Option<&std::os::windows::io::OwnedHandle>| {
                entry_kind(&here).ok() == Some(Kind::Folder) && next.is_none_or(|n| is_in(n, &here))
            };
            let next = match open_beneath(&here, name, None) {
                Err(e) if missing(&e) && self.rule.is_some() => {
                    match open_beneath(&here, name, self.rule.as_ref()) {
                        // Made at the same moment by another copy: taken and judged as any other.
                        Err(e) if e.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) => {
                            open_beneath(&here, name, None)
                        }
                        Err(_) if !still(None) => return Err(changed(self)),
                        Err(e) => {
                            return Err(self.refused(
                                Cause::NotMade,
                                format!("can't be made ({}: {e})", shown.display()),
                            ));
                        }
                        made => made,
                    }
                }
                opened => opened,
            };
            let next = match next {
                Ok(next) if still(Some(&next)) => next,
                Err(e) if still(None) => return Err(self.reached(&shown, last, &e)),
                _ => return Err(changed(self)),
            };
            let next = if last {
                next
            } else {
                match entry_kind(&next) {
                    Ok(Kind::Folder) => next,
                    Ok(Kind::Link) if link_kept(&next, Some(&here)) => {
                        self.links += 1;
                        if self.links > MOST_LINKS {
                            return Err(self
                                .refused(Cause::LinkNotFollowed, "passes through too many links"));
                        }
                        let target = link_target(&next).map_err(|e| {
                            self.refused(
                                Cause::LinkNotFollowed,
                                format!(
                                    "passes through a link at {} that isn't followed ({e})",
                                    shown.display()
                                ),
                            )
                        })?;
                        self.way.push(next);
                        self.to(&target, false)?
                    }
                    Ok(Kind::Link) => {
                        return Err(self.refused(
                            Cause::Link,
                            format!(
                                "passes through a link at {} (a junction, symbolic link or mount \
                             point) an administrator doesn't keep",
                                shown.display()
                            ),
                        ));
                    }
                    Ok(Kind::File) => {
                        return Err(self.refused(
                            Cause::NotAFolder,
                            format!("passes through {}, which is not a folder", shown.display()),
                        ));
                    }
                    Err(e) => {
                        return Err(self.refused(
                            Cause::NotChecked,
                            format!(
                                "can't be reached: {} can't be looked at ({e})",
                                shown.display()
                            ),
                        ));
                    }
                }
            };
            (self.step)(&at);
            self.way.push(std::mem::replace(&mut here, next));
        }
        Ok(here)
    }
}

/// The folders this copy holds ([`hold_dir`]), open until it ends.
static HELD: std::sync::Mutex<Vec<std::os::windows::io::OwnedHandle>> =
    std::sync::Mutex::new(Vec::new());

/// mcl-ipc's folder hold (`set_folder_hold`, startup.rs): the folder `dir` reached through held
/// handles ([`walk`]: never through a link an administrator doesn't keep, whenever it was put
/// there), made where it is missing with the rule of the folders this copy makes
/// ([`make_private_dir`]), checked and held open until the app ends ([`hold_with`]: it can't be
/// renamed, removed or replaced meanwhile, nor a folder above it moved), and the path to use for
/// it from now on.
pub fn hold_dir(dir: &std::path::Path) -> Result<std::path::PathBuf, mcl_ipc::Refused> {
    let made = is_elevated() == Some(true);
    let rule = user_sid().map(|sid| {
        let owner = if made { ADMINS_OWN } else { "" };
        format!("{owner}{}", private_rule(&sid, made))
    });
    let (handle, path) = hold_with(
        dir,
        is_elevated() != Some(false),
        rule.as_deref(),
        &mut |_| {},
    )?;
    HELD.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(handle);
    Ok(path)
}

/// [`hold_with`], making nothing (tests).
#[cfg(test)]
fn hold(
    dir: &std::path::Path,
    elevated: bool,
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), mcl_ipc::Refused> {
    hold_with(dir, elevated, None, &mut |_| {})
}

/// The folder `dir`, reached through held handles ([`walk`], made where it is missing when `make`
/// gives the rule) and opened (to list it) so that no one can rename or remove it while the
/// handle lives (no FILE_SHARE_DELETE; Windows doesn't rename a folder above one held so either),
/// then checked through that handle, so what was checked is what stays:
///
/// - a folder, not a link (a junction, symbolic link or mount point) nor a file;
/// - when `elevated` (an elevated copy, or one that can't tell), one the account's unelevated
///   programs neither made nor can change ([`kept_from_user_programs`]). One they made beforehand
///   (waiting where Mister Cleaner's goes, or left by a copy that wasn't elevated) is refused:
///   giving it the app's rule now would keep whatever they put or linked in it. A profile's data
///   folder refused so is then set aside and made new ([`set_aside`], through mcl-ipc).
///
/// With the handle: the folder's own path, links resolved (`\\?\` taken off), or `dir` as it is
/// when Windows can't give one with a drive letter (a disk mounted in a folder only). Refused: why,
/// in words for the log, and whether only because another program has it open without sharing it
/// ([`mcl_ipc::Refused::busy`]: that passes). `step`: [`walk`]'s.
fn hold_with(
    dir: &std::path::Path,
    elevated: bool,
    make: Option<&str>,
    step: &mut dyn FnMut(&std::path::Path),
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), mcl_ipc::Refused> {
    let refused = |cause, why: &str| {
        mcl_ipc::Refused::new(cause, format!("{} {why}: not used", dir.display()))
    };
    let h = walk(dir, make, step)?;
    plain_folder(&h).map_err(|(cause, why)| refused(cause, &why))?;
    if elevated {
        kept_from_user_programs(&h).map_err(|n| refused(n.cause(), n.why()))?;
    }
    let path = final_path(&h).unwrap_or_else(|_| dir.to_owned());
    Ok((h, path))
}

/// Rename the entry open as `h` (opened with the right to delete it) to `name`, in the folder it
/// is in: by the handle, so what is renamed is what was opened; to a name alone, put after the
/// path Windows gives that very entry now (its final path, `\\?\` kept so that nothing in it is
/// rewritten), so it stays in its folder; and never over anything that has that name already
/// (`ERROR_ALREADY_EXISTS` then). The caller keeps the folders above it from being moved
/// meanwhile (an entry open without sharing delete does). Windows takes the path as a full one:
/// a name alone, with no root folder, isn't taken as the entry's own folder.
fn rename_in_place(
    h: &std::os::windows::io::OwnedHandle,
    name: &std::ffi::OsStr,
) -> std::io::Result<()> {
    rename_in_place_with(h, name, |volume| final_path_as(h, volume))
}

/// [`rename_in_place`], the entry's path given by `path_as` for each way to name its volume.
fn rename_in_place_with(
    h: &std::os::windows::io::OwnedHandle,
    name: &std::ffi::OsStr,
    path_as: impl Fn(u32) -> std::io::Result<Vec<u16>>,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FileRenameInfo, SetFileInformationByHandle, VOLUME_NAME_DOS,
        VOLUME_NAME_GUID,
    };
    let wide: Vec<u16> = name.encode_wide().collect();
    if wide.is_empty()
        || wide
            .iter()
            .any(|&c| c == u16::from(b'\\') || c == u16::from(b'/'))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "a name alone, without a folder",
        ));
    }
    // A volume without a drive letter or a folder of its own is named by its GUID.
    let here = path_as(VOLUME_NAME_DOS).or_else(|_| path_as(VOLUME_NAME_GUID))?;
    let folder = here
        .iter()
        .rposition(|&c| c == u16::from(b'\\'))
        .ok_or_else(|| std::io::Error::other("its path names no folder"))?;
    let wide: Vec<u16> = here[..=folder].iter().copied().chain(wide).collect();
    let names_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    // The structure, its path in place of its one-character array, and a closing NUL.
    let size = names_at + (wide.len() + 1) * 2;
    let mut buf = vec![0u64; size.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `buf` is zeroed, 8-byte aligned and holds `size` bytes: the structure, then the path
    // from its `FileName` on (written by bytes, within `buf`). No root folder (null): the path is
    // a full one. `ReplaceIfExists` false.
    let ok = unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = std::ptr::null_mut();
        (*info).FileNameLength = (wide.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().cast::<u8>().add(names_at),
            wide.len() * 2,
        );
        SetFileInformationByHandle(
            h.as_raw_handle(),
            FileRenameInfo,
            buf.as_ptr().cast(),
            size as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// The most `<name>.refused-<n>` [`set_aside`] tries before it gives up.
const SET_ASIDE_NAMES: u32 = 99;

/// mcl-ipc's set-aside (`set_folder_set_aside`, startup.rs, in an elevated copy): the data folder
/// `dir` the hold refused, renamed aside when it was refused only for who made it or who can
/// change it ([`set_aside`]); its path now, and its settings file ([`read_old`]).
pub fn set_aside_dir(dir: &std::path::Path) -> Result<mcl_ipc::Aside, String> {
    set_aside_within(SET_ASIDE_LIMIT, dir, is_elevated() == Some(true))
}

/// How long a set-aside may take: the window waits for it, and a program that holds an oplock on
/// the folder or on a file in it could keep the rename waiting for ever.
const SET_ASIDE_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// [`set_aside_dir`] for a copy that is `elevated` or not.
fn set_aside_within(
    limit: std::time::Duration,
    dir: &std::path::Path,
    elevated: bool,
) -> Result<mcl_ipc::Aside, String> {
    let (h, now) = rename_within(limit, dir, elevated, || {}, &rename_in_place)?;
    let settings = read_old(&h, <mcl_settings::Settings as mcl_settings::Document>::FILE);
    Ok(mcl_ipc::Aside { now, settings })
}

/// The file `name` in the folder open as `folder`, which any of the account's programs may have
/// made and may be changing now: read as bytes nobody vouches for.
fn read_old(folder: &std::os::windows::io::OwnedHandle, name: &str) -> mcl_ipc::OldFile {
    use mcl_ipc::OldFile;
    use std::io::Read;
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_COMPLETE_IF_OPLOCKED, FILE_OPEN, FILE_OPEN_NO_RECALL,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let left = |why: &str| OldFile::Left(why.to_owned());
    // By its name in that very folder, a link opened as the link, nothing fetched from a cloud, and
    // no wait for a program that holds an oplock on it.
    let how = Relative {
        access: FILE_READ_DATA | FILE_READ_ATTRIBUTES,
        share: FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        options: FILE_OPEN_NO_RECALL | FILE_COMPLETE_IF_OPLOCKED,
        disposition: FILE_OPEN,
        attributes: 0,
        sd: None,
    };
    // Asked a few times: an indexer or an antivirus lets go of it within moments.
    let mut tries = 0;
    let opened = loop {
        tries += 1;
        match open_relative(folder, name.as_ref(), &how) {
            Err(e) if busy(&e) && tries < 10 => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            opened => break opened,
        }
    };
    let file = match opened {
        Ok(file) => file,
        Err(e) if missing(&e) => return OldFile::None,
        Err(e) if busy(&e) => return left("another program has the file open"),
        Err(e) => return OldFile::Left(format!("the file can't be opened: {e}")),
    };
    match entry_kind(&file) {
        Ok(Kind::File) => {}
        Ok(Kind::Link) => return left("the file is a link"),
        Ok(Kind::Folder) => return left("it isn't a file"),
        Err(e) => return OldFile::Left(format!("the file can't be looked at: {e}")),
    }
    // A second name: a file of another place, which may be one that isn't theirs to read.
    if file_names(&file) != Some(1) {
        return left("the file has another name elsewhere");
    }
    // Its size may change as it is read: what counts is what is read, one byte past the most.
    let most = mcl_settings::carry::MOST;
    let mut bytes = Vec::new();
    match std::fs::File::from(file)
        .take(most + 1)
        .read_to_end(&mut bytes)
    {
        Ok(_) if bytes.len() as u64 > most => left("the file is too large"),
        Ok(_) => OldFile::Read(bytes.into()),
        Err(e) => OldFile::Left(format!("the file can't be read: {e}")),
    }
}

/// How many names the file open as `h` has (hard links).
fn file_names(h: &std::os::windows::io::OwnedHandle) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` outlives the call.
    let ok = unsafe { GetFileInformationByHandle(h.as_raw_handle(), &mut info) };
    (ok != 0).then_some(info.nNumberOfLinks)
}

/// The folder `dir`, renamed `<name>.refused-<n>` in the folder it is in (the first `n` from 1
/// that is free), when this copy is `elevated` and the folder, checked through the very handle it
/// is renamed by, is a plain folder (not a link, not a file) that is refused only for who made it
/// or who can change it ([`NotKept::judged`]: never one whose owner or rule can't be read), and
/// neither it nor a folder above it is a link an administrator doesn't keep. Its new path; else
/// why it was left as it is, in words for the log. Nothing in it is moved, changed or removed.
///
/// It renames nothing the account's own unelevated programs couldn't rename there themselves
/// ([`theirs_to_rename`], asked through the handle): what they could try, and why it fails:
/// - send the open elsewhere, by a link higher on the way (one put there before the open, or taken
///   away after it, or the profile's folders pointed at another place in the registry, which is
///   theirs): whatever was opened is renamed only when it is this account's or the
///   administrators' and they could rename it in the folder it is really in, so the rename gives
///   them nothing; another account's folder, or one in a folder they can't change, is left;
/// - put something else in its place after the check: the handle, opened with the link not
///   followed and without sharing delete (no one else can rename or remove it while it is open),
///   is the one checked and the one renamed;
/// - wait under the new name (a link, a file, a folder): the rename never replaces anything, that
///   name is passed for the next, and the new name is a name alone, in the renamed folder's own
///   folder, never a path that leads elsewhere.
///
/// The way to it is checked for links too ([`mcl_ipc::trust::trusted`]), but by its text: a check
/// a race can pass, so not the one that keeps the rename safe.
#[cfg(test)]
fn set_aside(dir: &std::path::Path, elevated: bool) -> Result<std::path::PathBuf, String> {
    set_aside_with(dir, elevated, || {})
}

/// [`set_aside`], with `opened` called once the folder is open (a link taken away then).
#[cfg(test)]
fn set_aside_with(
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce() + Send,
) -> Result<std::path::PathBuf, String> {
    rename_aside(dir, elevated, opened).map(|(_, now)| now)
}

/// What `work` gives, on a thread of its own. Once no time is `left` it is told to stop (`work`'s
/// argument says so) and whatever it then waits for in Windows is cancelled, until it has ended:
/// this comes back only once the thread has, so nothing of it happens later. A cancelled step may
/// have been done all the same: the caller looks.
fn cancelled_after<T: Send>(
    left: Left<'_>,
    work: impl FnOnce(&dyn Fn() -> bool) -> T + Send,
) -> std::io::Result<T> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::System::IO::CancelSynchronousIo;
    use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenThread, THREAD_TERMINATE};
    let stop = AtomicBool::new(false);
    let (tell, told) = std::sync::mpsc::channel::<OwnedHandle>();
    std::thread::scope(|s| {
        let work = std::thread::Builder::new().spawn_scoped(s, || {
            // SAFETY: this thread's own id; the handle is checked, then owned once.
            let me = unsafe { OpenThread(THREAD_TERMINATE, 0, GetCurrentThreadId()) };
            if me.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: as above.
            let _ = tell.send(unsafe { OwnedHandle::from_raw_handle(me) });
            // Dropped when the work is done: what the wait below ends on.
            let _tell = tell;
            Ok(work(&|| stop.load(Ordering::SeqCst)))
        })?;
        if let Ok(thread) = told.recv() {
            let _ = told.recv_timeout(left());
            while !work.is_finished() {
                if left().is_zero() {
                    stop.store(true, Ordering::SeqCst);
                    // Again and again: a step may start between the look at `stop` and this.
                    // SAFETY: a thread's handle with the right this call asks for.
                    unsafe { CancelSynchronousIo(thread.as_raw_handle()) };
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        work.join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// How much of its time a set-aside has left: by the clock ([`rename_within`]), or as a test says.
type Left<'a> = &'a dyn Fn() -> std::time::Duration;

/// [`rename_in_place`], or a test's in its place.
type Rename<'a> = &'a (
        dyn Fn(&std::os::windows::io::OwnedHandle, &std::ffi::OsStr) -> std::io::Result<()> + Sync
    );

/// [`set_aside`]'s work, with the folder's handle: it stays the folder that was renamed, whatever is
/// done to its name. With more time than the app takes: no test of what is done depends on the clock.
#[cfg(test)]
fn rename_aside(
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce() + Send,
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), String> {
    let limit = std::time::Duration::from_secs(60);
    rename_within(limit, dir, elevated, opened, &rename_in_place)
}

/// [`rename_aside`] within `limit` in all. When it is over, what it waits for is cancelled
/// ([`cancelled_after`]) and the folder's own name, asked of its handle, says whether it was
/// renamed: Windows may have done it at the last moment.
fn rename_within(
    limit: std::time::Duration,
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce() + Send,
    rename: Rename<'_>,
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), String> {
    let until = std::time::Instant::now() + limit;
    let left = || until.saturating_duration_since(std::time::Instant::now());
    rename_while(&left, dir, elevated, opened, rename)
}

/// [`rename_within`], while there is `time` left.
fn rename_while(
    time: Left<'_>,
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce() + Send,
    rename: Rename<'_>,
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), String> {
    let left = |why: &str| format!("{} {why}: not set aside", dir.display());
    let no_thread = |e: std::io::Error| left(&format!("can't be renamed (no thread for it: {e})"));
    let h = cancelled_after(time, |_| open_aside(dir, elevated, opened)).map_err(no_thread)??;
    // No one else can rename it while it is open so: another name is this rename's doing.
    let was = final_path(&h).map_err(|e| left(&format!("has no path Windows can give ({e})")))?;
    let done =
        cancelled_after(time, |stop| name_aside(&h, dir, stop, rename)).map_err(no_thread)?;
    match (done, final_path(&h)) {
        (_, Ok(now)) if now.file_name() != was.file_name() => Ok((h, now)),
        (Ok(new), _) => Ok((h, dir.with_file_name(new))),
        (Err(why), _) => Err(left(&why)),
    }
}

/// The folder `dir` opened to be renamed, once it is found to be one to set aside
/// ([`set_aside`]).
fn open_aside(
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce(),
) -> Result<std::os::windows::io::OwnedHandle, String> {
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let left = |why: &str| format!("{} {why}: not set aside", dir.display());
    if !elevated {
        return Err(left("is judged only by an elevated copy"));
    }
    let h = open_entry_for(
        dir,
        DELETE | FILE_LIST_DIRECTORY,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
    .map_err(|e| left(&format!("can't be opened to be renamed ({e})")))?;
    opened();
    plain_folder(&h).map_err(|(_, why)| left(&why))?;
    match kept_from_user_programs(&h) {
        Ok(()) => {
            return Err(left(
                "is kept from the account's programs (nothing to set aside)",
            ));
        }
        Err(n) if !n.judged() => return Err(left(n.why())),
        Err(_) => {}
    }
    theirs_to_rename(&h).map_err(|why| left(&why))?;
    mcl_ipc::trust::trusted(dir).map_err(|why| format!("{why} (not set aside)"))?;
    Ok(h)
}

/// The folder `dir`, open as `h`, given the first free `.refused-<n>` name; that name, or why not.
/// `stop`: no other name is tried.
fn name_aside(
    h: &std::os::windows::io::OwnedHandle,
    dir: &std::path::Path,
    stop: &dyn Fn() -> bool,
    rename: Rename<'_>,
) -> Result<std::ffi::OsString, String> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
    let name = dir.file_name().ok_or("has no name")?;
    let over =
        "can't be renamed: a program that has it, or a file in it, open didn't let go in time";
    for n in 1..=SET_ASIDE_NAMES {
        if stop() {
            return Err(over.into());
        }
        let mut new = name.to_os_string();
        new.push(format!(".refused-{n}"));
        match rename(h, &new) {
            Ok(()) => return Ok(new),
            Err(e)
                if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
                    .map(|c| Some(c as i32))
                    .contains(&e.raw_os_error()) => {}
            Err(_) if stop() => return Err(over.into()),
            Err(e) => return Err(format!("can't be renamed ({e})")),
        }
    }
    Err(format!(
        "can't be renamed: every name from .refused-1 to .refused-{SET_ASIDE_NAMES} is taken"
    ))
}

/// Whether the account's own unelevated programs could already rename the folder open as `h` in
/// the folder it is in, so that [`set_aside`] does nothing they couldn't: it is this account's
/// (never another account's) or the administrators', and, asked of their token
/// ([`user_programs_rights`]) through `h` and through the folder it is really in (its final path's
/// folder, which can't be moved while `h` is open, opened by that path and checked to be it), they
/// may remove it (DELETE on it, or FILE_DELETE_CHILD on its folder) and add a folder in its folder
/// (FILE_ADD_SUBDIRECTORY), or rewrite the rules that would let them (WRITE_DAC: an owner can).
/// Else why not, in words for the log.
fn theirs_to_rename(h: &std::os::windows::io::OwnedHandle) -> Result<(), String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ADD_SUBDIRECTORY, FILE_DELETE_CHILD, VOLUME_NAME_DOS, WRITE_DAC,
    };
    let owner = owner_of(h).ok_or("has an owner that can't be read")?;
    let own = user_sid().ok_or("can't be told this account's (its SID wasn't given)")?;
    if owner != own && !ADMIN_OWNERS.contains(&owner.as_str()) {
        return Err("belongs to another account".into());
    }
    let here = final_path_as(h, VOLUME_NAME_DOS)
        .map_err(|e| format!("has no path Windows can give ({e})"))?;
    let cut = here
        .iter()
        .rposition(|&c| c == u16::from(b'\\'))
        .ok_or("has a path that names no folder")?;
    let mut above: Vec<u16> = here[..cut].to_vec();
    // A drive's own folder is named with its `\`.
    if above.last() == Some(&u16::from(b':')) {
        above.push(u16::from(b'\\'));
    }
    let folder = open_entry(
        &std::path::PathBuf::from(std::ffi::OsString::from_wide(&above)),
        SHARE_ALL,
    )
    .map_err(|e| format!("is in a folder that can't be opened ({e})"))?;
    // The folder opened is the one it is in: both paths as Windows gives them, in one form.
    let folder_here = final_path_as(&folder, VOLUME_NAME_DOS)
        .map_err(|e| format!("is in a folder with no path Windows can give ({e})"))?;
    if folder_here != above {
        return Err("is in a folder that moved while it was checked".into());
    }
    let it = user_programs_rights(h).ok_or("has an access rule that can't be checked")?;
    let there =
        user_programs_rights(&folder).ok_or("is in a folder whose access rule can't be checked")?;
    let may = |granted: u32, right: u32| granted & (right | WRITE_DAC) != 0;
    if !(may(it, DELETE) || may(there, FILE_DELETE_CHILD)) || !may(there, FILE_ADD_SUBDIRECTORY) {
        return Err(
            "couldn't be renamed by the account's own programs (Mister Cleaner renames nothing \
             they couldn't)"
                .into(),
        );
    }
    Ok(())
}

/// Whether `e` says that another program has the entry open, which passes once it lets go: without
/// sharing what was asked, or with an oplock it was asked to give up and hasn't yet.
fn busy(e: &std::io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_OPLOCK_BREAK_IN_PROGRESS, ERROR_SHARING_VIOLATION};
    [ERROR_SHARING_VIOLATION, ERROR_OPLOCK_BREAK_IN_PROGRESS]
        .map(|c| Some(c as i32))
        .contains(&e.raw_os_error())
}

/// Why a folder couldn't be opened to be held, in words for the log. Open in another program
/// that doesn't share it (Windows' sharing violation): said as such, as it is no fault of the
/// folder's and passes once that program lets go (one of the account's own programs can do it,
/// while Mister Cleaner isn't running, to keep it from its folder).
fn not_opened(e: &std::io::Error) -> String {
    if busy(e) {
        format!(
            "is open in another program that doesn't let it be shared ({e}; it can be held again \
             once that program lets go of it)"
        )
    } else {
        format!("can't be held open ({e})")
    }
}

/// Whether the entry open as `h` is a plain folder: not a link (a junction, symbolic link or
/// mount point) nor a file; else which reason, and why in words for the log.
fn plain_folder(h: &std::os::windows::io::OwnedHandle) -> Result<(), (mcl_ipc::Cause, String)> {
    use mcl_ipc::Cause;
    match entry_kind(h) {
        Ok(Kind::Folder) => Ok(()),
        Ok(Kind::Link) => Err((
            Cause::Link,
            "is a link (a junction, symbolic link or mount point)".into(),
        )),
        Ok(Kind::File) => Err((Cause::NotAFolder, "is not a folder".into())),
        Err(e) => Err((Cause::NotChecked, format!("can't be looked at ({e})"))),
    }
}

/// Whether the entry open as `h` is out of reach of the account's unelevated programs: owned by
/// the Administrators, the system or TrustedInstaller (an owner they can't give what they make),
/// and giving them no right to change it ([`CHANGE_RIGHTS`]); else why not.
fn kept_from_user_programs(h: &std::os::windows::io::OwnedHandle) -> Result<(), NotKept> {
    match owner_of(h) {
        Some(o) if ADMIN_OWNERS.contains(&o.as_str()) => {}
        Some(_) => return Err(NotKept::Owner),
        None => return Err(NotKept::Unknown("has an owner that can't be read")),
    }
    match user_programs_rights(h) {
        Some(r) if r & CHANGE_RIGHTS == 0 => Ok(()),
        Some(_) => Err(NotKept::Rights),
        None => Err(NotKept::Unknown("has an access rule that can't be checked")),
    }
}

/// Why an entry isn't out of reach of the account's unelevated programs
/// ([`kept_from_user_programs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotKept {
    /// Its owner is someone else than the Administrators, the system or TrustedInstaller: one of
    /// those programs may have made it.
    Owner,
    /// Its access rule lets those programs change it.
    Rights,
    /// Its owner or its rule can't be read (why): nothing can be told.
    Unknown(&'static str),
}

impl NotKept {
    /// Why, in words for the log.
    fn why(self) -> &'static str {
        match self {
            NotKept::Owner => {
                "was made by a program that wasn't elevated (its owner isn't the Administrators or \
                 the system)"
            }
            NotKept::Rights => "can be changed by the account's programs that aren't elevated",
            NotKept::Unknown(why) => why,
        }
    }

    /// Which reason it is, for mcl-ipc.
    fn cause(self) -> mcl_ipc::Cause {
        match self {
            NotKept::Owner => mcl_ipc::Cause::Owner,
            NotKept::Rights => mcl_ipc::Cause::Rights,
            NotKept::Unknown(_) => mcl_ipc::Cause::NotChecked,
        }
    }

    /// Told for sure, from its owner or its rule as read: not a folder that couldn't be judged.
    fn judged(self) -> bool {
        matches!(self, NotKept::Owner | NotKept::Rights)
    }
}

/// The path of the entry open as `h`, links resolved, as Windows names it with a drive letter
/// (`C:\...`, or `\\server\share\...`): `\\?\` taken off.
fn final_path(h: &std::os::windows::io::OwnedHandle) -> std::io::Result<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::VOLUME_NAME_DOS;
    let buf = final_path_as(h, VOLUME_NAME_DOS)?;
    Ok(std::path::PathBuf::from(std::ffi::OsString::from_wide(
        &plain(&buf),
    )))
}

/// The path of the entry open as `h`, links resolved, as Windows gives it with the volume named
/// as `volume` says (`VOLUME_NAME_DOS`: `\\?\C:\...`; `VOLUME_NAME_NT`: `\Device\...`), without
/// its closing NUL.
fn final_path_as(h: &std::os::windows::io::OwnedHandle, volume: u32) -> std::io::Result<Vec<u16>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW,
    };
    let mut buf = vec![0u16; 300];
    loop {
        // SAFETY: an open handle; `buf` holds `buf.len()` characters.
        let n = unsafe {
            GetFinalPathNameByHandleW(
                h.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | volume,
            )
        } as usize;
        if n == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if n < buf.len() {
            buf.truncate(n);
            return Ok(buf);
        }
        // Too short: `n` is the length it needs, its NUL included.
        buf.resize(n, 0);
    }
}

/// `path` (UTF-16) without the `\\?\` Windows puts before a final path: `\\?\C:\x` is
/// `C:\x`, `\\?\UNC\server\share` is `\\server\share`.
fn plain(path: &[u16]) -> std::borrow::Cow<'_, [u16]> {
    let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    if let Some(rest) = path.strip_prefix(w("\\\\?\\UNC\\").as_slice()) {
        let mut unc = w("\\\\");
        unc.extend_from_slice(rest);
        return std::borrow::Cow::Owned(unc);
    }
    std::borrow::Cow::Borrowed(path.strip_prefix(w("\\\\?\\").as_slice()).unwrap_or(path))
}

/// The owner of the file or folder at `path` itself (a link is not followed), as a SID; tests.
#[cfg(test)]
fn link_owner(path: &std::path::Path) -> Option<String> {
    owner_of(&open_entry(path, SHARE_ALL).ok()?)
}

/// A folder's access rule (its DACL, as SDDL), for tests.
#[cfg(test)]
fn folder_rule(dir: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, GetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut sd = std::ptr::null_mut();
    // SAFETY: a NUL-terminated path; `sd` receives a LocalAlloc'd descriptor, freed below.
    let r = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if r != 0 {
        return None;
    }
    let mut s = std::ptr::null_mut();
    // SAFETY: the descriptor just read; `s` receives a LocalAlloc'd string.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut s,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: the descriptor allocated by GetNamedSecurityInfoW, no longer used.
    unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    // SAFETY: the string just allocated, used only here.
    (ok != 0).then(|| unsafe { take_local_string(s) })
}

/// `sddl` as Windows writes it back (string, descriptor, string): an account that has an alias
/// shows by it (the built-in Administrator as `LA`), for tests to compare rules.
#[cfg(test)]
fn canonical_rule(sddl: &str) -> Option<String> {
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let rule = wide(sddl);
    let mut sd = std::ptr::null_mut();
    // SAFETY: a NUL-terminated rule; `sd` receives a LocalAlloc'd descriptor, freed below.
    let made = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rule.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if made == 0 {
        return None;
    }
    let mut s = std::ptr::null_mut();
    // SAFETY: the descriptor just made; `s` receives a LocalAlloc'd string.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut s,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: the descriptor allocated above, no longer used.
    unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    // SAFETY: the string just allocated, used only here.
    (ok != 0).then(|| unsafe { take_local_string(s) })
}

/// `f` run on a thread of its own as one of this account's unelevated programs
/// ([`user_programs_token`]).
#[cfg(test)]
pub fn as_unelevated<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::{RevertToSelf, SecurityImpersonation};
    use windows_sys::Win32::System::Threading::SetThreadToken;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let token = user_programs_token(SecurityImpersonation, Others::UserPrograms)
                    .expect("the token");
                // SAFETY: an impersonation token for this thread only, reverted below.
                assert_ne!(
                    unsafe { SetThreadToken(std::ptr::null(), token.as_raw_handle()) },
                    0
                );
                let out = f();
                // SAFETY: back to the process's token.
                unsafe { RevertToSelf() };
                out
            })
            .join()
            .unwrap()
    })
}

/// Give `dir` the access rule `sddl` (an owner `O:...` and a DACL `D:...`), passed on to what it
/// holds as Windows does (tests).
#[cfg(test)]
fn set_rule(dir: &std::path::Path, sddl: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
        OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
        UNPROTECTED_DACL_SECURITY_INFORMATION,
    };
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let rule = wide(sddl);
    let mut sd = std::ptr::null_mut();
    // SAFETY: a NUL-terminated rule; `sd` receives a LocalAlloc'd descriptor, freed below.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rule.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    let (mut present, mut defaulted) = (0, 0);
    let mut dacl = std::ptr::null_mut();
    let mut owner = std::ptr::null_mut();
    // SAFETY: the descriptor just made; the pointers point into it, alive until it is freed.
    let r = unsafe {
        GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted);
        GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted);
        let mut what = DACL_SECURITY_INFORMATION
            | if sddl.contains("D:P") {
                PROTECTED_DACL_SECURITY_INFORMATION
            } else {
                UNPROTECTED_DACL_SECURITY_INFORMATION
            };
        if !owner.is_null() {
            what |= OWNER_SECURITY_INFORMATION;
        }
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            what,
            owner,
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    // SAFETY: the descriptor allocated above, no longer used.
    unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(r as i32))
    }
}

/// Make the link at `link` one the account's unelevated programs could have made, for tests of
/// other modules that make junctions: where the account has none (CI's runner, the built-in
/// Administrator), what a test makes is an administrator's, so the link is given to the Users, as
/// a program that isn't an administrator's would own it. Elsewhere it already is theirs.
#[cfg(test)]
pub fn make_link_theirs(link: &std::path::Path) {
    if admin_without_split_token() {
        set_owner_restoring(link, "S-1-5-32-545").unwrap();
    }
}

/// Give `dir` the owner `sid` (SDDL SID string), as an administrator who restores files may: on a
/// thread of its own, with the right to restore enabled there only (an elevated run's; tests). A
/// link at `dir` is given it itself, not what it leads to.
#[cfg(test)]
fn set_owner_restoring(dir: &std::path::Path, sid: &str) -> std::io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, SE_FILE_OBJECT, SetSecurityInfo,
    };
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, DuplicateTokenEx, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
        OWNER_SECURITY_INFORMATION, RevertToSelf, SE_PRIVILEGE_ENABLED, SecurityImpersonation,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_PRIVILEGES, TOKEN_QUERY,
        TokenImpersonation,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcessToken, SetThreadToken,
    };
    let sid_text = wide(sid);
    std::thread::scope(|scope| {
        scope
            .spawn(|| -> std::io::Result<()> {
                let last = std::io::Error::last_os_error;
                let mut raw = std::ptr::null_mut();
                // SAFETY: this process's pseudo-handle; `raw` receives a handle, owned below.
                if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut raw) } == 0
                {
                    return Err(last());
                }
                // SAFETY: a handle just opened, owned once.
                let process = unsafe { OwnedHandle::from_raw_handle(raw) };
                let mut raw = std::ptr::null_mut();
                // SAFETY: the process token; `raw` receives a handle, owned below.
                if unsafe {
                    DuplicateTokenEx(
                        process.as_raw_handle(),
                        TOKEN_ADJUST_PRIVILEGES | TOKEN_IMPERSONATE | TOKEN_QUERY,
                        std::ptr::null(),
                        SecurityImpersonation,
                        TokenImpersonation,
                        &mut raw,
                    )
                } == 0
                {
                    return Err(last());
                }
                // SAFETY: a handle just made, owned once.
                let token = unsafe { OwnedHandle::from_raw_handle(raw) };
                let mut privileges = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: unsafe { std::mem::zeroed() },
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                let name = wide("SeRestorePrivilege");
                // SAFETY: a NUL-terminated name; the LUID is written in `privileges`.
                if unsafe {
                    LookupPrivilegeValueW(
                        std::ptr::null(),
                        name.as_ptr(),
                        &mut privileges.Privileges[0].Luid,
                    )
                } == 0
                {
                    return Err(last());
                }
                // SAFETY: the copy, opened to adjust; `privileges` outlives the call. A token
                // without the right "succeeds" with ERROR_NOT_ALL_ASSIGNED: checked below.
                if unsafe {
                    AdjustTokenPrivileges(
                        token.as_raw_handle(),
                        0,
                        &privileges,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    )
                } == 0
                    || last().raw_os_error() != Some(0)
                {
                    return Err(last());
                }
                // SAFETY: an impersonation token for this thread only, reverted below.
                if unsafe { SetThreadToken(std::ptr::null(), token.as_raw_handle()) } == 0 {
                    return Err(last());
                }
                // Opened with the right to restore: the right to change the owner is granted.
                let entry = open_entry_for(
                    dir,
                    windows_sys::Win32::Storage::FileSystem::WRITE_OWNER,
                    SHARE_ALL,
                );
                let result = entry.and_then(|entry| {
                    let mut owner = std::ptr::null_mut();
                    // SAFETY: a NUL-terminated SID string; `owner` is LocalAlloc'd, freed below.
                    if unsafe { ConvertStringSidToSidW(sid_text.as_ptr(), &mut owner) } == 0 {
                        return Err(last());
                    }
                    // SAFETY: an open handle and a valid SID; only the owner is set.
                    let r = unsafe {
                        SetSecurityInfo(
                            entry.as_raw_handle(),
                            SE_FILE_OBJECT,
                            OWNER_SECURITY_INFORMATION,
                            owner,
                            std::ptr::null_mut(),
                            std::ptr::null(),
                            std::ptr::null(),
                        )
                    };
                    // SAFETY: the SID allocated above, no longer used.
                    unsafe { windows_sys::Win32::Foundation::LocalFree(owner) };
                    if r == 0 {
                        Ok(())
                    } else {
                        Err(std::io::Error::from_raw_os_error(r as i32))
                    }
                });
                // SAFETY: back to the process's token.
                unsafe { RevertToSelf() };
                result
            })
            .join()
            .unwrap()
    })
}

/// Try to give `dir` an open rule (no DACL: everyone may do anything), as a program that wants
/// in would.
#[cfg(test)]
fn set_open_rule(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetNamedSecurityInfoW};
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; no owner, group or lists given but the (empty) DACL.
    let r = unsafe {
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if r == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(r as i32))
    }
}

/// The entries of a rule (SDDL), each `(...)`, in order.
#[cfg(test)]
fn rule_entries(sddl: &str) -> Vec<String> {
    sddl.split('(')
        .skip(1)
        .map(|e| format!("({}", e.trim_end_matches(|c| c != ')')))
        .collect()
}

/// A named mutex held while the app runs (`MisterCleaner.Running`), so the installer can tell
/// (Inno Setup's `AppMutex`) and wait for `/exit` before replacing or removing the program. The
/// handle closes with the process.
pub fn mark_running() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide("MisterCleaner.Running");
    // SAFETY: a NUL-terminated name; the handle is kept on purpose for the process's life.
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
    }
}

/// Let the process `pid` (the running copy, from a second launch) come to the front: this
/// launch's right to the foreground, if it has one (the user just started it), passed on.
pub fn allow_foreground(pid: u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
    // SAFETY: a plain call; it fails harmlessly when this process has no right to pass on.
    unsafe {
        AllowSetForegroundWindow(pid);
    }
}

/// The main window's handle.
fn hwnd_of(
    h: &impl raw_window_handle::HasWindowHandle,
) -> Option<windows_sys::Win32::Foundation::HWND> {
    let raw_window_handle::RawWindowHandle::Win32(w) = h.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(w.hwnd.get() as windows_sys::Win32::Foundation::HWND)
}

/// The main window brought forward for a second launch (instance.rs): restored when minimized,
/// then made the foreground window, which Windows allows with the right the second launch passed
/// on ([`allow_foreground`]). Whether it is the foreground window now; no made-up input and no
/// joined threads.
pub fn come_forward(h: &impl raw_window_handle::HasWindowHandle) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    let Some(hwnd) = hwnd_of(h) else {
        return false;
    };
    // SAFETY: the live main window's handle, on its own thread.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd) != 0 && GetForegroundWindow() == hwnd
    }
}

/// The main window's taskbar button flashes until it is clicked, as Windows has a program in the
/// background ask for the user's eye: for a second launch whose window Windows kept back.
pub fn flash(h: &impl raw_window_handle::HasWindowHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx,
    };
    let Some(hwnd) = hwnd_of(h) else {
        return;
    };
    let flash = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: the live main window's handle; `flash` outlives the call.
    unsafe { FlashWindowEx(&flash) };
}

/// One of the account's own folders as Explorer names it in `Shell Folders` ("Personal" is
/// Documents, "My Music", "My Pictures", "My Video"): the folder's real place, moved or not.
/// Read only, for the account Mister Cleaner runs as.
pub fn shell_folder(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders";
    reg_string_in(HKEY_CURRENT_USER, key, name).filter(|s| !s.is_empty())
}

/// Windows' version as `major.minor` (6.1 for Windows 7, 10.0 for Windows 10 and 11), for the
/// definitions that apply to some versions only. Windows 10 and later give their numbers in
/// `CurrentMajorVersionNumber` and `CurrentMinorVersionNumber`; Windows 7 and 8 in
/// `CurrentVersion` ("6.1"), which Windows 10 still sets to "6.3".
pub fn windows_numbers() -> Option<(u32, u32)> {
    let cur = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    if let (Some(major), Some(minor)) = (
        reg_dword(cur, "CurrentMajorVersionNumber"),
        reg_dword(cur, "CurrentMinorVersionNumber"),
    ) {
        return Some((major, minor));
    }
    let text = reg_string(cur, "CurrentVersion")?;
    let (major, minor) = text.split_once('.')?;
    Some((major.trim().parse().ok()?, minor.trim().parse().ok()?))
}

/// A REG_DWORD value under HKEY_LOCAL_MACHINE, if present.
fn reg_dword(key: &str, value: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::RRF_RT_REG_DWORD;
    let (k, v) = (wide(key), wide(value));
    let mut out = 0u32;
    let mut len = 4u32;
    // SAFETY: k and v are NUL-terminated; `out` is 4 bytes, as `len` says, and outlives the call.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut out).cast(),
            &mut len,
        )
    };
    (r == 0).then_some(out)
}

/// The registry as the account Mister Cleaner runs as sees it, for Custom Clean's detection and
/// Analyze: whether a key or a value is there, nothing else. Every key is opened for reading its
/// values only (`KEY_QUERY_VALUE`) and closed at once; nothing is written. Always 64-bit
/// Windows' native view (`KEY_WOW64_64KEY`), whatever this program's own bitness: that is the
/// view the definitions mean, and they name the 32-bit keys (`WOW6432Node`) themselves. A 32-bit
/// build would otherwise see `HKLM\SOFTWARE` redirected and miss 64-bit programs' keys. On
/// 32-bit Windows the flag is ignored.
pub struct LiveRegistry;

impl LiveRegistry {
    fn open(key: &mcl_cleaners::RegKey) -> Option<RegKeyHandle> {
        use mcl_cleaners::Hive;
        use windows_sys::Win32::System::Registry::{
            HKEY_CLASSES_ROOT, HKEY_CURRENT_CONFIG, HKEY_CURRENT_USER, HKEY_USERS, KEY_QUERY_VALUE,
            KEY_WOW64_64KEY, RegOpenKeyExW,
        };
        let root = match key.hive {
            Hive::CurrentUser => HKEY_CURRENT_USER,
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
            Hive::Users => HKEY_USERS,
            Hive::ClassesRoot => HKEY_CLASSES_ROOT,
            Hive::CurrentConfig => HKEY_CURRENT_CONFIG,
        };
        let path = wide(&key.path);
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: `path` is NUL-terminated and outlives the call; `h` receives the opened key,
        // which RegKeyHandle closes.
        let r = unsafe {
            RegOpenKeyExW(
                root,
                path.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_WOW64_64KEY,
                &mut h,
            )
        };
        (r == 0).then_some(RegKeyHandle(h))
    }
}

/// An opened registry key, closed when dropped.
struct RegKeyHandle(HKEY);

impl Drop for RegKeyHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Registry::RegCloseKey;
        // SAFETY: a key RegOpenKeyExW opened, closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

/// How many names a file has, for Analyze to know Mister Cleaner's own files by any of them (#48).
pub struct FileNames;

impl mcl_cleaners::HardLinks for FileNames {
    fn of(&self, path: &std::path::Path) -> mcl_cleaners::Links {
        changes::names_of(path)
    }
}

/// The longest registry text read for Analyze, in bytes: a path is far shorter.
const MOST_VALUE_BYTES: u32 = 1 << 20;

impl mcl_cleaners::RegistryView for LiveRegistry {
    fn value_text(&self, key: &mcl_cleaners::RegKey, name: &str) -> mcl_cleaners::ValueText {
        use mcl_cleaners::ValueText;
        use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA};
        use windows_sys::Win32::System::Registry::{
            REG_EXPAND_SZ, REG_MULTI_SZ, REG_SZ, RegQueryValueExW,
        };
        // A key that is gone, or that can't be read: Analyze found it there just before.
        let Some(h) = LiveRegistry::open(key) else {
            return ValueText::Unreadable;
        };
        let name = wide(name);
        let mut data: Vec<u16> = Vec::new();
        loop {
            let (mut kind, mut bytes) = (0u32, (data.len() * 2) as u32);
            let to = if data.is_empty() {
                std::ptr::null_mut()
            } else {
                data.as_mut_ptr().cast()
            };
            // SAFETY: an open key and a NUL-terminated name; `to` is null (only the size is asked
            // for) or holds `bytes` bytes.
            let r = unsafe {
                RegQueryValueExW(
                    h.0,
                    name.as_ptr(),
                    std::ptr::null(),
                    &mut kind,
                    to,
                    &mut bytes,
                )
            };
            return match r {
                ERROR_FILE_NOT_FOUND => ValueText::NoText,
                0 if ![REG_SZ, REG_EXPAND_SZ, REG_MULTI_SZ].contains(&kind) => ValueText::NoText,
                0 if bytes == 0 => ValueText::Text(String::new()),
                0 if !data.is_empty() => {
                    data.truncate((bytes / 2) as usize);
                    let text = String::from_utf16_lossy(&data);
                    ValueText::Text(text.trim_end_matches('\0').replace('\0', "\n"))
                }
                // The size is known now; or it grew meanwhile, and is asked for again.
                0 | ERROR_MORE_DATA if bytes <= MOST_VALUE_BYTES => {
                    data = vec![0; (bytes as usize).div_ceil(2).max(data.len() + 1)];
                    continue;
                }
                _ => ValueText::Unreadable,
            };
        }
    }

    fn key_exists(&self, key: &mcl_cleaners::RegKey) -> bool {
        LiveRegistry::open(key).is_some()
    }

    fn value_exists(&self, key: &mcl_cleaners::RegKey, name: &str) -> bool {
        use windows_sys::Win32::System::Registry::RegQueryValueExW;
        let Some(h) = LiveRegistry::open(key) else {
            return false;
        };
        let name = wide(name);
        // SAFETY: an open key and a NUL-terminated name; no data is asked for (null buffers).
        let r = unsafe {
            RegQueryValueExW(
                h.0,
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        r == 0
    }
}

/// Windows' name, edition, version and build for the log's first line: "Windows 11 Pro 64-bit
/// (24H2, build 26100)".
pub fn windows_version() -> String {
    let cur = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let (os, _) = system_lines();
    let release = reg_string(cur, "DisplayVersion").or_else(|| reg_string(cur, "ReleaseId"));
    let build = reg_string(cur, "CurrentBuildNumber").unwrap_or_else(|| "?".into());
    match release {
        Some(r) => format!("{os} ({r}, build {build})"),
        None => format!("{os} (build {build})"),
    }
}

// ---- Crash reports (crash.rs, mcl-crash) -------------------------------------------------------

/// The app's process `pid`, held open for the crash monitor (mcl-crash's `monitor::watch`, which
/// calls this once it has read the app's key): while the handle lives, Windows gives that id to no
/// other process, so a dump asked for by it is never of another program. Refused when the app has
/// ended: its id may be another program's by now.
pub fn hold_app(pid: u32) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::AsHandle;
    hold_while_open(pid, std::io::stdin().as_handle())
}

/// The process `pid`, opened and known to be the one that holds the other end of `pipe` (empty by
/// now, and only that process has its other end). Opened first, asked after: an end still open once
/// the process is held means its owner was running all along, so the id was still its own when it
/// was opened. No clock is involved.
fn hold_while_open(
    pid: u32,
    pipe: std::os::windows::io::BorrowedHandle<'_>,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    let app = open_process(pid)?;
    still_open(pipe)?;
    Ok(app)
}

/// The process `pid`, opened to read its memory.
fn open_process(pid: u32) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
    };
    // SAFETY: opens a process by its id, nothing else.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if h.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: a handle just opened, owned once.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Whether the other end of `pipe` is still open, or why that can't be told. Nothing is taken from
/// it. A pipe with something left in it answers as an open one does even when its other end is
/// closed (Windows says so only once it is empty): that is no proof, and an error.
fn still_open(pipe: std::os::windows::io::BorrowedHandle<'_>) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::ERROR_BROKEN_PIPE;
    let mut left = 0u32;
    // SAFETY: an open handle, no buffer asked for, and `left` outlives the call.
    let ok = unsafe {
        windows_sys::Win32::System::Pipes::PeekNamedPipe(
            pipe.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut left,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let e = std::io::Error::last_os_error();
        let ended = e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32);
        let what = if ended {
            "the app has ended"
        } else {
            "whether the app still runs can't be told"
        };
        return Err(std::io::Error::new(e.kind(), format!("{what}: {e}")));
    }
    if left > 0 {
        return Err(std::io::Error::other(
            "the app's pipe isn't empty: whether the app still runs can't be told",
        ));
    }
    Ok(())
}

/// What the crash monitor does with a dump's file by its handle (mcl-crash's `dumpfile`).
pub const DUMP_FILE: mcl_crash::dumpfile::ByHandle = mcl_crash::dumpfile::ByHandle {
    going: mark_going,
    rename: |file, to| {
        rename_in_place(
            &file.try_clone()?.into(),
            to.file_name().unwrap_or_default(),
        )
    },
};

/// The file open as `file` (with the right to delete it) marked to be removed when its last handle
/// closes, however the program that has it ends, or that mark taken off again (`going` false):
/// `FileDispositionInfo`, which every Windows and file system has. (`FileDispositionInfoEx`'s way of
/// deleting takes the name away at once, for good.)
fn mark_going(file: &std::fs::File, going: bool) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
    };
    let info = FILE_DISPOSITION_INFO { DeleteFile: going };
    // SAFETY: an open handle; `info` is the class's structure and outlives the call.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

static CRASH_HANDLER: std::sync::OnceLock<mcl_crash::crash_handler::CrashHandler> =
    std::sync::OnceLock::new();

/// Catch native crashes (access violations, stack overflows: Windows' structured exceptions) and
/// have `reporter`'s monitor dump this process when one comes. False when it can't attach.
pub fn attach_crash_handler(reporter: std::sync::Arc<mcl_crash::client::Reporter>) -> bool {
    use mcl_crash::crash_handler::{CrashEventResult, CrashHandler, make_crash_event};
    // SAFETY: the closure runs in the exception's context; it only asks the monitor for the dump
    // over the connection already open (no lock, no allocation: `Reporter::dump`); before the
    // connection is made the dump is refused and the process ends Windows' way.
    let event = unsafe { make_crash_event(move |cc| CrashEventResult::Handled(reporter.dump(cc))) };
    match CrashHandler::attach(event) {
        Ok(h) => CRASH_HANDLER.set(h).is_ok(),
        Err(e) => {
            tracing::warn!("crash handler not attached: {e}");
            false
        }
    }
}

/// Have the monitor dump this process now (a panic, a freeze): every thread, this one asking.
/// The process goes on. False when no dump was written.
pub fn dump_now() -> bool {
    CRASH_HANDLER.get().is_some_and(|h| {
        matches!(
            h.simulate_exception(None),
            mcl_crash::crash_handler::CrashEventResult::Handled(true)
        )
    })
}

/// This thread's id as Windows (and so the dump) knows it.
pub fn thread_id() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// The processor time thread `tid` has had so far (user and kernel), in ms: the freeze
/// watchdog's measure of a loop against a wait. None when Windows doesn't say.
pub fn thread_cpu_ms(tid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
    };
    // 100 ns units to ms.
    let ms =
        |t: FILETIME| ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) / 10_000;
    // SAFETY: the handle is checked and closed; the out-parameters are locals of the right type.
    unsafe {
        let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, tid);
        if h.is_null() {
            return None;
        }
        let z = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (z, z, z, z);
        let ok = GetThreadTimes(h, &mut created, &mut exited, &mut kernel, &mut user) != 0;
        CloseHandle(h);
        ok.then(|| ms(kernel) + ms(user))
    }
}

/// No error box of Windows' own for this process and the programs it starts (they inherit the
/// mode): no "stopped working" box for a crash the handler misses, no "insert a disk" box. For
/// the crash tests only (crash.rs): a crash made on purpose opens nothing on anyone's screen.
pub fn quiet_errors() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
    };
    // SAFETY: a plain call that sets this process's error mode.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
}

/// Makes Windows fail a call on a drive with no media (an empty card reader or removable drive)
/// instead of showing its "No Disk" box, which would be a window on the user's screen and would
/// hold the calling thread until dismissed. For the calling thread only: the process's error
/// mode would be inherited by the programs Mister Cleaner starts. Windows 7 and later.
pub fn quiet_thread_errors() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetThreadErrorMode,
    };
    let mut old = 0;
    // SAFETY: plain calls on this thread's own error mode; `old` is written.
    let ok = unsafe {
        SetThreadErrorMode(
            GetThreadErrorMode() | SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut old,
        )
    };
    if ok == 0 {
        tracing::warn!("couldn't quiet this thread's critical-error boxes");
    }
}

/// Whether the calling thread fails a call on a drive with no media quietly: its error mode
/// has both of [`quiet_thread_errors`]'s flags. For the tests of each thread that touches
/// drives (#101).
#[cfg(test)]
pub fn thread_errors_are_quiet() -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        GetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX,
    };
    let both = SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
    // SAFETY: a plain call that reads this thread's own mode.
    unsafe { GetThreadErrorMode() & both == both }
}

/// The crash test's access violation (`MCL_CRASH_TEST=crash`, crash.rs): a write through a null
/// pointer, the kind of crash the reports are about.
#[inline(never)]
pub fn crash_now() {
    // SAFETY: none, on purpose: the crash reports' own test, in debug and `dev` builds only.
    unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u32>(), 1) };
}

/// Put `s` on the clipboard as text, owned by the main window. False when the clipboard was
/// busy (another program holds it open) or refused it.
pub fn copy_text(s: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    /// Windows' standard format for UTF-16 text.
    const CF_UNICODETEXT: u32 = 13;
    let text = wide(s);
    let owner = MAIN_WINDOW.load(Ordering::Relaxed) as windows_sys::Win32::Foundation::HWND;
    // SAFETY: the clipboard is opened and closed here; the memory handed over is a movable global
    // block holding exactly `text` (NUL included), which the clipboard owns once it is set and is
    // freed here otherwise.
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        let mut set = false;
        if EmptyClipboard() != 0 {
            let mem = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
            if !mem.is_null() {
                let p = GlobalLock(mem).cast::<u16>();
                if !p.is_null() {
                    std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
                    GlobalUnlock(mem);
                    set = !SetClipboardData(CF_UNICODETEXT, mem).is_null();
                }
                if !set {
                    GlobalFree(mem);
                }
            }
        }
        CloseClipboard();
        set
    }
}

/// Open `target` (a web address, a folder) as the desktop's own user, unelevated: the desktop's
/// shell runs it (`IShellDispatch2::ShellExecute` of the desktop window's shell view, found
/// through `IShellWindows`), the documented way for an elevated program to start something as
/// the signed-in user. Mister Cleaner runs elevated, and a browser or a folder window started
/// from it directly would be elevated too. With no desktop shell (Explorer not running, or
/// replaced) nothing is started: an error, and the window offers the link to copy instead.
/// Blocks until the shell answered: call it on a thread of its own (it starts COM there).
pub fn open_as_desktop(target: &std::ffi::OsStr) -> std::io::Result<()> {
    let target = windows::core::BSTR::from_wide(&wide_os(target));
    desktop_shell_execute(&target)
        .map_err(|e| std::io::Error::other(format!("the desktop's shell: {e}")))
}

/// `s` as UTF-16, without a terminating nul.
fn wide_os(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().collect()
}

/// [`open_as_desktop`]'s COM calls, on the calling thread (made for them). `target` is only
/// lent to the COM scope; its error comes back as plain data (#108).
fn desktop_shell_execute(target: &windows::core::BSTR) -> std::io::Result<()> {
    use windows::Win32::System::Variant::VARIANT;
    with_com(|| {
        let shell = desktop_shell()?;
        let empty = VARIANT::default();
        // No arguments, folder or verb (the default one: open), shown as it normally is.
        // SAFETY: a COM call with its documented arguments, each a local that outlives it.
        unsafe { shell.ShellExecute(target, &empty, &empty, &empty, &empty) }
    })
}

/// `f` with COM started on this thread (a single-threaded apartment), ended after it: every
/// interface `f` used is released by then. Nothing of COM's leaves the scope (#108): `T` is
/// `Copy`, which no interface, `BSTR` or `VARIANT` is, and an error comes back as plain data
/// ([`com_error`]), made while COM is still started.
fn with_com<T: Copy>(f: impl FnOnce() -> windows::core::Result<T>) -> std::io::Result<T> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    /// Undoes this thread's COM start when dropped.
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: paired with the successful CoInitializeEx below, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
    // SAFETY: no arguments but the apartment's kind; balanced by `Com`.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(com_error)?;
    let _com = Com;
    // Made plain before `_com` ends COM: a `windows::core::Error` holds the thread's error
    // object (`IErrorInfo`), and releasing it after `CoUninitialize` can call into a DLL that
    // is gone (an access violation).
    f().map_err(com_error)
}

/// A COM error as plain data, its text and its code, holding no COM object: it can outlive the
/// COM scope it was made in.
fn com_error(e: windows::core::Error) -> std::io::Error {
    let code = e.code().0 as u32;
    let message = e.message();
    drop(e);
    std::io::Error::other(format!("{message} ({code:#010x})"))
}

/// The desktop's shell (`IShellDispatch2`), through the desktop window's shell view: an error
/// when there is no desktop shell (Explorer not running, or another shell). COM started.
fn desktop_shell() -> windows::core::Result<windows::Win32::UI::Shell::IShellDispatch2> {
    use windows::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IServiceProvider,
    };
    use windows::Win32::System::Variant::{VARIANT, VT_I4};
    use windows::Win32::UI::Shell::{
        CSIDL_DESKTOP, IShellBrowser, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser,
        SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
    };
    use windows::core::Interface;
    // Each step's failure says which step it was, for the log.
    fn at<T>(r: windows::core::Result<T>, step: &str) -> windows::core::Result<T> {
        r.map_err(|e| windows::core::Error::new(e.code(), format!("{step}: {}", e.message())))
    }
    // SAFETY: COM calls with their documented arguments; every pointer handed over is a local
    // that outlives its call, and each interface is released when dropped.
    unsafe {
        let windows: IShellWindows = at(
            CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER),
            "the shell's windows",
        )?;
        let mut desktop = VARIANT::default();
        (*desktop.Anonymous.Anonymous).vt = VT_I4;
        (*desktop.Anonymous.Anonymous).Anonymous.lVal = CSIDL_DESKTOP as i32;
        let empty = VARIANT::default();
        let mut hwnd = 0i32;
        let found: IDispatch = at(
            windows.FindWindowSW(&desktop, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH),
            "the desktop's window",
        )?;
        let services = at(found.cast::<IServiceProvider>(), "the desktop's services")?;
        let browser: IShellBrowser = at(
            services.QueryService(&SID_STopLevelBrowser),
            "the desktop's browser",
        )?;
        let view = at(browser.QueryActiveShellView(), "the desktop's view")?;
        let background: IDispatch = at(
            view.GetItemObject(SVGIO_BACKGROUND),
            "the view's background",
        )?;
        let folder = at(
            background.cast::<IShellFolderViewDual>(),
            "the view's folder",
        )?;
        let app = at(folder.Application(), "the shell's application")?;
        at(app.cast(), "the shell's dispatch")
    }
}

// ---- The own icons of what MCL lists: programs, files, Windows items, devices and packaged apps
// (appicons.rs, #87). Read-only: nothing here writes, launches or changes anything. Every call
// newer than Windows 7 is looked up at run time (`late`), never imported, so the program still
// starts there; the rest (shell32, user32, gdi32, setupapi, ole32) is in Windows 7 SP1. ----

/// Icons as pixels: from a file and index, the shell, the stock icons, SetupAPI and packages.
pub mod icon {
    use std::ffi::{CStr, OsStr, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DICLASSPROP_INSTALLER, DIGCF_PRESENT, HDEVINFO, SP_DEVINFO_DATA,
        SetupDiCreateDeviceInfoList, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetClassPropertyW, SetupDiGetDeviceInstanceIdW,
        SetupDiLoadClassIcon, SetupDiLoadDeviceIcon, SetupDiOpenDeviceInfoW,
    };
    use windows_sys::Win32::Devices::Properties::{DEVPKEY_DeviceClass_IconPath, DEVPROPTYPE};
    use windows_sys::Win32::Foundation::{
        ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, HMODULE, INVALID_HANDLE_VALUE, SIZE,
    };
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ, RGBQUAD,
    };
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_READ, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegCloseKey,
        RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
    };
    use windows_sys::Win32::UI::Shell::{
        SHCreateItemFromParsingName, SHDefExtractIconW, SHFILEINFOW, SHGFI_ICON,
        SHGFI_ICONLOCATION, SHGFI_LARGEICON, SHGSI_ICON, SHGSI_ICONLOCATION, SHGSI_LARGEICON,
        SHGSI_SYSICONINDEX, SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SIID_FOLDER,
        SIIGBF_ICONONLY,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
    };
    use windows_sys::core::{GUID, HRESULT, PCWSTR, PWSTR};

    pub use crate::appicons::Pixels;

    /// The largest icon Windows keeps, and so the largest size asked for.
    pub const MAX: u32 = 256;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(Some(0)).collect()
    }

    pub(super) fn until_nul(buf: &[u16]) -> String {
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..n])
    }

    /// An icon handle, destroyed when dropped.
    struct Icon(HICON);
    impl Drop for Icon {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the handle is ours (returned by the call that made it) and used no more.
                unsafe { DestroyIcon(self.0) };
            }
        }
    }

    /// A GDI object (a bitmap), deleted when dropped.
    struct Gdi(HGDIOBJ);
    impl Drop for Gdi {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the object is ours, selected into no DC, and used no more.
                unsafe { DeleteObject(self.0) };
            }
        }
    }

    /// A memory DC for reading bitmaps' bits, deleted when dropped.
    struct Dc(HDC);
    impl Dc {
        fn new() -> Option<Dc> {
            // SAFETY: a DC compatible with the screen; no window is involved.
            let dc = unsafe { CreateCompatibleDC(null_mut()) };
            (!dc.is_null()).then_some(Dc(dc))
        }
    }
    impl Drop for Dc {
        fn drop(&mut self) {
            // SAFETY: the DC is ours and nothing is selected into it.
            unsafe { DeleteDC(self.0) };
        }
    }

    /// COM on this thread (a single-threaded apartment: the shell's calls need it) while the
    /// guard lives, on the stack of the code that needs it. The loader's thread holds one for as
    /// long as it runs, so the shell's calls inside it only count up and down; the apartment
    /// starts once and ends when the thread's work returns, never in a thread-local's destructor
    /// (that runs under the loader lock, where `CoUninitialize` isn't allowed).
    pub struct Com {
        /// This guard's CoInitializeEx counted (S_OK or S_FALSE): undone when it drops.
        counted: bool,
        /// This guard started the apartment (S_OK): the thread had none before (tests).
        #[cfg(test)]
        started: bool,
        /// Not Send: undone on the thread that made it.
        _thread: std::marker::PhantomData<*const ()>,
    }
    impl Com {
        pub fn init() -> Com {
            // SAFETY: no reserved pointer; a thread that has COM already answers S_FALSE (counted,
            // so undone below) or RPC_E_CHANGED_MODE (not counted, nothing to undo).
            let hr = unsafe {
                CoInitializeEx(
                    null(),
                    (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
                )
            };
            Com {
                counted: hr >= 0,
                #[cfg(test)]
                started: hr == 0,
                _thread: std::marker::PhantomData,
            }
        }

        /// Whether this guard started the thread's apartment (it had none before).
        #[cfg(test)]
        pub fn started(&self) -> bool {
            self.started
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.counted {
                // SAFETY: balances this guard's own successful CoInitializeEx; a guard lives on
                // the stack of the thread that made it (it isn't Send), so this is that thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// The file at `path`, opened to be read, only when it is a plain file (never a link itself,
    /// a link not followed) whose path as Windows gives it for the open handle (its final path,
    /// every link on its way resolved) is under `root`, a folder's final path ([`real_dir`]).
    /// The check is made on the handle the caller then reads from, so a link swapped in at any
    /// time before the open leads out of `root` and is refused; while it is open, others may
    /// only read the file (it can't be changed, renamed or removed meanwhile).
    pub fn open_under(root: &Path, path: &Path) -> Option<std::fs::File> {
        use windows_sys::Win32::Storage::FileSystem::{FILE_READ_DATA, FILE_SHARE_READ};
        let h = super::open_entry_for(path, FILE_READ_DATA, FILE_SHARE_READ).ok()?;
        if !plain_file(&h) {
            return None;
        }
        let real = super::final_path(&h).ok()?;
        real.starts_with(root).then(|| std::fs::File::from(h))
    }

    /// Whether the entry open as `h` is a plain file: not a link (a junction, symbolic link or
    /// mount point) nor a folder.
    fn plain_file(h: &std::os::windows::io::OwnedHandle) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
            GetFileInformationByHandle,
        };
        // SAFETY: a plain structure, all zeros until the call fills it.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: an open handle; `info` outlives the call.
        if unsafe { GetFileInformationByHandle(h.as_raw_handle(), &mut info) } == 0 {
            return false;
        }
        info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) == 0
    }

    /// The final path of the folder `dir` (as Windows gives it for an open handle, every link
    /// resolved), when it is a plain folder (not a link itself) and every link on its way is one
    /// the account's unelevated programs can't have made, changed or moved there
    /// ([`super::link_kept_by_admin`]: Windows' own, or an administrator's kept from them).
    /// Files are then read from under it with [`open_under`]. None otherwise: a folder a user's
    /// program could point anywhere.
    pub fn real_dir(dir: &Path) -> Option<PathBuf> {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        let h = super::open_entry(dir, super::SHARE_ALL).ok()?;
        super::plain_folder(&h).ok()?;
        // The folders above it, the drive's root aside.
        for above in dir.ancestors().skip(1).filter(|a| a.parent().is_some()) {
            let md = std::fs::symlink_metadata(above).ok()?;
            if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                && !super::link_kept_by_admin(above)
            {
                return None;
            }
        }
        super::final_path(&h).ok()
    }

    /// Whether drive `letter` is on this PC (a fixed, removable, optical or RAM disk): never a
    /// network drive, whose files would be read from another computer.
    pub fn is_local_drive(letter: char) -> bool {
        if !letter.is_ascii_alphabetic() {
            return false;
        }
        let root = wide(OsStr::new(&format!("{letter}:\\")));
        // SAFETY: root is NUL-terminated; the call only reads the drive's kind.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        // DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_CDROM, DRIVE_RAMDISK (winbase.h); not
        // DRIVE_REMOTE (4), nor an unknown kind or a letter with no drive (0, 1).
        matches!(kind, 2 | 3 | 5 | 6)
    }

    /// A bitmap's width and height.
    fn bitmap_size(bm: HBITMAP) -> Option<(u32, u32)> {
        // SAFETY: BITMAP is plain data; GetObjectW fills at most its size.
        let mut b: BITMAP = unsafe { std::mem::zeroed() };
        let n = unsafe {
            GetObjectW(
                bm,
                std::mem::size_of::<BITMAP>() as i32,
                (&mut b as *mut BITMAP).cast(),
            )
        };
        (n != 0 && b.bmWidth > 0 && b.bmHeight != 0)
            .then(|| (b.bmWidth as u32, b.bmHeight.unsigned_abs()))
    }

    fn header(w: u32, h: u32, bits: u16) -> BITMAPINFOHEADER {
        BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            // Negative: rows top first.
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: bits,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        }
    }

    /// `bm`'s pixels as 32-bit BGRA rows, top first (its alpha byte kept as it is).
    fn bgra_bits(dc: &Dc, bm: HBITMAP, w: u32, h: u32) -> Option<Vec<u8>> {
        let mut bi = BITMAPINFO {
            bmiHeader: header(w, h, 32),
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        let mut out = vec![0u8; (w * h * 4) as usize];
        // SAFETY: `out` holds h rows of w 32-bit pixels, as the header asks; bm is in no DC.
        let n = unsafe {
            GetDIBits(
                dc.0,
                bm,
                0,
                h,
                out.as_mut_ptr().cast(),
                &mut bi,
                DIB_RGB_COLORS,
            )
        };
        (n == h as i32).then_some(out)
    }

    /// The bytes of one row of a 1-bit bitmap `w` pixels wide (rows are padded to 4 bytes).
    pub fn mask_stride(w: u32) -> usize {
        w.div_ceil(32) as usize * 4
    }

    /// `bm`'s pixels as 1-bit rows, top first: a set bit is a 1 in a mask.
    fn mask_bits(dc: &Dc, bm: HBITMAP, w: u32, h: u32) -> Option<Vec<u8>> {
        // BITMAPINFO with room for the two colours a 1-bit bitmap's table has.
        #[repr(C)]
        struct Info {
            header: BITMAPINFOHEADER,
            colors: [RGBQUAD; 2],
        }
        let zero = RGBQUAD {
            rgbBlue: 0,
            rgbGreen: 0,
            rgbRed: 0,
            rgbReserved: 0,
        };
        let mut bi = Info {
            header: header(w, h, 1),
            colors: [zero, zero],
        };
        let mut out = vec![0u8; mask_stride(w) * h as usize];
        // SAFETY: `out` holds h padded 1-bit rows; `bi` has room for the two-colour table.
        let n = unsafe {
            GetDIBits(
                dc.0,
                bm,
                0,
                h,
                out.as_mut_ptr().cast(),
                (&mut bi as *mut Info).cast(),
                DIB_RGB_COLORS,
            )
        };
        if n != h as i32 {
            return None;
        }
        // The table says which index is white: a monochrome bitmap's 1 is normally white, but
        // read it rather than assume it.
        let one_is_white = bi.colors[1].rgbRed > bi.colors[0].rgbRed;
        if !one_is_white {
            out.iter_mut().for_each(|b| *b = !*b);
        }
        Some(out)
    }

    fn bit(rows: &[u8], stride: usize, x: u32, y: u32) -> bool {
        rows.get(y as usize * stride + x as usize / 8)
            .is_some_and(|b| b & (0x80 >> (x % 8)) != 0)
    }

    /// The straight-alpha RGBA of an icon made of `color` (32-bit BGRA rows, top first; None for
    /// a two-colour icon) and its 1-bit AND mask (set: transparent), and, for a two-colour icon,
    /// its XOR mask (set: white). A colour icon with any alpha keeps it, as Windows draws it (the
    /// mask is ignored then); one without takes its transparency from the mask.
    pub fn icon_pixels(
        w: u32,
        h: u32,
        color: Option<&[u8]>,
        and: Option<&[u8]>,
        xor: Option<&[u8]>,
    ) -> Pixels {
        let stride = mask_stride(w);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        let has_alpha = color.is_some_and(|c| c.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let masked = and.is_some_and(|m| bit(m, stride, x, y));
                match color {
                    Some(c) => {
                        let p = c.get(i..i + 4).unwrap_or(&[0; 4]);
                        let a = if has_alpha {
                            p[3]
                        } else if masked {
                            0
                        } else {
                            255
                        };
                        rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
                    }
                    None => {
                        let white = xor.is_some_and(|m| bit(m, stride, x, y));
                        // AND set and XOR clear shows what is behind: transparent. AND set and
                        // XOR set inverts what is behind: drawn black, as on a light list.
                        let px = match (masked, white) {
                            (true, false) => [0, 0, 0, 0],
                            (false, true) => [255, 255, 255, 255],
                            _ => [0, 0, 0, 255],
                        };
                        rgba.extend_from_slice(&px);
                    }
                }
            }
        }
        Pixels { w, h, rgba }
    }

    /// The straight-alpha RGBA of a 32-bit bitmap from the shell (BGRA rows, top first). Its
    /// alpha is premultiplied (an image made for AlphaBlend) unless some pixel is brighter than
    /// its alpha, which only straight alpha allows; no alpha at all means opaque.
    pub fn bitmap_pixels(w: u32, h: u32, bgra: &[u8]) -> Pixels {
        let any_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        let premultiplied = any_alpha
            && bgra
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]);
        let mut rgba = Vec::with_capacity(bgra.len());
        for p in bgra.as_chunks::<4>().0.iter() {
            let (b, g, r) = (p[0], p[1], p[2]);
            let a = if any_alpha { p[3] } else { 255 };
            let un = |c: u8| -> u8 {
                if !premultiplied {
                    c
                } else if a == 0 {
                    0
                } else {
                    ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[un(r), un(g), un(b), a]);
        }
        Pixels { w, h, rgba }
    }

    /// An icon handle's pixels, at the size it was made.
    pub(crate) fn hicon_pixels(h: HICON) -> Option<Pixels> {
        // SAFETY: ICONINFO is plain data; GetIconInfo fills it and hands us both bitmaps.
        let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
        if unsafe { GetIconInfo(h, &mut ii) } == 0 {
            return None;
        }
        // Both bitmaps are copies made for us: deleted on every path.
        let (color, mask) = (Gdi(ii.hbmColor), Gdi(ii.hbmMask));
        let dc = Dc::new()?;
        if !color.0.is_null() {
            let (w, h) = bitmap_size(color.0)?;
            let c = bgra_bits(&dc, color.0, w, h)?;
            let m = (!mask.0.is_null())
                .then(|| mask_bits(&dc, mask.0, w, h))
                .flatten();
            Some(icon_pixels(w, h, Some(&c), m.as_deref(), None))
        } else {
            // A two-colour icon: one bitmap twice as high, the AND mask over the XOR mask.
            let (w, h2) = bitmap_size(mask.0)?;
            let h = h2 / 2;
            let m = mask_bits(&dc, mask.0, w, h * 2)?;
            let half = mask_stride(w) * h as usize;
            Some(icon_pixels(w, h, None, Some(&m[..half]), Some(&m[half..])))
        }
    }

    /// The icon at `index` in `file` (an .exe, .dll or .ico; a negative index is a resource id),
    /// made at `px` x `px` from the file's nearest stored size (its 256 px art where it has it).
    pub fn from_file(file: &Path, index: i32, px: u32) -> Option<Pixels> {
        let px = px.clamp(1, MAX);
        let f = wide(file.as_os_str());
        let mut large: HICON = null_mut();
        // SAFETY: f is NUL-terminated; the size's low word is the large icon's, the small one
        // isn't asked for. The icon is ours to destroy.
        let hr = unsafe { SHDefExtractIconW(f.as_ptr(), index, 0, &mut large, null_mut(), px) };
        let icon = Icon(large);
        if hr == 0
            && !icon.0.is_null()
            && let Some(p) = hicon_pixels(icon.0)
        {
            return Some(p);
        }
        drop(icon);
        let (mut h, mut id): (HICON, u32) = (null_mut(), 0);
        // SAFETY: room for one icon and its id; the icon is ours to destroy.
        let n = unsafe {
            PrivateExtractIconsW(
                f.as_ptr(),
                index,
                px as i32,
                px as i32,
                &mut h,
                &mut id,
                1,
                0,
            )
        };
        let icon = Icon(h);
        if n == 0 || n == u32::MAX || icon.0.is_null() {
            return None;
        }
        hicon_pixels(icon.0)
    }

    /// The process's first icon request to the shell, made once, by one thread, while the others
    /// wait. That request makes the shell's lists of icons, and an icon another thread asks for
    /// meanwhile isn't given: SHGetStockIconInfo answers E_OUTOFMEMORY and SHGetFileInfoW gives no
    /// icon, though the same request passes once the lists are there (#154). Called before every
    /// request that uses the lists.
    fn shell_lists() {
        static MADE: std::sync::Once = std::sync::Once::new();
        MADE.call_once(|| {
            // Any stock icon's place in the lists: it makes them, and no icon to destroy. Should it
            // fail, the requests after it go as they would have without it.
            stock_call(SIID_FOLDER, SHGSI_SYSICONINDEX);
        });
    }

    /// IShellItemImageFactory (Vista and later): an item's image at the size asked.
    const IID_IMAGE_FACTORY: GUID = GUID::from_u128(0xbcc18b79_ba16_442f_80c4_8a59c30c463b);

    #[repr(C)]
    struct ImageFactoryVtbl {
        _query_interface: usize,
        _add_ref: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_image: unsafe extern "system" fn(*mut c_void, SIZE, i32, *mut HBITMAP) -> HRESULT,
    }

    /// The shell's own icon for `path` (a program, a file, a folder) as Explorer shows it, at
    /// `px` x `px`: the item's image factory, icons only (never a thumbnail of its contents).
    pub fn shell_image(path: &Path, px: u32) -> Option<Pixels> {
        let px = px.clamp(1, MAX) as i32;
        let _com = Com::init();
        shell_lists();
        let p = wide(path.as_os_str());
        let mut obj: *mut c_void = null_mut();
        // SAFETY: p is NUL-terminated; on success obj is an IShellItemImageFactory we release.
        let hr = unsafe {
            SHCreateItemFromParsingName(p.as_ptr(), null_mut(), &IID_IMAGE_FACTORY, &mut obj)
        };
        if hr < 0 || obj.is_null() {
            return None;
        }
        let mut bm: HBITMAP = null_mut();
        // SAFETY: obj is a live COM object whose first field is its vtable; GetImage's bitmap
        // is ours to delete; the object is released once.
        let hr = unsafe {
            let vtbl = &**(obj as *mut *const ImageFactoryVtbl);
            let hr = (vtbl.get_image)(obj, SIZE { cx: px, cy: px }, SIIGBF_ICONONLY, &mut bm);
            (vtbl.release)(obj);
            hr
        };
        let bm = Gdi(bm);
        if hr < 0 || bm.0.is_null() {
            return None;
        }
        let (w, h) = bitmap_size(bm.0)?;
        let dc = Dc::new()?;
        let bgra = bgra_bits(&dc, bm.0, w, h)?;
        Some(bitmap_pixels(w, h, &bgra))
    }

    fn file_info(path: &Path, flags: u32) -> Option<SHFILEINFOW> {
        let _com = Com::init();
        if flags & SHGFI_ICON != 0 {
            shell_lists();
        }
        let p = wide(path.as_os_str());
        // SAFETY: SHFILEINFOW is plain data, passed with its size.
        let mut fi: SHFILEINFOW = unsafe { std::mem::zeroed() };
        let r = unsafe {
            SHGetFileInfoW(
                p.as_ptr(),
                0,
                &mut fi,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        (r != 0).then_some(fi)
    }

    /// Where the shell takes `path`'s icon from: a file and an index, as for `from_file`.
    pub fn shell_icon_location(path: &Path) -> Option<(PathBuf, i32)> {
        let fi = file_info(path, SHGFI_ICONLOCATION)?;
        // A copy first: SHFILEINFOW is packed on 32-bit Windows, where a reference to its field
        // may be unaligned (E0793).
        let file = until_nul(&{ fi.szDisplayName });
        (!file.is_empty()).then(|| (PathBuf::from(file), fi.iIcon))
    }

    /// The shell's large icon for `path`, at the system's large size (32 px at 100 %): the last
    /// resort when nothing gives one at the size asked.
    pub fn shell_large_icon(path: &Path) -> Option<Pixels> {
        let fi = file_info(path, SHGFI_ICON | SHGFI_LARGEICON)?;
        let icon = Icon(fi.hIcon);
        (!icon.0.is_null()).then(|| hicon_pixels(icon.0)).flatten()
    }

    fn stock_info(siid: i32, flags: u32) -> Option<SHSTOCKICONINFO> {
        // Without COM of its own a thread borrows another's multi-threaded COM, and the call
        // crashes when that one ends meanwhile.
        let _com = Com::init();
        if flags & SHGSI_ICON != 0 {
            shell_lists();
        }
        stock_call(siid, flags)
    }

    /// [`stock_info`]'s call alone.
    fn stock_call(siid: i32, flags: u32) -> Option<SHSTOCKICONINFO> {
        // SAFETY: SHSTOCKICONINFO is plain data, its size set as the call asks.
        let mut s: SHSTOCKICONINFO = unsafe { std::mem::zeroed() };
        s.cbSize = std::mem::size_of::<SHSTOCKICONINFO>() as u32;
        let hr = unsafe { SHGetStockIconInfo(siid, flags, &mut s) };
        (hr >= 0).then_some(s)
    }

    /// Where one of the shell's stock icons (the Recycle Bin, a folder, a drive...; `siid` is
    /// its SIID number) lives: a file and an index, for `from_file` at any size.
    pub fn stock_location(siid: i32) -> Option<(PathBuf, i32)> {
        let s = stock_info(siid, SHGSI_ICONLOCATION)?;
        // A copy first: SHSTOCKICONINFO is packed on 32-bit Windows (E0793), as above.
        let file = until_nul(&{ s.szPath });
        (!file.is_empty()).then(|| (PathBuf::from(file), s.iIcon))
    }

    /// A stock icon at the system's large size, when its location can't be read.
    pub fn stock_large_icon(siid: i32) -> Option<Pixels> {
        let s = stock_info(siid, SHGSI_ICON | SHGSI_LARGEICON)?;
        let icon = Icon(s.hIcon);
        (!icon.0.is_null()).then(|| hicon_pixels(icon.0)).flatten()
    }

    fn guid_u128(g: &GUID) -> u128 {
        ((g.data1 as u128) << 96)
            | ((g.data2 as u128) << 80)
            | ((g.data3 as u128) << 64)
            | u64::from_be_bytes(g.data4) as u128
    }

    /// Where Windows takes a device class's icon from: its IconPath entries, such as
    /// `%SystemRoot%\System32\setupapi.dll,-53` (Vista and later), unexpanded.
    pub fn device_class_icon_paths(class: u128) -> Vec<String> {
        let guid = GUID::from_u128(class);
        let mut buf = vec![0u16; 1024];
        let mut ty: DEVPROPTYPE = 0;
        let mut need = 0u32;
        for _ in 0..2 {
            // SAFETY: buf has the byte size given; the type and needed size are written only.
            let ok = unsafe {
                SetupDiGetClassPropertyW(
                    &guid,
                    &DEVPKEY_DeviceClass_IconPath,
                    &mut ty,
                    buf.as_mut_ptr().cast(),
                    (buf.len() * 2) as u32,
                    &mut need,
                    DICLASSPROP_INSTALLER,
                )
            };
            if ok != 0 {
                let n = (need as usize / 2).min(buf.len());
                return buf[..n]
                    .split(|&c| c == 0)
                    .filter(|s| !s.is_empty())
                    .map(String::from_utf16_lossy)
                    .collect();
            }
            if (need as usize) <= buf.len() * 2 {
                break;
            }
            buf = vec![0u16; need as usize / 2 + 1];
        }
        Vec::new()
    }

    /// A device class's icon from SetupAPI, at the system's large size, for a class without
    /// IconPath.
    pub fn device_class_icon(class: u128) -> Option<Pixels> {
        let guid = GUID::from_u128(class);
        let mut h: HICON = null_mut();
        // SAFETY: the mini icon's index isn't asked for; the icon is ours to destroy.
        let ok = unsafe { SetupDiLoadClassIcon(&guid, &mut h, null_mut()) };
        let icon = Icon(h);
        (ok != 0 && !icon.0.is_null())
            .then(|| hicon_pixels(icon.0))
            .flatten()
    }

    /// A device information set, destroyed when dropped.
    pub(super) struct DevList(pub(super) HDEVINFO);
    impl Drop for DevList {
        fn drop(&mut self) {
            // SAFETY: the set is ours and used no more.
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    pub(super) fn dev_list(set: HDEVINFO) -> Option<DevList> {
        (set != INVALID_HANDLE_VALUE as HDEVINFO && set != 0).then_some(DevList(set))
    }

    /// A device's own icon by its instance id (`USBSTOR\DISK&...`) at `px` x `px` (Vista and
    /// later), and its class, for the class's icon when it has none.
    pub fn device_icon(instance_id: &str, px: u32) -> (Option<Pixels>, Option<u128>) {
        // SAFETY: an empty set of no class, with no window.
        let Some(list) = dev_list(unsafe { SetupDiCreateDeviceInfoList(null(), null_mut()) })
        else {
            return (None, None);
        };
        let id = wide(OsStr::new(instance_id));
        let mut d = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: id is NUL-terminated; d's size is set.
        if unsafe { SetupDiOpenDeviceInfoW(list.0, id.as_ptr(), null_mut(), 0, &mut d) } == 0 {
            return (None, None);
        }
        // A copy first: SP_DEVINFO_DATA is packed on 32-bit Windows (E0793).
        let class = Some(guid_u128(&{ d.ClassGuid })).filter(|&c| c != 0);
        let px = px.clamp(1, MAX);
        let mut h: HICON = null_mut();
        // SAFETY: d is a member of the set; the icon is ours to destroy.
        let ok = unsafe { SetupDiLoadDeviceIcon(list.0, &d, px, px, 0, &mut h) };
        let icon = Icon(h);
        let pixels = (ok != 0 && !icon.0.is_null())
            .then(|| hicon_pixels(icon.0))
            .flatten();
        (pixels, class)
    }

    /// The instance ids of the devices of a class that are present now (System Info's lists).
    pub fn present_devices(class: u128) -> Vec<String> {
        let guid = GUID::from_u128(class);
        // SAFETY: the class's present devices, no enumerator, no window.
        let Some(list) =
            dev_list(unsafe { SetupDiGetClassDevsW(&guid, null(), null_mut(), DIGCF_PRESENT) })
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for i in 0.. {
            let mut d = SP_DEVINFO_DATA {
                cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                ..Default::default()
            };
            // SAFETY: d's size is set; the call fails past the last member.
            if unsafe { SetupDiEnumDeviceInfo(list.0, i, &mut d) } == 0 {
                break;
            }
            let mut buf = [0u16; 512];
            let mut need = 0u32;
            // SAFETY: buf's length in characters is given.
            let ok = unsafe {
                SetupDiGetDeviceInstanceIdW(
                    list.0,
                    &d,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut need,
                )
            };
            if ok != 0 {
                out.push(until_nul(&buf));
            }
        }
        out
    }

    /// A function of kernel32 that Windows 7 lacks, found at run time: None where it isn't there.
    /// Never imported, so the program starts on every Windows it supports.
    pub(super) fn late(name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
        let k = wide(OsStr::new("kernel32.dll"));
        // SAFETY: kernel32 is loaded in every process; the name is NUL-terminated.
        let m: HMODULE = unsafe { GetModuleHandleW(k.as_ptr()) };
        if m.is_null() {
            return None;
        }
        // SAFETY: as above.
        unsafe { GetProcAddress(m, name.as_ptr().cast()) }
    }

    type PackagesByFamily =
        unsafe extern "system" fn(PCWSTR, *mut u32, *mut PWSTR, *mut u32, PWSTR) -> u32;
    type PathByFullName = unsafe extern "system" fn(PCWSTR, *mut u32, PWSTR) -> u32;

    /// The install folder of a packaged (Store) app, by its family name (`Name_PublisherId`) or
    /// its full name, for this account: Windows 8 and later; None on Windows 7.
    pub fn package_folder(name: &str) -> Option<PathBuf> {
        let by_full = late(c"GetPackagePathByFullName")?;
        // SAFETY: GetPackagePathByFullName has this signature (appmodel.h).
        let by_full = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, PathByFullName>(by_full)
        };
        // A full name has five parts (name, version, architecture, resource, publisher).
        let full = if name.split('_').count() >= 5 {
            name.to_string()
        } else {
            first_package_of(name)?
        };
        let f = wide(OsStr::new(&full));
        let mut len = 0u32;
        // SAFETY: a first call for the length, a second with room for it.
        let r = unsafe { by_full(f.as_ptr(), &mut len, null_mut()) };
        if r != ERROR_INSUFFICIENT_BUFFER || len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let r = unsafe { by_full(f.as_ptr(), &mut len, buf.as_mut_ptr()) };
        (r == 0).then(|| PathBuf::from(until_nul(&buf)))
    }

    /// The full name of the first package of a family installed for this account.
    fn first_package_of(family: &str) -> Option<String> {
        let by_family = late(c"GetPackagesByPackageFamily")?;
        // SAFETY: GetPackagesByPackageFamily has this signature (appmodel.h).
        let by_family = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, PackagesByFamily>(by_family)
        };
        let f = wide(OsStr::new(family));
        let (mut count, mut len) = (0u32, 0u32);
        // SAFETY: a first call for the sizes, a second with room for them.
        let r = unsafe { by_family(f.as_ptr(), &mut count, null_mut(), &mut len, null_mut()) };
        if r != ERROR_INSUFFICIENT_BUFFER || count == 0 || len == 0 {
            return None;
        }
        let mut names: Vec<PWSTR> = vec![null_mut(); count as usize];
        let mut buf = vec![0u16; len as usize];
        let r = unsafe {
            by_family(
                f.as_ptr(),
                &mut count,
                names.as_mut_ptr(),
                &mut len,
                buf.as_mut_ptr(),
            )
        };
        if r != 0 || count == 0 {
            return None;
        }
        // Each name points into buf; the first one is at its start.
        Some(until_nul(&buf))
    }

    /// A string value (REG_SZ or REG_EXPAND_SZ, unexpanded) of `key` under `root`, opened in
    /// `view` (`KEY_WOW64_64KEY`, `KEY_WOW64_32KEY` or 0): the key is opened first, as Windows 7
    /// does it (RegGetValueW's own view flags are newer), then its value read.
    fn reg_text(root: HKEY, view: u32, key: &str, value: Option<&str>) -> Option<String> {
        let k = wide(OsStr::new(key));
        let mut h: HKEY = null_mut();
        // SAFETY: k is NUL-terminated; the key is closed by its guard.
        if unsafe { RegOpenKeyExW(root, k.as_ptr(), 0, KEY_QUERY_VALUE | view, &mut h) } != 0 {
            return None;
        }
        let key = Key(h);
        let v = value.map(|v| wide(OsStr::new(v)));
        let vp = v.as_ref().map_or(null(), |v| v.as_ptr());
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
        let mut buf = vec![0u16; 260];
        for _ in 0..3 {
            let mut len = (buf.len() * 2) as u32;
            // SAFETY: the key is open; v is NUL-terminated; buf is `len` bytes long.
            let r = unsafe {
                RegGetValueW(
                    key.0,
                    null(),
                    vp,
                    flags,
                    null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut len,
                )
            };
            match r {
                0 => {
                    let s = until_nul(&buf[..(len as usize / 2).min(buf.len())]);
                    let s = s.trim().to_string();
                    return (!s.is_empty()).then_some(s);
                }
                ERROR_MORE_DATA => buf = vec![0u16; len as usize / 2 + 1],
                _ => return None,
            }
        }
        None
    }

    /// The default value of a program's App Paths entry (`firefox.exe` gives its full path):
    /// this account's, then the machine's 64-bit and 32-bit views. Unexpanded.
    pub fn app_path(exe: &str) -> Option<String> {
        let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        [
            (HKEY_CURRENT_USER, 0),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        ]
        .into_iter()
        .find_map(|(root, view)| reg_text(root, view, &key, None))
    }

    /// The icon facts of one installed program's Uninstall entry.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct UninstallIcon {
        pub name: String,
        pub display_icon: Option<String>,
        pub install_location: Option<String>,
    }

    /// An open registry key, closed when dropped.
    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            // SAFETY: the key is ours and used no more.
            unsafe { RegCloseKey(self.0) };
        }
    }

    /// The installed programs' Uninstall entries (the machine's 64-bit and 32-bit views, then
    /// this account's), read only: their names and icon facts. Never through `Win32_Product`.
    pub fn uninstall_icons() -> Vec<UninstallIcon> {
        const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        let mut out = Vec::new();
        for (root, sam) in [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
            (HKEY_CURRENT_USER, 0),
        ] {
            let k = wide(OsStr::new(KEY));
            let mut h: HKEY = null_mut();
            // SAFETY: k is NUL-terminated; the key is closed by its guard.
            if unsafe { RegOpenKeyExW(root, k.as_ptr(), 0, KEY_READ | sam, &mut h) } != 0 {
                continue;
            }
            let key = Key(h);
            for i in 0.. {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                // SAFETY: name holds `len` characters; nothing else is asked for.
                let r = unsafe {
                    RegEnumKeyExW(
                        key.0,
                        i,
                        name.as_mut_ptr(),
                        &mut len,
                        null(),
                        null_mut(),
                        null_mut(),
                        null_mut(),
                    )
                };
                if r != 0 {
                    break;
                }
                let sub = String::from_utf16_lossy(&name[..len as usize]);
                let Some(display) = reg_text(key.0, sam, &sub, Some("DisplayName")) else {
                    continue;
                };
                out.push(UninstallIcon {
                    name: display,
                    display_icon: reg_text(key.0, sam, &sub, Some("DisplayIcon")),
                    install_location: reg_text(key.0, sam, &sub, Some("InstallLocation")),
                });
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection};
        use windows_sys::Win32::UI::Shell::{
            SIID_APPLICATION, SIID_DOCNOASSOC, SIID_DRIVECD, SIID_DRIVEFIXED, SIID_DRIVENET,
            SIID_DRIVERAM, SIID_DRIVEREMOVE, SIID_IMAGEFILES, SIID_KEY, SIID_MYNETWORK,
            SIID_PRINTER, SIID_RECYCLER, SIID_RECYCLERFULL, SIID_SETTINGS, SIID_SHIELD, SIID_USERS,
            SIID_WARNING, SIID_WORLD,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::CreateIconIndirect;

        /// A 4 x 2 icon's 1-bit rows from strings of '1' and '0'.
        fn rows(lines: &[&str]) -> Vec<u8> {
            let stride = mask_stride(lines[0].len() as u32);
            let mut out = vec![0u8; stride * lines.len()];
            for (y, l) in lines.iter().enumerate() {
                for (x, c) in l.chars().enumerate() {
                    if c == '1' {
                        out[y * stride + x / 8] |= 0x80 >> (x % 8);
                    }
                }
            }
            out
        }

        #[test]
        fn a_colour_icon_with_alpha_keeps_it_straight() {
            // BGRA: a half-transparent red, an opaque green; the mask says the opposite and is
            // ignored, as Windows does when the colour has alpha.
            let color = [0, 0, 255, 128, 0, 255, 0, 255];
            let p = icon_pixels(2, 1, Some(&color), Some(&rows(&["01"])), None);
            assert_eq!(p.rgba, vec![255, 0, 0, 128, 0, 255, 0, 255]);
        }

        #[test]
        fn a_colour_icon_without_alpha_takes_the_mask() {
            let color = [10, 20, 30, 0, 40, 50, 60, 0];
            let p = icon_pixels(2, 1, Some(&color), Some(&rows(&["10"])), None);
            assert_eq!(p.rgba, vec![30, 20, 10, 0, 60, 50, 40, 255]);
            // No mask at all: opaque.
            let p = icon_pixels(2, 1, Some(&color), None, None);
            assert_eq!(p.rgba[3], 255);
        }

        #[test]
        fn a_two_colour_icon_reads_both_masks() {
            // AND/XOR: 0/0 black, 0/1 white, 1/0 transparent, 1/1 (inverting) black.
            let and = rows(&["0011"]);
            let xor = rows(&["0101"]);
            let p = icon_pixels(4, 1, None, Some(&and), Some(&xor));
            let px: Vec<&[u8]> = p.rgba.chunks(4).collect();
            assert_eq!(
                px,
                [
                    [0, 0, 0, 255],
                    [255, 255, 255, 255],
                    [0, 0, 0, 0],
                    [0, 0, 0, 255]
                ]
            );
        }

        #[test]
        fn a_premultiplied_bitmap_is_made_straight() {
            // BGRA, premultiplied: half-transparent white is (128,128,128,128).
            let p = bitmap_pixels(2, 1, &[128, 128, 128, 128, 0, 0, 0, 0]);
            assert_eq!(p.rgba, vec![255, 255, 255, 128, 0, 0, 0, 0]);
            // A pixel brighter than its alpha: straight already, kept.
            let p = bitmap_pixels(1, 1, &[200, 100, 50, 60]);
            assert_eq!(p.rgba, vec![50, 100, 200, 60]);
            // No alpha anywhere: opaque.
            let p = bitmap_pixels(1, 1, &[1, 2, 3, 0]);
            assert_eq!(p.rgba, vec![3, 2, 1, 255]);
        }

        /// A real HICON made from our own bitmaps, read back through GetIconInfo and GetDIBits.
        #[test]
        fn a_synthetic_icon_with_alpha_reads_back_exactly() {
            const W: u32 = 8;
            let bi = BITMAPINFO {
                bmiHeader: header(W, W, 32),
                bmiColors: [RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            let mut bits: *mut c_void = null_mut();
            // SAFETY: a 32-bit top-down DIB section of W x W; its bits are written within size.
            let color = Gdi(unsafe {
                CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0)
            });
            assert!(!color.0.is_null() && !bits.is_null());
            let px =
                unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), (W * W * 4) as usize) };
            for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                // Left half opaque blue, right half a quarter-opaque red (straight alpha).
                let a = if i as u32 % W < W / 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 64]
                };
                p.copy_from_slice(&a);
            }
            let zeros = vec![0u8; mask_stride(W) * W as usize];
            // SAFETY: a 1-bit W x W bitmap from rows padded to 2 bytes (CreateBitmap's padding).
            let mask =
                Gdi(unsafe { CreateBitmap(W as i32, W as i32, 1, 1, zeros.as_ptr().cast()) });
            let ii = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask.0,
                hbmColor: color.0,
            };
            // SAFETY: both bitmaps are valid; the icon copies them and is destroyed by its guard.
            let icon = Icon(unsafe { CreateIconIndirect(&ii) });
            assert!(!icon.0.is_null());
            let p = hicon_pixels(icon.0).unwrap();
            assert_eq!((p.w, p.h), (W, W));
            assert_eq!(&p.rgba[..4], &[0, 0, 255, 255]);
            assert_eq!(
                &p.rgba[(W as usize - 1) * 4..W as usize * 4],
                &[255, 0, 0, 64]
            );
        }

        #[test]
        fn a_synthetic_mask_only_icon_reads_back_exactly() {
            const W: u32 = 16;
            // AND over XOR, each W x W; CreateBitmap rows are padded to 2 bytes (16 px: none).
            let mut bits = vec![0u8; 2 * 2 * W as usize];
            for y in 0..W as usize {
                // AND: the right half transparent. XOR: the top half white.
                bits[y * 2 + 1] = 0xFF;
                if y < W as usize / 2 {
                    bits[(W as usize + y) * 2] = 0xFF;
                }
            }
            // SAFETY: a 1-bit W x 2W bitmap from those rows.
            let mask =
                Gdi(unsafe { CreateBitmap(W as i32, 2 * W as i32, 1, 1, bits.as_ptr().cast()) });
            let ii = ICONINFO {
                fIcon: 1,
                xHotspot: 0,
                yHotspot: 0,
                hbmMask: mask.0,
                hbmColor: null_mut(),
            };
            // SAFETY: as above.
            let icon = Icon(unsafe { CreateIconIndirect(&ii) });
            assert!(!icon.0.is_null());
            let p = hicon_pixels(icon.0).unwrap();
            assert_eq!((p.w, p.h), (W, W));
            let at = |x: u32, y: u32| &p.rgba[((y * W + x) * 4) as usize..][..4];
            assert_eq!(at(0, 0), &[255, 255, 255, 255], "top left: white");
            assert_eq!(at(0, W - 1), &[0, 0, 0, 255], "bottom left: black");
            assert_eq!(at(W - 1, W - 1)[3], 0, "right half: transparent");
        }

        /// A fifth of the square or more is drawn, and what is drawn is mostly opaque (a glass
        /// Recycle Bin is partly see-through, so "opaque" is at least half): not an empty or
        /// all-transparent read, nor colour with its alpha lost.
        fn looks_like_an_icon(p: &Pixels, px: u32) {
            assert_eq!(p.rgba.len(), (p.w * p.h * 4) as usize);
            assert!(p.w >= px * 3 / 4 && p.w <= px, "{} for {px}", p.w);
            let ink = p.rgba.chunks(4).filter(|c| c[3] > 0).count();
            let solid = p.rgba.chunks(4).filter(|c| c[3] >= 128).count();
            let all = (p.w * p.h) as usize;
            assert!(ink * 5 >= all, "{ink} of {all} drawn");
            assert!(ink < all, "no transparent pixel: the alpha was lost");
            assert!(solid * 10 >= ink * 6, "{solid} of {ink} solid");
        }

        fn notepad() -> PathBuf {
            let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
            PathBuf::from(root).join("notepad.exe")
        }

        #[test]
        fn notepads_icon_comes_out_at_32_and_64_px() {
            for px in [32, 64] {
                let p = from_file(&notepad(), 0, px).expect("notepad.exe has an icon");
                assert_eq!((p.w, p.h), (px, px));
                looks_like_an_icon(&p, px);
            }
        }

        #[test]
        fn the_shell_gives_notepads_icon_at_the_size_asked() {
            for px in [32, 64] {
                let p = shell_image(&notepad(), px).expect("the shell has notepad's icon");
                looks_like_an_icon(&p, px);
            }
            looks_like_an_icon(&shell_large_icon(&notepad()).unwrap(), 32);
        }

        #[test]
        fn a_folders_icon_is_found_where_the_shell_keeps_it() {
            // A program's icon is its own (the shell names no file for it, only gives the image);
            // a folder's is in a system library the shell names, readable at any size.
            let tmp = tempfile::tempdir().unwrap();
            let (file, index) = shell_icon_location(tmp.path()).expect("a folder's icon location");
            let p = from_file(&file, index, 48).expect("the folder icon");
            looks_like_an_icon(&p, 48);
            looks_like_an_icon(&shell_image(tmp.path(), 48).unwrap(), 48);
            // A text file: the shell's image of its type.
            let doc = tmp.path().join("notes.txt");
            std::fs::write(&doc, "x").unwrap();
            looks_like_an_icon(&shell_image(&doc, 48).unwrap(), 48);
        }

        /// A guard on the stack starts COM and its drop ends it; the shell's calls under it only
        /// count up and down, and nothing is left behind when the thread's guard goes (no
        /// thread-local keeps the apartment to its end).
        #[test]
        fn com_lives_as_long_as_the_guard_on_the_stack() {
            std::thread::spawn(|| {
                let outer = Com::init();
                assert!(outer.started(), "a new thread has no apartment yet");
                looks_like_an_icon(&shell_image(&notepad(), 32).unwrap(), 32);
                let inner = Com::init();
                assert!(!inner.started(), "the outer guard's apartment is used");
                drop(inner);
                drop(outer);
                // Nothing left: the next guard starts the apartment anew.
                let again = Com::init();
                assert!(again.started(), "a call left COM started on the thread");
                drop(again);
                // A shell call without a guard of the caller's leaves nothing either.
                looks_like_an_icon(&shell_image(&notepad(), 32).unwrap(), 32);
                assert!(Com::init().started());
            })
            .join()
            .unwrap();
        }

        #[test]
        fn the_recycle_bins_stock_icon_comes_out_at_32_and_64_px() {
            let (file, index) = stock_location(SIID_RECYCLER).expect("a stock icon's location");
            for px in [32, 64] {
                let p = from_file(&file, index, px).expect("the Recycle Bin's icon");
                assert_eq!((p.w, p.h), (px, px));
                looks_like_an_icon(&p, px);
            }
            looks_like_an_icon(&stock_large_icon(SIID_RECYCLER).unwrap(), 32);
        }

        /// The shell's first icons in a process, asked for on eight threads at once: each thread
        /// gets its icon (#154). In a process of its own (this test started again), since only
        /// the first request of a process makes the shell's lists.
        #[test]
        fn the_first_icons_asked_for_at_once_all_come() {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            const CHILD: &str = "MCL_TEST_FIRST_ICONS";
            const ME: &str = "win32::icon::tests::the_first_icons_asked_for_at_once_all_come";
            if std::env::var_os(CHILD).is_none() {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([ME, "--exact", "--nocapture"])
                    .env(CHILD, "1")
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&out.stdout);
                assert!(
                    out.status.success() && said.contains("8 of 8 icons"),
                    "{said}{}",
                    String::from_utf8_lossy(&out.stderr)
                );
                return;
            }
            let together = std::sync::Barrier::new(8);
            let got: Vec<(usize, bool)> = std::thread::scope(|s| {
                let asked: Vec<_> = (0..8)
                    .map(|i| {
                        let together = &together;
                        s.spawn(move || {
                            together.wait();
                            let icon = match i % 2 {
                                0 => stock_large_icon(SIID_RECYCLER),
                                _ => shell_large_icon(&notepad()),
                            };
                            (i, icon.is_some())
                        })
                    })
                    .collect();
                asked.into_iter().map(|t| t.join().unwrap()).collect()
            });
            let came = got.iter().filter(|(_, ok)| *ok).count();
            println!("{came} of 8 icons: {got:?} (even: the Recycle Bin's, odd: notepad's)");
            assert_eq!(came, 8);
        }

        /// A stock icon asked for on a thread that never started COM, while other threads start and
        /// end multi-threaded COM: such a thread borrows theirs, and without COM of its own
        /// (`stock_info`) the call crashes when it ends. In a process of its own, for the crash.
        #[test]
        fn a_stock_icon_holds_com_of_its_own() {
            use std::os::windows::process::CommandExt;
            use std::sync::atomic::{AtomicBool, Ordering};
            use windows_sys::Win32::System::Com::COINIT_MULTITHREADED;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            const CHILD: &str = "MCL_TEST_STOCK_COM";
            const ME: &str = "win32::icon::tests::a_stock_icon_holds_com_of_its_own";
            if std::env::var_os(CHILD).is_none() {
                let out = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([ME, "--exact", "--nocapture"])
                    .env(CHILD, "1")
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&out.stdout);
                assert!(
                    out.status.success() && said.contains("every icon came"),
                    "{}: {said}{}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                );
                return;
            }
            let done = AtomicBool::new(false);
            std::thread::scope(|s| {
                for _ in 0..2 {
                    s.spawn(|| {
                        while !done.load(Ordering::Relaxed) {
                            // SAFETY: no reserved pointer; ended on the same thread when counted.
                            unsafe {
                                if CoInitializeEx(null(), COINIT_MULTITHREADED as u32) >= 0 {
                                    std::thread::yield_now();
                                    CoUninitialize();
                                }
                            }
                        }
                    });
                }
                let missing = s
                    .spawn(|| {
                        (0..500)
                            .filter(|_| stock_large_icon(SIID_RECYCLER).is_none())
                            .count()
                    })
                    .join();
                done.store(true, Ordering::Relaxed);
                assert_eq!(missing.unwrap(), 0, "icons missing");
            });
            println!("every icon came");
        }

        #[test]
        fn the_stock_numbers_appicons_uses_are_windows_own() {
            use crate::appicons::Stock;
            assert_eq!(Stock::RecycleBin.siid(), SIID_RECYCLER);
            assert_eq!(Stock::RecycleBinFull.siid(), SIID_RECYCLERFULL);
            assert_eq!(Stock::Folder.siid(), SIID_FOLDER);
            assert_eq!(Stock::DriveFixed.siid(), SIID_DRIVEFIXED);
            assert_eq!(Stock::Printer.siid(), SIID_PRINTER);
            assert_eq!(Stock::Document.siid(), SIID_DOCNOASSOC);
            assert_eq!(Stock::ImageFiles.siid(), SIID_IMAGEFILES);
            assert_eq!(Stock::Key.siid(), SIID_KEY);
            assert_eq!(Stock::World.siid(), SIID_WORLD);
            assert_eq!(Stock::Shield.siid(), SIID_SHIELD);
            assert_eq!(Stock::Network.siid(), SIID_MYNETWORK);
            assert_eq!(Stock::Application.siid(), SIID_APPLICATION);
            assert_eq!(Stock::DriveRemovable.siid(), SIID_DRIVEREMOVE);
            assert_eq!(Stock::DriveCd.siid(), SIID_DRIVECD);
            assert_eq!(Stock::DriveNet.siid(), SIID_DRIVENET);
            assert_eq!(Stock::DriveRam.siid(), SIID_DRIVERAM);
            assert_eq!(Stock::Warning.siid(), SIID_WARNING);
            assert_eq!(Stock::Users.siid(), SIID_USERS);
            assert_eq!(Stock::Settings.siid(), SIID_SETTINGS);
        }

        #[test]
        fn a_missing_file_gives_no_icon_and_no_crash() {
            let none = Path::new(r"C:\no such folder\no such file.exe");
            assert!(from_file(none, 0, 32).is_none());
            assert!(from_file(&notepad(), 9999, 32).is_none());
            assert!(device_icon(r"NO\SUCH\DEVICE", 32).0.is_none());
            assert!(package_folder("No.Such.Package_0000000000000").is_none());
        }

        #[test]
        fn the_disk_drive_class_has_an_icon() {
            const DISK_DRIVES: u128 = 0x4d36e967_e325_11ce_bfc1_08002be10318;
            let paths = device_class_icon_paths(DISK_DRIVES);
            let class = device_class_icon(DISK_DRIVES);
            assert!(
                !paths.is_empty() || class.is_some(),
                "no icon for the disk drives"
            );
            if let Some(p) = class {
                looks_like_an_icon(&p, 32);
            }
        }

        #[test]
        fn the_system_drive_is_local_and_a_non_letter_is_not() {
            let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            let letter = root.chars().next().unwrap();
            assert!(is_local_drive(letter));
            assert!(is_local_drive(letter.to_ascii_lowercase()));
            assert!(!is_local_drive('1'));
            assert!(!is_local_drive('\\'));
        }

        #[test]
        fn app_paths_and_uninstall_entries_are_read() {
            // PowerShell's App Paths entry is part of Windows itself (7 and later).
            let a = app_path("PowerShell.exe").expect("PowerShell's App Paths entry");
            assert!(a.to_ascii_lowercase().contains("powershell.exe"), "{a}");
            // Reading the entries never fails, whatever is installed (CI has a few).
            let _ = uninstall_icons();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A test's own folder in the temporary folder, removed with all it holds when the test ends,
    /// passed or failed (#85). Its own rule gives this account full control, so what is made
    /// directly in it can be removed whatever its own rule says (removing what a folder holds is
    /// that folder's right to give), on any disk with access rules; the temporary folder's own
    /// rule doesn't matter (on another disk it often lets the account change what it holds, not
    /// remove it). See [`clear`] for how it is emptied. Anything left behind fails the test: no
    /// test leaves a folder only an administrator can remove.
    pub(super) struct Scratch(std::path::PathBuf);

    impl Scratch {
        pub(super) fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let sid = user_sid().unwrap_or_default();
            if let Err(e) = clear(&self.0, &sid) {
                let left = format!(
                    "the test left {} behind ({e}): only an administrator may be able to remove it",
                    self.0.display()
                );
                if std::thread::panicking() {
                    eprintln!("{left}");
                } else {
                    panic!("{left}");
                }
            }
        }
    }

    /// Full control for this account (`sid`), the Administrators and the system, passed on to what
    /// the folder holds, nothing inherited: a [`Scratch`] folder's rule.
    fn full_control(sid: &str) -> String {
        format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
    }

    /// A [`Scratch`] folder, new. On a disk without access rules (FAT, exFAT) these tests can't
    /// run (they check access rules and make junctions): the test fails, saying so.
    pub(super) fn scratch() -> Scratch {
        let dir = tempfile::Builder::new()
            .prefix("mcl-win32-")
            .tempdir()
            .unwrap()
            .keep();
        let scratch = Scratch(dir);
        let sid = user_sid().expect("this account's SID");
        if let Err(e) = set_rule(scratch.path(), &full_control(&sid)) {
            panic!(
                "these tests need the temporary folder on a disk with access rules (NTFS): {} \
                 takes no rule ({e})",
                scratch.path().display()
            );
        }
        scratch
    }

    /// `path` and all it holds removed: a link (a junction, a symbolic link) as a link, never
    /// entered; a folder first given back to this account (`sid`: [`full_control`]) where its
    /// rule lets the account rewrite it (its owner may, unless the rule cuts the owner's rights),
    /// then emptied, then removed.
    fn clear(path: &std::path::Path, sid: &str) -> std::io::Result<()> {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        let meta = std::fs::symlink_metadata(path)?;
        let folder = meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !folder {
            if folder {
                return std::fs::remove_dir(path);
            }
            // Windows 7 refuses to delete a read-only file (Windows 10 and later remove it
            // anyway): its read-only mark goes first. Never through a link (that would change
            // its target).
            let link = meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            let mut perms = meta.permissions();
            if perms.readonly() && !link {
                // On Windows this clears the read-only attribute alone (no Unix mode bits).
                #[allow(clippy::permissions_set_readonly_false)]
                perms.set_readonly(false);
                std::fs::set_permissions(path, perms)?;
            }
            return std::fs::remove_file(path);
        }
        // Where it can't be rewritten (an elevated copy's rule cuts its owner's rights), the
        // folder above lets it be removed once empty.
        let _ = set_rule(path, &full_control(sid));
        for entry in std::fs::read_dir(path)? {
            clear(&entry?.path(), sid)?;
        }
        std::fs::remove_dir(path)
    }

    /// The scratch folder goes when its test fails too, with what only an administrator could
    /// change in it (#85): a folder for the Administrators and the system only, one with an
    /// elevated copy's rule (its owner's rights cut), a closed folder with a folder of the
    /// account's in it, and a junction to a folder outside it, which is left as it is.
    #[test]
    fn a_scratch_folder_goes_even_when_its_test_fails() {
        let outside = scratch();
        let kept = outside.path().join("kept");
        std::fs::create_dir(&kept).unwrap();
        let mut made = None;
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let tmp = scratch();
            made = Some(tmp.path().to_owned());
            make_dirs_ruled(
                &tmp.path().join("admins"),
                "D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)",
            )
            .unwrap();
            make_private_dir_as(&tmp.path().join("elevated"), true).unwrap();
            let closed = tmp.path().join("closed");
            std::fs::create_dir_all(closed.join("inside")).unwrap();
            let sid = user_sid().unwrap();
            set_rule(
                &closed,
                &format!("D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;;0x1200a9;;;{sid})"),
            )
            .unwrap();
            junction(&tmp.path().join("link"), &kept);
            panic!("the test fails here");
        }));
        assert!(failed.is_err());
        let made = made.expect("the scratch folder was made");
        assert!(!made.exists(), "{} left behind", made.display());
        assert!(kept.is_dir(), "a junction's target is left as it is");
    }

    /// The desktop's shell is found the way the crash report opens its link and folder, and
    /// nothing is opened. Needs a signed-in desktop with Explorer (none on a build server).
    #[test]
    #[ignore = "needs a signed-in desktop with Explorer as its shell"]
    fn the_desktop_shell_is_found() {
        let found = std::thread::spawn(|| with_com(|| desktop_shell().map(drop)))
            .join()
            .unwrap();
        assert!(found.is_ok(), "{found:?}");
    }

    /// A COM call that fails inside [`with_com`] comes back as plain data, used after COM has
    /// ended on the thread (#108): no COM object is released past `CoUninitialize`. The class
    /// asked for is registered nowhere, so nothing is created.
    #[test]
    fn a_failed_com_call_is_plain_data_after_its_scope() {
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
        use windows::core::{GUID, IUnknown};
        const NOT_REGISTERED: GUID = GUID::from_u128(0x6d5a_1c3e_0b7f_4e21_9a44_7d10_8e6c_2f35);
        let failed = std::thread::spawn(|| {
            let got = with_com(|| {
                // SAFETY: a COM call with its documented arguments; it fails, as the class
                // isn't registered.
                unsafe {
                    CoCreateInstance::<_, IUnknown>(&NOT_REGISTERED, None, CLSCTX_INPROC_SERVER)
                }
                .map(drop)
            });
            // COM has ended on this thread: the error is read and dropped here. Its type is
            // named: `windows::core::Error`, which can hold a COM object, doesn't compile here.
            let e: std::io::Error = got.expect_err("an unregistered class");
            let text = e.to_string();
            drop(e);
            text
        })
        .join()
        .expect("the thread didn't crash");
        // REGDB_E_CLASSNOTREG, with Windows' text for it.
        assert!(failed.ends_with("(0x80040154)"), "{failed}");
        assert!(failed.len() > "(0x80040154)".len(), "no text: {failed}");
    }

    /// The same for an error that carries an error object, as the desktop's shell's did when the
    /// app crashed (#108): its words come out of the scope, the object doesn't. Not in the
    /// Windows 7 build, whose errors never carry one (`windows_slim_errors`, .cargo/config.toml).
    #[cfg(not(target_vendor = "win7"))]
    #[test]
    fn a_com_error_leaves_its_error_object_in_its_scope() {
        use windows::Win32::Foundation::E_FAIL;
        use windows::Win32::System::Com::{IErrorInfo, SetErrorInfo};
        use windows::Win32::System::Ole::CreateErrorInfo;
        use windows::core::{Error, Interface, w};
        let failed = std::thread::spawn(|| {
            let mut carried = false;
            let got = with_com(|| {
                // What a COM object does before it returns a failure. Not `Error::new`: it calls
                // WinRT, which this program imports nothing of.
                // SAFETY: COM calls with their documented arguments, on this thread's own error.
                unsafe {
                    let info = CreateErrorInfo()?;
                    info.SetDescription(w!("mcl test: refused"))?;
                    SetErrorInfo(0, &info.cast::<IErrorInfo>()?)?;
                }
                let e = Error::from(E_FAIL);
                carried = !e.as_ptr().is_null();
                Err::<(), _>(e)
            });
            // COM has ended on this thread. The type named: see the test above.
            let e: std::io::Error = got.expect_err("the failure made above");
            (carried, e.to_string())
        })
        .join()
        .expect("the thread didn't crash");
        let want = (true, "mcl test: refused (0x80004005)".to_owned());
        assert_eq!(failed, want, "(it carried an object, its text)");
    }

    /// Windows' own version key: there on every Windows, read for its presence only.
    #[test]
    fn the_live_registry_sees_keys_and_values_without_changing_them() {
        use mcl_cleaners::{RegKey, RegistryView};
        let cur = RegKey::parse(r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion").unwrap();
        let reg = LiveRegistry;
        assert!(reg.key_exists(&cur));
        assert!(reg.value_exists(&cur, "CurrentBuildNumber"));
        assert!(!reg.value_exists(&cur, "No Such Value Of Mister Cleaner"));
        let missing = RegKey::parse(r"HKLM\SOFTWARE\No Such Key Of Mister Cleaner").unwrap();
        assert!(!reg.key_exists(&missing));
        assert!(!reg.value_exists(&missing, "x"));
        use mcl_cleaners::ValueText;
        let text = reg.value_text(&cur, "CurrentBuildNumber");
        let digits = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_digit());
        assert!(matches!(&text, ValueText::Text(t) if digits(t)), "{text:?}");
        // A number, and a value that isn't there.
        for none in [
            "CurrentMajorVersionNumber",
            "No Such Value Of Mister Cleaner",
        ] {
            assert_eq!(reg.value_text(&cur, none), ValueText::NoText, "{none}");
        }
    }

    /// A file's other names are known by the file's identity, the same from each of them; one that
    /// isn't there is unknown, never taken for a file with one name.
    #[test]
    fn a_file_s_hard_links_have_one_identity() {
        use mcl_cleaners::{HardLinks, Links};
        let tmp = tempfile::tempdir().unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|n| tmp.path().join(n));
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&c, b"x").unwrap();
        assert_eq!(FileNames.of(&a), Links::One);
        std::fs::hard_link(&a, &b).unwrap();
        let first = FileNames.of(&a);
        assert!(matches!(first, Links::Several { .. }), "{first:?}");
        assert_eq!(FileNames.of(&b), first);
        assert_eq!(FileNames.of(&c), Links::One);
        assert_eq!(FileNames.of(&tmp.path().join("none")), Links::Unknown);
    }

    /// Analyze with the app's own reader: a file linked to one in Mister Cleaner's folder is left
    /// out, a file with two names of its own isn't.
    #[test]
    fn analyze_leaves_out_a_hard_link_to_an_own_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        for d in ["Own", "App"] {
            std::fs::create_dir(root.join(d)).unwrap();
        }
        std::fs::write(root.join(r"Own\settings.json"), b"{}").unwrap();
        std::fs::write(root.join(r"App\a.log"), b"x").unwrap();
        std::fs::hard_link(root.join(r"Own\settings.json"), root.join(r"App\ours.log")).unwrap();
        std::fs::hard_link(root.join(r"App\a.log"), root.join(r"App\b.log")).unwrap();
        let ini = "[A *]\nLangSecRef=3021\nFileKey1=%AppData%\\App|*.log\n";
        let items = mcl_cleaners::winapp2::parse("t.ini", ini).items;
        let env = mcl_cleaners::Env::new().with("AppData", root.display().to_string());
        let own = mcl_cleaners::OwnFolders::new(
            &root.join("Own"),
            None,
            [],
            std::sync::Arc::new(FileNames),
        )
        .unwrap();
        let options = mcl_cleaners::Options::default();
        let nothing = mcl_cleaners::NoRegistry;
        let found = mcl_cleaners::analyze(&[&items[0]], &env, &nothing, &own, &options).unwrap();
        assert_eq!(found.files(), 2, "{:?}", found.items[0].targets);
        assert_eq!(found.items[0].skipped.protected, 1);
    }

    #[test]
    fn windows_numbers_are_those_of_windows_7_or_later() {
        let (major, minor) = windows_numbers().unwrap();
        assert!((major, minor) >= (6, 1), "{major}.{minor}");
    }

    /// The folders MCL makes have their own rule: protected (nothing inherited), full control for
    /// the Administrators and the system, and for this account in a copy that isn't elevated; a
    /// file made inside gets the same. A folder that was there already keeps its own.
    #[test]
    fn the_folders_mcl_makes_have_their_own_access_rule() {
        let tmp = scratch();
        let top = tmp.path().join("MisterCleaner");
        let dir = top.join("logs");
        make_private_dir(&dir).unwrap();
        // The rule for how this test runs (CI runs elevated, a developer's run doesn't), as
        // Windows writes it (an account with an alias, such as the built-in Administrator CI
        // runs as, shows by it).
        let elevated = is_elevated().unwrap();
        let wanted = canonical_rule(&private_rule(&user_sid().unwrap(), elevated)).unwrap();
        let entries = rule_entries(&wanted);
        let n = entries.len();
        assert_eq!(n, if elevated { 4 } else { 3 }, "{wanted}");
        assert!(
            entries[n - 2].ends_with(";;;BA)") && entries[n - 1].ends_with(";;;SY)"),
            "{wanted}"
        );
        assert!(
            entries.iter().all(|e| e.starts_with("(A;OICI;")),
            "{wanted}"
        );
        for made in [&top, &dir] {
            let rule = folder_rule(made).unwrap();
            assert!(rule.starts_with("D:P"), "protected: {rule}");
            assert_eq!(rule_entries(&rule), entries, "only these: {rule}");
        }
        // A file inside: the same accounts, inherited.
        let file = dir.join("mcl.log");
        std::fs::write(&file, b"x").unwrap();
        let rule = folder_rule(&file).unwrap();
        let inherited: Vec<String> = entries
            .iter()
            .map(|e| e.replace("(A;OICI;", "(A;ID;"))
            .collect();
        assert_eq!(rule_entries(&rule), inherited, "{rule}");
        // Already there: left alone (a folder made plainly keeps what it inherits).
        let there = tmp.path().join("there");
        std::fs::create_dir(&there).unwrap();
        let before = folder_rule(&there).unwrap();
        make_private_dir(&there).unwrap();
        assert_eq!(folder_rule(&there).unwrap(), before);
        assert!(!before.starts_with("D:P"), "{before}");
    }

    /// The rule of an elevated copy's folders: the account's unelevated programs (a token without
    /// the Administrators, as Windows gives them) read in them but can't add, change or remove
    /// anything, nor rewrite the rule. The same programs can write in a folder with the rule of a
    /// copy that isn't elevated (the test's own check).
    #[test]
    fn folders_of_an_elevated_copy_are_read_only_to_the_users_other_programs() {
        let tmp = scratch();
        let theirs = tmp.path().join("not elevated");
        make_private_dir_as(&theirs, false).unwrap();
        let mine = tmp.path().join("elevated");
        make_private_dir_as(&mine, true).unwrap();
        // For the Administrators and the system only: shows the check runs without them (CI
        // runs elevated).
        let admins = tmp.path().join("admins");
        make_dirs_ruled(&admins, "D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)").unwrap();
        let rule = folder_rule(&mine).unwrap();
        assert!(rule.starts_with("D:P"), "{rule}");
        assert!(rule.contains(";;;OW)"), "the owner's rights cut: {rule}");
        as_unelevated(|| {
            std::fs::write(theirs.join("x"), b"x").expect("the check's own folder takes a file");
            std::fs::read_dir(&mine).expect("read");
            let denied = |r: std::io::Result<()>, what: &str| {
                let e = r.expect_err(what);
                assert_eq!(
                    e.kind(),
                    std::io::ErrorKind::PermissionDenied,
                    "{what}: {e}"
                );
            };
            denied(
                std::fs::write(admins.join("x"), b"x"),
                "not an administrator",
            );
            denied(std::fs::write(mine.join("ipc.json"), b"{}"), "a file");
            denied(std::fs::create_dir(mine.join("sub")), "a folder");
            denied(set_open_rule(&mine), "the rule rewritten");
        });
        assert_eq!(folder_rule(&mine).unwrap(), rule);
        assert_eq!(std::fs::read_dir(&mine).unwrap().count(), 0);
    }

    /// A link is passed only when an administrator made it and keeps it. A junction the account
    /// makes in a folder of its own (the test's, which gives the account full control on any disk)
    /// is refused where the account has unelevated programs (a run that isn't elevated, or a split
    /// token): they own what they make by the account's SID, and the folder lets them move it
    /// away and put another in its place. Where it has none (CI's runner, the built-in
    /// Administrator: every program it runs is an administrator's), the same junction is an
    /// administrator's, judged for programs that aren't administrators', to which this folder
    /// gives nothing: passed (#83, the review of #96). One such a program made is refused either
    /// way. Windows' own `All Users` link, in the folder of accounts' folders, is the system's and
    /// kept from them: passed.
    #[test]
    fn links_an_administrator_keeps() {
        let tmp = scratch();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        junction(&link, &target);
        let owner = link_owner(&link).expect("the link's own owner");
        if is_elevated() == Some(false) {
            assert_eq!(owner, user_sid().unwrap());
        }
        assert_eq!(
            link_kept_by_admin(&link),
            admin_without_split_token(),
            "owner {owner}"
        );
        // The same whoever owns what an elevated account makes, itself or the Administrators:
        // that depends on what started the program (#104).
        if is_elevated() == Some(true) {
            for given in [user_sid().unwrap(), "S-1-5-32-544".to_owned()] {
                set_owner_restoring(&link, &given).unwrap();
                assert_eq!(link_owner(&link).as_ref(), Some(&given));
                assert_eq!(
                    link_kept_by_admin(&link),
                    admin_without_split_token(),
                    "owner {given}"
                );
            }
        } else {
            let _ = std::io::Write::write_all(
                &mut std::io::stderr(),
                b"NOT CHECKED, not elevated: a link under both owners\n",
            );
            assert!(std::env::var_os("CI").is_none(), "not checked in CI");
        }
        let theirs = tmp.path().join("theirs");
        their_junction(&theirs, &target);
        assert!(!link_kept_by_admin(&theirs), "{:?}", link_owner(&theirs));
        // Why, for the account's unelevated programs: they may remove what the folder holds.
        let folder = open_entry(tmp.path(), SHARE_ALL).unwrap();
        let rights = user_programs_rights(&folder).unwrap();
        assert_ne!(
            rights & windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD,
            0
        );
        // The link, not where it points: the target is a plain folder of this account's.
        assert_eq!(link_owner(&target), Some(owner));
        // Windows' own: `All Users` in the folder of accounts' folders, to ProgramData.
        let windows = std::path::PathBuf::from(std::env::var("SystemDrive").unwrap() + "\\")
            .join("Users")
            .join("All Users");
        assert!(link_kept_by_admin(&windows), "{:?}", link_owner(&windows));
    }

    /// A junction at `link` to `target`, made as `mklink /J` does; `cmd` opens no window of its
    /// own (`CREATE_NO_WINDOW`), so a test never shows one.
    pub(crate) fn junction(link: &std::path::Path, target: &std::path::Path) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let made = std::process::Command::new("cmd")
            .creation_flags(CREATE_NO_WINDOW)
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(made);
    }

    /// A junction at `link` to `target` as the account's unelevated programs make one: theirs.
    /// Where the account has none (every program it runs is an administrator's, as on CI's runner,
    /// the built-in Administrator), what it makes is an administrator's: theirs is then made as a
    /// program that isn't an administrator's makes one, owned by the Users.
    fn their_junction(link: &std::path::Path, target: &std::path::Path) {
        junction(link, target);
        if admin_without_split_token() {
            set_owner_restoring(link, "S-1-5-32-545").unwrap();
        }
    }

    /// Make the Administrators the owner of the link at `link` itself, not of where it leads, as
    /// a link made by an elevated account of the Administrators is (the built-in Administrator
    /// account, as on CI's runner, owns what it makes itself). Elevated runs only.
    fn owned_by_admins(link: &std::path::Path) {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSidToSidW, SE_FILE_OBJECT, SetSecurityInfo,
        };
        use windows_sys::Win32::Security::OWNER_SECURITY_INFORMATION;
        use windows_sys::Win32::Storage::FileSystem::WRITE_OWNER;
        let h = open_entry_for(link, WRITE_OWNER, SHARE_ALL).unwrap();
        let admins = wide("S-1-5-32-544");
        let mut sid = std::ptr::null_mut();
        // SAFETY: a NUL-terminated SID string; `sid` is LocalAlloc'd, freed below.
        assert_ne!(
            unsafe { ConvertStringSidToSidW(admins.as_ptr(), &mut sid) },
            0
        );
        // SAFETY: the link's own handle, opened for its owner; a valid SID; only the owner set.
        let r = unsafe {
            SetSecurityInfo(
                h.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                sid,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        // SAFETY: the SID allocated above, no longer used.
        unsafe { windows_sys::Win32::Foundation::LocalFree(sid) };
        assert_eq!(r, 0, "{}", std::io::Error::from_raw_os_error(r as i32));
        assert_eq!(link_owner(link).as_deref(), Some("S-1-5-32-544"));
    }

    /// Make the empty folder `dir`, as it is, a mount point (a junction) to `target`, as
    /// `FSCTL_SET_REPARSE_POINT` does for any program that may write to it: a link put on a
    /// folder someone else may hold.
    fn mount_on(dir: &std::path::Path, target: &std::path::Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA};
        let target: Vec<u16> = target.as_os_str().encode_wide().collect();
        let sub: Vec<u16> = r"\??\"
            .encode_utf16()
            .chain(target.iter().copied())
            .collect();
        let mut names = sub.clone();
        names.push(0);
        names.extend(&target);
        names.push(0);
        let bytes = |n: usize| u16::try_from(n * 2).unwrap();
        let mut data = Vec::new();
        data.extend(0xA000_0003u32.to_le_bytes());
        data.extend(bytes(4 + names.len()).to_le_bytes());
        data.extend(0u16.to_le_bytes());
        for field in [
            0,
            bytes(sub.len()),
            bytes(sub.len() + 1),
            bytes(target.len()),
        ] {
            data.extend(field.to_le_bytes());
        }
        data.extend(names.iter().flat_map(|c| c.to_le_bytes()));
        let h = open_entry_for(dir, FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES, SHARE_ALL).unwrap();
        reparse_control(&h, 0x0009_00A4, &data).unwrap();
    }

    /// Take the mount point off the folder `dir`, which stays as a plain folder.
    fn unmount(dir: &std::path::Path) {
        use windows_sys::Win32::Storage::FileSystem::{FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA};
        let mut data = Vec::new();
        data.extend(0xA000_0003u32.to_le_bytes());
        data.extend(0u32.to_le_bytes());
        let h = open_entry_for(dir, FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES, SHARE_ALL).unwrap();
        reparse_control(&h, 0x0009_00AC, &data).unwrap();
    }

    /// The file system control `code` sent to the entry open as `h`, with `data`.
    fn reparse_control(
        h: &std::os::windows::io::OwnedHandle,
        code: u32,
        data: &[u8],
    ) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::IO::DeviceIoControl;
        let mut got = 0u32;
        // SAFETY: an open handle; `data` outlives the call and its length is given; no output.
        let ok = unsafe {
            DeviceIoControl(
                h.as_raw_handle(),
                code,
                data.as_ptr().cast(),
                u32::try_from(data.len()).unwrap(),
                std::ptr::null_mut(),
                0,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// `path` as `std::fs::canonicalize` gives it, without the `\\?\` before it.
    fn canonical(path: &std::path::Path) -> std::path::PathBuf {
        let full = std::fs::canonicalize(path).unwrap();
        let text = full.to_str().unwrap();
        std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
    }

    /// A held folder stays where it is: the account's unelevated programs, who can rename the
    /// folder and the one above it before (the temporary folder is theirs), can neither rename
    /// nor remove it, nor rename the folder above it, while it is held; once let go, they can
    /// again.
    #[test]
    fn a_held_folder_can_t_be_moved_away() {
        let tmp = scratch();
        let above = tmp.path().join("above");
        let dir = above.join("MisterCleaner");
        std::fs::create_dir_all(&dir).unwrap();
        let moved = above.join("moved");
        let above_moved = tmp.path().join("above moved");
        // Before: they can.
        as_unelevated(|| {
            std::fs::rename(&dir, &moved).expect("the folder renamed");
            std::fs::rename(&moved, &dir).expect("and back");
            std::fs::rename(&above, &above_moved).expect("the folder above renamed");
            std::fs::rename(&above_moved, &above).expect("and back");
        });
        let (held, path) = hold(&dir, false).unwrap();
        assert_eq!(path, canonical(&dir));
        as_unelevated(|| {
            assert!(std::fs::rename(&dir, &moved).is_err(), "renamed while held");
            assert!(std::fs::remove_dir(&dir).is_err(), "removed while held");
            assert!(
                std::fs::rename(&above, &above_moved).is_err(),
                "the folder above renamed while held"
            );
            // What it holds is the app's to change as before.
            std::fs::write(dir.join("x"), b"x").expect("a file in it");
            std::fs::rename(dir.join("x"), dir.join("y")).expect("renamed in it");
            std::fs::remove_file(dir.join("y")).expect("removed from it");
        });
        assert!(dir.is_dir() && !moved.exists() && !above_moved.exists());
        drop(held);
        as_unelevated(|| std::fs::rename(&dir, &moved).expect("let go: renamed"));
    }

    /// What is held: a folder, never a link or a file, nor a folder through a link the account's
    /// programs made. When elevated, only a folder the account's unelevated programs neither made nor
    /// can change: one they made beforehand (or a plain one in their folders) is refused, the one
    /// an elevated copy makes is taken (in an elevated run: CI), and Windows' own folder passes
    /// the same check.
    #[test]
    fn an_elevated_copy_holds_only_a_folder_kept_from_user_programs() {
        let tmp = scratch();
        // Theirs: made by one of the account's unelevated programs, waiting for the app.
        let theirs = tmp.path().join("theirs");
        as_unelevated(|| std::fs::create_dir(&theirs).expect("their folder"));
        assert_eq!(link_owner(&theirs), user_sid());
        let why = hold(&theirs, true).unwrap_err().why;
        assert!(why.contains("wasn't elevated"), "{why}");
        assert!(
            hold(&theirs, false).is_ok(),
            "a copy that isn't elevated takes it"
        );
        // A plain folder of this test's, in the account's folders: theirs to change either way.
        let plain = tmp.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        assert!(hold(&plain, true).is_err());
        // The app's own, made as the app makes it: taken when made elevated (owned by the
        // Administrators, read only to the account's programs), not when made by a run that
        // isn't (owned by the account, which has full control).
        let mine = tmp.path().join("mine");
        make_private_dir(&mine).unwrap();
        let elevated = is_elevated() == Some(true);
        if elevated {
            assert_eq!(link_owner(&mine).as_deref(), Some("S-1-5-32-544"));
        }
        match hold(&mine, true) {
            Ok((_, path)) => {
                assert!(elevated);
                assert_eq!(path, canonical(&mine));
            }
            Err(why) => {
                assert!(!elevated);
                assert!(why.why.contains("wasn't elevated"), "{why}");
                assert_eq!(why.cause, mcl_ipc::Cause::Owner);
            }
        }
        // Windows' own folder: owned by TrustedInstaller, read only to the account's programs.
        let windows = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap());
        assert_eq!(
            kept_from_user_programs(&open_entry(&windows, SHARE_ALL).unwrap()),
            Ok(())
        );
        // A link, a file: refused, elevated or not.
        let target = tmp.path().join("target");
        std::fs::create_dir_all(target.join("sub")).unwrap();
        let link = tmp.path().join("link");
        their_junction(&link, &target);
        let refused = hold(&link, false).unwrap_err();
        assert!(!refused.busy, "a link is no busy folder: {refused}");
        assert!(refused.why.contains("is a link"), "{refused}");
        assert_eq!(refused.cause, mcl_ipc::Cause::Link);
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let refused = hold(&file, false).unwrap_err();
        assert!(refused.why.contains("is not a folder"), "{refused}");
        assert_eq!(refused.cause, mcl_ipc::Cause::NotAFolder);
        let refused = hold(&file.join("sub"), false).unwrap_err();
        assert_eq!(refused.cause, mcl_ipc::Cause::NotAFolder, "{refused}");
        // Not there, and nothing makes it.
        let refused = hold(&target.join("none"), false).unwrap_err();
        assert_eq!(refused.cause, mcl_ipc::Cause::NotReached, "{refused}");
        // Not a full path.
        let refused = hold(std::path::Path::new(r"\\?\C:"), false).unwrap_err();
        assert_eq!(refused.cause, mcl_ipc::Cause::Path, "{refused}");
        // Through the link, which the account's programs made: refused too (#83).
        let refused = hold(&link.join("sub"), false).unwrap_err();
        assert!(
            refused.why.contains("passes through a link at"),
            "{refused}"
        );
        assert_eq!(refused.cause, mcl_ipc::Cause::Link);
    }

    /// A junction swapped in on the way after the path's text was checked (#83): the account's
    /// programs rename a folder above the data folder away and put a junction to a folder
    /// elsewhere in its place, between the check and the hold. The hold judges what it really
    /// opens, through its handle: it refuses the link, and nothing elsewhere is held.
    #[test]
    fn a_junction_swapped_in_after_the_check_is_caught_through_the_handle() {
        let tmp = scratch();
        let roaming = tmp.path().join("Roaming");
        let dir = roaming.join("MisterCleaner");
        std::fs::create_dir_all(&dir).unwrap();
        // Where the junction leads: a folder of the same name, which a hold that followed the
        // link would take.
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("MisterCleaner")).unwrap();
        assert_eq!(
            mcl_ipc::trust::trusted(&dir),
            Ok(()),
            "checked: no link yet"
        );
        as_unelevated(|| {
            std::fs::rename(&roaming, tmp.path().join("Roaming.old")).expect("their rename")
        });
        their_junction(&roaming, &elsewhere);
        let refused = hold(&dir, false).map(|(_, path)| path).unwrap_err();
        assert!(!refused.busy, "{refused}");
        assert!(
            refused.why.contains("passes through a link at"),
            "{refused}"
        );
    }

    /// While the walk goes, each folder it has reached stays where it is (#83): the account's
    /// programs can't rename a folder on the way, to put a link in its place, once the walk holds
    /// it; the folder held at the end is the one the path led to.
    #[test]
    fn the_folders_on_the_way_stay_put_while_they_are_walked() {
        let tmp = scratch();
        let roaming = tmp.path().join("Roaming");
        let dir = roaming.join("MisterCleaner");
        std::fs::create_dir_all(&dir).unwrap();
        let mut tried = Vec::new();
        let (_, path) = hold_with(&dir, false, None, &mut |at| {
            if at.ends_with("Roaming") {
                tried.push(as_unelevated(|| {
                    std::fs::rename(&roaming, tmp.path().join("Roaming.old"))
                }));
            }
        })
        .unwrap();
        assert_eq!(tried.len(), 1, "the walk passed Roaming once");
        assert!(tried[0].is_err(), "Roaming renamed while it was walked");
        assert_eq!(path, canonical(&dir));
        assert!(roaming.is_dir());
    }

    /// A missing data folder is made by the walk, in the folder it holds before it, with the
    /// rule it is given (the folders above it too); one waiting behind a junction the account's
    /// programs made is never made: the link is refused, and nothing is made where it leads.
    #[test]
    fn a_missing_folder_is_made_where_the_walk_holds_never_through_a_link() {
        let tmp = scratch();
        let rule = private_rule(&user_sid().unwrap(), false);
        let roaming = tmp.path().join("Roaming");
        let dir = roaming.join("MisterCleaner");
        let (_, path) = hold_with(&dir, false, Some(&rule), &mut |_| {}).unwrap();
        assert_eq!(path, canonical(&dir));
        for made in [&roaming, &dir] {
            let got = folder_rule(made).unwrap();
            assert!(got.starts_with("D:P"), "{}: {got}", made.display());
        }
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let local = tmp.path().join("Local");
        their_junction(&local, &elsewhere);
        let refused = hold_with(
            &local.join("MisterCleaner"),
            false,
            Some(&rule),
            &mut |_| {},
        )
        .map(|(_, path)| path)
        .unwrap_err();
        assert!(
            refused.why.contains("passes through a link at"),
            "{refused}"
        );
        assert_eq!(
            std::fs::read_dir(&elsewhere).unwrap().count(),
            0,
            "nothing made where the link leads"
        );
    }

    /// A folder on the way, held and judged a plain folder while it is empty, made a mount point
    /// to a folder elsewhere before the walk goes on (#83, found in the review of #96): holding a
    /// folder doesn't stop a link being put on it while it is empty. The walk opens and makes
    /// the next folder relative to the one it holds, never through a path that the new link
    /// could send elsewhere, and sees the change through the handle: refused, nothing made where
    /// the link leads.
    #[test]
    fn a_held_empty_folder_made_a_mount_point_on_the_way_is_refused() {
        let tmp = scratch();
        let roaming = tmp.path().join("Roaming");
        std::fs::create_dir(&roaming).unwrap();
        let dir = roaming.join("MisterCleaner");
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let rule = private_rule(&user_sid().unwrap(), false);
        let mut set = 0;
        let got = hold_with(&dir, false, Some(&rule), &mut |at| {
            if at.ends_with("Roaming") {
                set += 1;
                as_unelevated(|| mount_on(&roaming, &elsewhere));
            }
        })
        .map(|(_, path)| path);
        assert_eq!(set, 1, "the walk passed Roaming once");
        assert_eq!(
            std::fs::read_dir(&elsewhere).unwrap().count(),
            0,
            "nothing made where the link leads"
        );
        unmount(&roaming);
        let refused = got.unwrap_err();
        assert!(!refused.busy, "{refused}");
        assert!(refused.why.contains("changed into a link"), "{refused}");
        assert_eq!(refused.cause, mcl_ipc::Cause::Changed);
    }

    /// A link's target is read from the link itself (#83, found in the review of #96): a
    /// junction's, as it was made; Windows' forms of a target become paths a program opens, and a
    /// device's name, or a link's own folder alone, isn't one.
    #[test]
    fn a_links_target_is_read_from_the_link() {
        let tmp = scratch();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        junction(&link, &target);
        let read = link_target(&open_entry(&link, SHARE_ALL).unwrap()).unwrap();
        assert_eq!(
            std::fs::canonicalize(&read).unwrap(),
            std::fs::canonicalize(&target).unwrap()
        );
        assert!(
            link_target(&open_entry(&target, SHARE_ALL).unwrap()).is_err(),
            "a folder that is no link"
        );
        let full = |nt: &str| {
            nt_to_full(&nt.encode_utf16().collect::<Vec<_>>())
                .map(|w| String::from_utf16(&w).unwrap())
        };
        assert_eq!(full(r"\??\C:\Data\x").as_deref(), Some(r"C:\Data\x"));
        assert_eq!(
            full(r"\??\UNC\server\share\x").as_deref(),
            Some(r"\\server\share\x")
        );
        assert_eq!(
            full(r"\??\Volume{1234}\x").as_deref(),
            Some(r"\\?\Volume{1234}\x")
        );
        assert_eq!(full(r"\Device\HarddiskVolume2\x"), None);
        assert_eq!(full(r"\??\C:"), None);
    }

    /// A link an administrator made and keeps on the way (a profile moved to another disk) is
    /// followed, and the held folder's own path given, to an elevated copy too. A link owned by
    /// the Administrators, as an elevated program of an account with a split token makes it, is
    /// one; a link owned by the account itself, as the built-in Administrator (CI's runner) or an
    /// account with UAC turned off makes it, is one only where the account has no unelevated
    /// programs (#83, found in the review of #96). Elevated runs only (CI): a run that isn't
    /// elevated can't make a link the account's programs can't change.
    #[test]
    fn a_link_an_administrator_keeps_on_the_way_is_followed() {
        if is_elevated() != Some(true) {
            return;
        }
        let tmp = scratch();
        let sid = user_sid().unwrap();
        // The folder of accounts' folders: the account's programs may only read it.
        let users = tmp.path().join("Users");
        make_dirs_ruled(
            &users,
            &format!("O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;{sid})"),
        )
        .unwrap();
        // The data folder as an elevated copy makes it, which an elevated copy holds.
        let rule = format!("{ADMINS_OWN}{}", private_rule(&sid, true));
        for (name, admins) in [("Ann", true), ("Bob", false)] {
            let target = tmp.path().join("disk").join(name);
            std::fs::create_dir_all(target.join("AppData")).unwrap();
            let moved = users.join(name);
            junction(&moved, &target);
            if admins {
                owned_by_admins(&moved);
            }
            let kept = admins || admin_without_split_token();
            assert_eq!(
                link_kept_by_admin(&moved),
                kept,
                "{name}: {:?}",
                link_owner(&moved)
            );
            let dir = moved.join("AppData").join("MisterCleaner");
            match hold_with(&dir, true, Some(&rule), &mut |_| {}) {
                Ok((_, path)) => {
                    assert!(kept, "{name}: followed");
                    assert_eq!(
                        path,
                        canonical(&target.join("AppData").join("MisterCleaner"))
                    );
                }
                Err(refused) => {
                    assert!(!kept, "{name}: {refused}");
                    assert!(
                        refused.why.contains("an administrator doesn't keep"),
                        "{refused}"
                    );
                }
            }
        }
    }

    /// Whose programs are all an administrator's (#104): one token isn't enough, as a start by a
    /// scheduled task or from another computer can have one too, on an account whose programs
    /// started by hand have fewer rights and own what they make by the same SID. What is set for the
    /// whole computer has to say so.
    #[test]
    fn one_token_alone_is_not_the_whole_account() {
        let uac = |off, splits_builtin| Uac {
            off,
            splits_builtin,
        };
        let (on, off) = (uac(false, false), uac(true, true));
        let person = Some("S-1-5-21-1-2-3-1001");
        let builtin = Some("S-1-5-21-1-2-3-500");
        // UAC is off, or it is the built-in Administrator.
        assert!(all_are_admins(true, off, person));
        assert!(all_are_admins(true, on, builtin));
        // Elevated with one token, and the account's other programs have fewer rights.
        assert!(!all_are_admins(true, on, person));
        assert!(!all_are_admins(true, on, Some("S-1-5-21-1-2-3-1500")));
        assert!(!all_are_admins(true, on, Some("S-1-5-32-500")));
        assert!(!all_are_admins(true, on, Some("S-1-5-18")));
        assert!(!all_are_admins(true, on, None));
        // The built-in Administrator's programs are split too when Windows is set so.
        assert!(!all_are_admins(true, uac(false, true), builtin));
        // A split token, or not elevated.
        for uac in [on, off] {
            assert!(!all_are_admins(false, uac, person));
            assert!(!all_are_admins(false, uac, builtin));
        }
    }

    /// What isn't known of UAC counts as the stricter: on, and the built-in Administrator split. Only
    /// a value that is missing for sure is Windows' default for the second one.
    #[test]
    fn what_is_not_known_of_uac_counts_as_the_stricter() {
        use mcl_sysinfo::cpu::RegValue::{Dword, Qword, Str};
        let off = |lua| Uac::from(lua, None, true).off;
        assert!(off(Some(Dword(0))));
        for lua in [Some(Dword(1)), Some(Dword(2)), Some(Str("0".into())), None] {
            assert!(!off(lua.clone()), "{lua:?}");
        }
        let splits = |value, none| Uac::from(None, value, none).splits_builtin;
        assert!(!splits(Some(Dword(0)), false));
        assert!(!splits(None, true));
        assert!(splits(None, false), "it can't be read");
        for value in [Dword(1), Dword(2), Qword(0), Str("0".into())] {
            assert!(splits(Some(value.clone()), false), "{value:?}");
        }
        // And Windows' own answers: a value that is there, one that isn't, a key that isn't.
        let native = mcl_sysinfo::os::View::Native;
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        assert!(!reg_missing(native, key, "SystemRoot"));
        assert!(reg_missing(native, key, "Mister Cleaner has no such value"));
        assert!(!reg_missing(
            native,
            r"SOFTWARE\Mister Cleaner has no such key",
            "x"
        ));
    }

    /// Whose link is an administrator's (#83, found in the review of #96): one the Administrators,
    /// the system or TrustedInstaller own; one the account owns only where it has no unelevated
    /// programs (no split token). Judged for the account's unelevated programs, and where it has none
    /// for programs that aren't administrators', whichever of them owns it: which one does depends
    /// on what started the program (#104). Never another account's or a group's of users.
    #[test]
    fn an_accounts_own_link_is_an_administrators_only_without_a_split_token() {
        let own = Some("S-1-5-21-1-2-3-1001");
        for (no_split, others) in [(false, Others::UserPrograms), (true, Others::NotAdmins)] {
            for admins in ADMIN_OWNERS {
                assert_eq!(kept_owner(admins, own, no_split), Some(others));
            }
            assert_eq!(kept_owner("S-1-5-21-1-2-3-1002", own, no_split), None);
            assert_eq!(kept_owner("S-1-5-32-545", own, no_split), None);
        }
        assert_eq!(
            kept_owner("S-1-5-21-1-2-3-1001", own, true),
            Some(Others::NotAdmins)
        );
        assert_eq!(
            kept_owner("S-1-5-21-1-2-3-1001", own, false),
            None,
            "a split token: the account's unelevated programs own what they make by its SID too"
        );
        assert_eq!(kept_owner("S-1-5-21-1-2-3-1001", None, true), None);
    }

    /// A kept link's target is walked as the path asked for is (#83, found in the review of #96):
    /// each folder on it held and judged, never followed by its text alone. Here the folder above
    /// the target is one a program that isn't an administrator's may rename: it is moved away and
    /// a link of that program's put in its place, leading to a folder of its own. Walked, the
    /// target is refused at that link, and nothing is made where it leads. Elevated runs only
    /// (CI): a link an administrator keeps can't be made otherwise.
    #[test]
    fn a_kept_links_target_is_walked_and_judged_too() {
        if is_elevated() != Some(true) {
            return;
        }
        let tmp = scratch();
        let sid = user_sid().unwrap();
        let users = tmp.path().join("Users");
        make_dirs_ruled(
            &users,
            &format!("O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;{sid})"),
        )
        .unwrap();
        let disk = tmp.path().join("disk");
        std::fs::create_dir_all(disk.join("Ann").join("AppData")).unwrap();
        let moved = users.join("Ann");
        junction(&moved, &disk.join("Ann"));
        owned_by_admins(&moved);
        assert!(link_kept_by_admin(&moved), "{:?}", link_owner(&moved));
        // Theirs: a folder of the same names elsewhere, and their link in the target's way.
        let theirs = tmp.path().join("theirs");
        std::fs::create_dir_all(theirs.join("Ann").join("AppData")).unwrap();
        as_unelevated(|| std::fs::rename(&disk, tmp.path().join("disk.old")).expect("a rename"));
        junction(&disk, &theirs);
        set_owner_restoring(&disk, "S-1-5-32-545").unwrap();
        assert!(!link_kept_by_admin(&disk), "{:?}", link_owner(&disk));
        let dir = moved.join("AppData").join("MisterCleaner");
        let rule = private_rule(&sid, false);
        let refused = hold_with(&dir, false, Some(&rule), &mut |_| {})
            .map(|(_, path)| path)
            .unwrap_err();
        assert!(
            refused.why.contains("passes through a link at"),
            "{refused}"
        );
        assert_eq!(
            std::fs::read_dir(theirs.join("Ann").join("AppData"))
                .unwrap()
                .count(),
            0,
            "nothing made where their link leads"
        );
    }

    /// One of the account's own programs holding the folder open, sharing nothing (while the app
    /// isn't running): the hold fails, as busy (it passes), and the log says so in words, not by a
    /// number alone; once it lets go, the folder is held again.
    #[test]
    fn a_folder_open_elsewhere_without_sharing_is_said_so() {
        use windows_sys::Win32::Storage::FileSystem::FILE_LIST_DIRECTORY;
        let tmp = scratch();
        let dir = tmp.path().join("MisterCleaner");
        std::fs::create_dir(&dir).unwrap();
        let theirs = as_unelevated(|| {
            open_entry_for(&dir, FILE_LIST_DIRECTORY, 0).expect("opened by their program")
        });
        let refused = hold(&dir, false).unwrap_err();
        assert!(refused.busy, "{refused}");
        assert_eq!(refused.cause, mcl_ipc::Cause::Busy);
        let why = refused.why;
        assert!(
            why.contains("is open in another program that doesn't let it be shared"),
            "{why}"
        );
        assert!(why.contains("os error 32"), "{why}");
        drop(theirs);
        assert!(hold(&dir, false).is_ok(), "let go: held");
    }

    /// The rename by handle: what was opened is renamed, in its own folder, wherever its path
    /// leads by then; never over what has the name already, never to a path.
    #[test]
    fn a_rename_by_handle_moves_what_is_open_and_replaces_nothing() {
        use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
        use windows_sys::Win32::Storage::FileSystem::{
            DELETE, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        let tmp = scratch();
        let first = tmp.path().join("first");
        std::fs::create_dir(&first).unwrap();
        std::fs::write(first.join("kept.txt"), b"kept").unwrap();
        let taken = tmp.path().join("taken");
        std::fs::create_dir(&taken).unwrap();
        let h = open_entry_for(
            &first,
            DELETE | FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )
        .unwrap();
        let e = rename_in_place(&h, "taken".as_ref()).unwrap_err();
        assert_eq!(e.raw_os_error(), Some(ERROR_ALREADY_EXISTS as i32), "{e}");
        assert!(first.join("kept.txt").is_file() && taken.is_dir());
        assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 0);
        for path in [r"..\out", "a/b", ""] {
            let e = rename_in_place(&h, path.as_ref()).unwrap_err();
            assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput, "{path}: {e}");
        }
        rename_in_place(&h, "second".as_ref()).unwrap();
        assert!(!first.exists());
        // The same handle: the folder it has open, under its new name.
        rename_in_place(&h, "third".as_ref()).unwrap();
        let third = tmp.path().join("third");
        assert_eq!(std::fs::read(third.join("kept.txt")).unwrap(), b"kept");
        assert!(!tmp.path().join("second").exists() && !tmp.path().join("..").join("out").exists());
    }

    /// On a volume that has no drive letter and no folder of its own, the rename goes by the volume's
    /// GUID. (Windows takes that path; that such a volume has no other is what the test makes up.)
    #[test]
    fn a_rename_by_handle_works_on_a_volume_with_no_letter() {
        use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_READ, VOLUME_NAME_DOS};
        let tmp = scratch();
        let first = tmp.path().join("first.txt");
        std::fs::write(&first, b"kept").unwrap();
        let h = open_entry_for(&first, DELETE, FILE_SHARE_READ).unwrap();
        rename_in_place_with(&h, "second.txt".as_ref(), |volume| {
            if volume == VOLUME_NAME_DOS {
                return Err(std::io::Error::other("no letter, by the test"));
            }
            final_path_as(&h, volume)
        })
        .unwrap();
        drop(h);
        assert!(!first.exists());
        assert_eq!(
            std::fs::read(tmp.path().join("second.txt")).unwrap(),
            b"kept"
        );
    }

    /// Only a judged refusal (who made it, who can change it) lets a folder be set aside, never
    /// one whose owner or rule can't be read.
    #[test]
    fn only_a_judged_refusal_sets_a_folder_aside() {
        assert!(NotKept::Owner.judged());
        assert!(NotKept::Rights.judged());
        assert!(!NotKept::Unknown("has an access rule that can't be checked").judged());
    }

    /// An elevated copy sets aside a data folder the account's unelevated programs made (left
    /// by a copy that wasn't elevated, a profile copied back): renamed `<name>.refused-<n>`
    /// beside it, with all it holds, the first free `n`. Never a link, a file, a folder through a
    /// link, or one a copy that isn't elevated judged; never over what waits under the new name.
    #[test]
    fn an_elevated_copy_sets_aside_a_folder_the_users_programs_made() {
        let tmp = scratch();
        let roaming = tmp.path().join("Roaming");
        std::fs::create_dir(&roaming).unwrap();
        let dir = roaming.join("MisterCleaner");
        let theirs = || {
            as_unelevated(|| {
                std::fs::create_dir(&dir).expect("their folder");
                std::fs::write(dir.join("settings.json"), b"{}").expect("their file");
            })
        };
        theirs();
        assert_eq!(link_owner(&dir), user_sid());
        // Judged only by an elevated copy.
        let why = set_aside(&dir, false).unwrap_err();
        assert!(why.contains("only by an elevated copy"), "{why}");
        assert!(dir.is_dir());
        let aside = set_aside(&dir, true).unwrap();
        assert_eq!(aside, canonical(&roaming.join("MisterCleaner.refused-1")));
        assert!(!dir.exists());
        assert_eq!(std::fs::read(aside.join("settings.json")).unwrap(), b"{}");
        // Again: the next free name. A link waiting under a name is passed, and left as it is.
        theirs();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("x"), b"x").unwrap();
        junction(&roaming.join("MisterCleaner.refused-2"), &target);
        let aside = set_aside(&dir, true).unwrap();
        assert_eq!(aside, canonical(&roaming.join("MisterCleaner.refused-3")));
        assert!(!dir.exists());
        assert_eq!(
            link_owner(&roaming.join("MisterCleaner.refused-2")),
            link_owner(&target)
        );
        let names: Vec<_> = std::fs::read_dir(&target)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["x"], "nothing moved into the link's target");
        // A link where the folder goes: left as it is, and what it leads to.
        junction(&dir, &target);
        let why = set_aside(&dir, true).unwrap_err();
        assert!(why.contains("is a link"), "{why}");
        std::fs::remove_dir(&dir).unwrap();
        // A file.
        std::fs::write(&dir, b"x").unwrap();
        let why = set_aside(&dir, true).unwrap_err();
        assert!(why.contains("is not a folder"), "{why}");
        std::fs::remove_file(&dir).unwrap();
        // Their folder, reached through a link on the way (the app's link check isn't set in
        // tests: every link is refused): left as it is.
        theirs();
        let linked = tmp.path().join("linked");
        junction(&linked, &roaming);
        let why = set_aside(&linked.join("MisterCleaner"), true).unwrap_err();
        assert!(why.contains("passes through a link"), "{why}");
        assert!(dir.is_dir());
        // Open in one of their programs that doesn't share it: left as it is.
        let held = as_unelevated(|| {
            open_entry_for(
                &dir,
                windows_sys::Win32::Storage::FileSystem::FILE_LIST_DIRECTORY,
                0,
            )
            .expect("opened by their program")
        });
        let why = set_aside(&dir, true).unwrap_err();
        assert!(why.contains("can't be opened"), "{why}");
        drop(held);
        assert!(dir.is_dir());
    }

    /// The settings of a folder set aside (#177) are read through the handle it is renamed by: a
    /// plain file with one name, as large as one can be and no more. Never a link, a folder, a
    /// file that is another one too; and nothing in the folder is changed by it.
    #[test]
    fn a_folder_set_asides_settings_are_read_and_left_as_they_are() {
        use mcl_ipc::OldFile;
        const FILE: &str = "settings.json";
        let tmp = scratch();
        let secret = tmp.path().join("secret");
        std::fs::create_dir(&secret).unwrap();
        std::fs::write(secret.join("x"), b"another file").unwrap();
        let most = mcl_settings::carry::MOST as usize;
        let mut n = 0;
        let mut read = |make: &(dyn Fn(&std::path::Path) + Sync)| {
            n += 1;
            let dir = tmp.path().join(format!("MisterCleaner{n}"));
            as_unelevated(|| {
                std::fs::create_dir(&dir).expect("their folder");
                make(&dir.join(FILE));
            });
            let (h, now) = rename_aside(&dir, true, || {}).unwrap();
            // Something else under the old name since: not what is read.
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join(FILE), b"put there since").unwrap();
            (read_old(&h, FILE), now.join(FILE))
        };
        let left = |got: OldFile, why: &str| match got {
            OldFile::Left(said) => assert!(said.contains(why), "{said}"),
            other => panic!("{why}: {other:?}"),
        };
        assert_eq!(read(&|_| {}).0, OldFile::None);
        let (got, there) = read(&|f| std::fs::write(f, b"{}").unwrap());
        assert_eq!(got, OldFile::Read(b"{}".as_slice().into()));
        assert_eq!(std::fs::read(&there).unwrap(), b"{}");
        let names = std::fs::read_dir(there.parent().unwrap()).unwrap().count();
        assert_eq!(names, 1, "nothing added");
        let full = vec![b' '; most];
        let (got, _) = read(&|f| std::fs::write(f, &full).unwrap());
        assert_eq!(got, OldFile::Read(full.as_slice().into()));
        let (got, there) = read(&|f| std::fs::write(f, vec![b' '; most + 1]).unwrap());
        left(got, "too large");
        assert_eq!(std::fs::metadata(there).unwrap().len(), most as u64 + 1);
        left(read(&|f| std::fs::create_dir(f).unwrap()).0, "isn't a file");
        left(read(&|f| junction(f, &secret)).0, "link");
        let two = |f: &std::path::Path| std::fs::hard_link(secret.join("x"), f).unwrap();
        left(read(&two).0, "another name");
        assert_eq!(std::fs::read(secret.join("x")).unwrap(), b"another file");
        // Opened, since the rename, by a program that shares nothing of it.
        use std::os::windows::fs::OpenOptionsExt;
        let mut alone = std::fs::File::options();
        alone.write(true).create(true).share_mode(0);
        let _open = alone.open(secret.join(FILE)).unwrap();
        let h = open_dir(&secret, false).unwrap();
        left(read_old(&h, FILE), "another program");
    }

    /// A program's oplock on a file or a folder, never given up while this lives: Windows makes
    /// whoever would break it wait for the holder's answer, for ever unless they asked not to.
    struct Oplock(Option<std::os::windows::io::OwnedHandle>);

    impl Oplock {
        /// On `path`, opened with `access` and shared as `share`; `level`: what the holder keeps
        /// (1 reading, 2 its handle, 4 writing).
        fn on(path: &std::path::Path, access: u32, share: u32, level: u32) -> Oplock {
            use std::os::windows::fs::OpenOptionsExt;
            use std::os::windows::io::{AsRawHandle, OwnedHandle};
            use windows_sys::Win32::Foundation::ERROR_IO_PENDING;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
            };
            use windows_sys::Win32::System::IO::{DeviceIoControl, OVERLAPPED};
            /// winioctl.h: `REQUEST_OPLOCK_INPUT_BUFFER`.
            #[repr(C)]
            struct Ask {
                version: u16,
                length: u16,
                level: u32,
                flags: u32,
            }
            const FSCTL_REQUEST_OPLOCK: u32 = 0x0009_0240;
            let file: OwnedHandle = std::fs::File::options()
                .access_mode(access)
                .share_mode(share)
                .custom_flags(FILE_FLAG_OVERLAPPED | FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)
                .unwrap()
                .into();
            let ask = Ask {
                version: 1,
                length: 12,
                level,
                flags: 1,
            };
            // Windows writes to both when the oplock is broken or the handle closed, whenever that
            // is: never freed (a test's).
            // SAFETY: a plain structure, all zeros is how it starts.
            let pending = Box::leak(Box::new(unsafe { std::mem::zeroed::<OVERLAPPED>() }));
            let answer = Box::leak(Box::new([0u32; 6]));
            // SAFETY: an open handle; `ask` is read during the call, the two others live for good.
            let ok = unsafe {
                DeviceIoControl(
                    file.as_raw_handle(),
                    FSCTL_REQUEST_OPLOCK,
                    (&raw const ask).cast(),
                    12,
                    answer.as_mut_ptr().cast(),
                    24,
                    std::ptr::null_mut(),
                    pending,
                )
            };
            let e = std::io::Error::last_os_error();
            assert!(
                ok == 0 && e.raw_os_error() == Some(ERROR_IO_PENDING as i32),
                "the oplock is held: {e}"
            );
            Oplock(Some(file))
        }

        /// What `f` gives while the oplock is held. A wait that has no end fails the test instead
        /// of hanging it: after 60 s the oplock is given up, which ends the wait.
        fn held_while<T: Send>(mut self, what: &str, f: impl FnOnce() -> T + Send) -> T {
            std::thread::scope(|s| {
                let start = std::time::Instant::now();
                let work = s.spawn(f);
                while !work.is_finished() && start.elapsed().as_secs() < 60 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                let waited = !work.is_finished();
                self.0 = None;
                let got = work.join().unwrap();
                assert!(
                    !waited,
                    "{what}: waits for the program that holds an oplock"
                );
                got
            })
        }
    }

    /// Whether this Windows has oplocks on folders (8 and later); before, only files have them. A
    /// test that leaves one out for it says so in the log.
    fn folders_have_oplocks() -> bool {
        use std::io::Write;
        let numbers = windows_numbers().expect("Windows' version");
        let have = numbers >= (6, 2);
        if !have {
            let _ = writeln!(
                std::io::stderr(),
                "note: an oplock on a folder: NOT CHECKED, this Windows has none"
            );
        }
        have
    }

    const ALL: u32 = 7;
    const READING: u32 = 0x8000_0000;

    /// A program that keeps an oplock on the old settings file can't make the start wait: the file
    /// is said to be open elsewhere, and the options are the defaults.
    #[test]
    fn an_oplock_on_the_old_settings_makes_no_start_wait() {
        let tmp = scratch();
        let file = tmp.path().join("settings.json");
        std::fs::write(&file, b"{}").unwrap();
        for level in [1 | 2 | 4, 1 | 2, 1] {
            let folder = open_dir(tmp.path(), false).unwrap();
            let held = Oplock::on(&file, READING, ALL, level);
            let got = held.held_while("reading", || read_old(&folder, "settings.json"));
            match got {
                mcl_ipc::OldFile::Left(why) if level & 4 != 0 => {
                    assert!(why.contains("another program has the file open"), "{why}");
                }
                // Reading breaks no oplock that lets others read.
                mcl_ipc::OldFile::Read(bytes) if level & 4 == 0 => assert_eq!(*bytes, *b"{}"),
                got => panic!("{level}: {got:?}"),
            }
        }
        // Given up: read as ever.
        let folder = open_dir(tmp.path(), false).unwrap();
        let got = read_old(&folder, "settings.json");
        assert_eq!(got, mcl_ipc::OldFile::Read(b"{}".as_slice().into()));
    }

    /// Nor can one kept on a file in the folder, or on the folder, which the rename would break:
    /// the folder stays as it is, and the start goes on. The time runs from the rename, so that it is
    /// the rename that waits however slow the PC is; where the opening does, from the start.
    #[test]
    fn an_oplock_in_the_folder_makes_no_set_aside_wait() {
        use std::time::{Duration, Instant};
        let limit = Duration::from_millis(500);
        for (what, on_the_folder, share) in [
            ("a file in it", false, ALL),
            ("the folder", true, ALL),
            ("the folder, not shared", true, 3),
        ] {
            if on_the_folder && !folders_have_oplocks() {
                continue;
            }
            let tmp = scratch();
            let dir = tmp.path().join("MisterCleaner");
            as_unelevated(|| {
                std::fs::create_dir(&dir).unwrap();
                std::fs::write(dir.join("settings.json"), b"{}").unwrap();
            });
            let held = match on_the_folder {
                true => Oplock::on(&dir, 1, share, 1 | 2),
                false => Oplock::on(&dir.join("settings.json"), READING, share, 1 | 2 | 4),
            };
            let opens = share == ALL;
            let begun = std::sync::OnceLock::new();
            if !opens {
                begun.set(Instant::now()).unwrap();
            }
            let got = held.held_while(what, || {
                let time = || {
                    let gone = begun.get().map_or(Duration::ZERO, Instant::elapsed);
                    // Asked again soon: it may begin at any moment.
                    limit.saturating_sub(gone).min(Duration::from_millis(5))
                };
                rename_while(&time, &dir, true, || {}, &|h, new| {
                    assert!(opens, "{what}: open all the same");
                    let _ = begun.set(Instant::now());
                    rename_in_place(h, new)
                })
            });
            let why = got.unwrap_err();
            assert!(why.contains("not set aside"), "{what}: {why}");
            assert_eq!(
                why.contains("didn't let go in time"),
                opens,
                "{what}: {why}"
            );
            assert!(begun.get().is_some(), "{what}: the rename was tried");
            assert!(dir.join("settings.json").is_file(), "{what}: left as it is");
            assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1, "{what}");
            // Given up: set aside, with its settings.
            let aside = set_aside_within(Duration::from_secs(60), &dir, true).unwrap();
            let read = mcl_ipc::OldFile::Read(b"{}".as_slice().into());
            assert_eq!(aside.settings, read, "{what}");
        }
    }

    /// A rename that Windows had done when it was cancelled counts as done: what the start goes by is
    /// the folder's own name after it, not the answer. Made up: the rename is done, and said to be
    /// cancelled. The time is over when the rename says so, not by the clock: however long the
    /// folder takes to be opened and checked, the rename is tried.
    #[test]
    fn a_rename_done_as_it_is_cancelled_is_taken_as_done() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::ERROR_OPERATION_ABORTED;
        let cancelled = || std::io::Error::from_raw_os_error(ERROR_OPERATION_ABORTED as i32);
        for done in [true, false] {
            let tmp = scratch();
            let dir = tmp.path().join("MisterCleaner");
            as_unelevated(|| std::fs::create_dir(&dir).unwrap());
            let (tries, looks) = (AtomicU32::new(0), AtomicU32::new(0));
            let over = AtomicBool::new(false);
            let time = || match over.load(SeqCst) {
                false => Duration::from_millis(1),
                true => {
                    looks.fetch_add(1, SeqCst);
                    Duration::ZERO
                }
            };
            let got = rename_while(&time, &dir, true, || {}, &|h, new| {
                tries.fetch_add(1, SeqCst);
                if done {
                    rename_in_place(h, new)?;
                }
                over.store(true, SeqCst);
                // The first look at the time that finds it over may be the one before the wait; the
                // second tells the work to stop, which is done when the third comes.
                let start = Instant::now();
                while looks.load(SeqCst) < 3 {
                    assert!(start.elapsed().as_secs() < 60, "never told to stop");
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(cancelled())
            });
            let aside = tmp.path().join("MisterCleaner.refused-1");
            match got {
                Ok((_, now)) if done => assert_eq!(canonical(&now), canonical(&aside)),
                Err(why) if !done => assert!(why.contains("didn't let go in time"), "{why}"),
                got => panic!("{done}: {got:?}"),
            }
            assert_eq!((dir.exists(), aside.exists()), (!done, done));
            assert_eq!(
                tries.into_inner(),
                1,
                "no other name is tried after the limit"
            );
        }
    }

    /// The same with Windows' own rename, let go of around the limit: whatever comes of it, what
    /// is said is what is there, and it stays so (no thread renames later).
    #[test]
    fn a_rename_let_go_of_around_the_limit_is_told_as_it_is() {
        let limit = std::time::Duration::from_millis(40);
        let mut seen = [0, 0];
        for round in 0..40_u64 {
            let tmp = scratch();
            let dir = tmp.path().join("MisterCleaner");
            as_unelevated(|| {
                std::fs::create_dir(&dir).unwrap();
                std::fs::write(dir.join("settings.json"), b"{}").unwrap();
            });
            let mut held = Oplock::on(&dir.join("settings.json"), READING, ALL, 1 | 2 | 4);
            let start = std::time::Instant::now();
            let got = std::thread::scope(|s| {
                let work = s.spawn(|| set_aside_within(limit, &dir, true));
                // From well before the limit to well after it.
                let at = std::time::Duration::from_micros(20_000 + round * 1_000);
                std::thread::sleep(at.saturating_sub(start.elapsed()));
                held.0 = None;
                work.join().unwrap()
            });
            let there = || {
                (
                    dir.exists(),
                    tmp.path().join("MisterCleaner.refused-1").exists(),
                )
            };
            let now = there();
            assert_eq!(now, (got.is_err(), got.is_ok()), "round {round}: {got:?}");
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert_eq!(there(), now, "round {round}: nothing happens later");
            seen[usize::from(got.is_ok())] += 1;
        }
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "note: a rename let go of around the limit: {} done, {} cancelled",
            seen[1],
            seen[0]
        );
    }

    /// The hold of the data folder, which comes before a set-aside and after it, doesn't wait for a
    /// program that keeps the folder to itself either: the folder is busy.
    #[test]
    fn an_oplock_on_the_folder_makes_no_hold_wait() {
        use windows_sys::Win32::Storage::FileSystem::DELETE;
        if !folders_have_oplocks() {
            return;
        }
        let tmp = scratch();
        let dir = tmp.path().join("MisterCleaner");
        std::fs::create_dir(&dir).unwrap();
        let held = Oplock::on(&dir, DELETE | 1, ALL, 1 | 2);
        let got = held.held_while("holding", || hold(&dir, false).map(|(_, path)| path));
        assert!(got.unwrap_err().busy);
        assert!(hold(&dir, false).is_ok(), "given up: held");
    }

    /// Two copies starting at the same moment (#84): while one sets the folder aside (open to be
    /// renamed, without sharing delete), the other's hold meets it busy, which mcl-ipc waits for;
    /// once the set-aside is over, the place made new is held. The moment is a hook of the
    /// set-aside's, so nothing depends on timing.
    #[test]
    fn a_hold_meets_a_set_aside_in_progress_as_busy() {
        let tmp = scratch();
        let dir = tmp.path().join("Roaming").join("MisterCleaner");
        std::fs::create_dir(tmp.path().join("Roaming")).unwrap();
        as_unelevated(|| std::fs::create_dir(&dir).expect("their folder"));
        let meanwhile = std::sync::Mutex::new(None);
        let aside = set_aside_with(&dir, true, || {
            *meanwhile.lock().unwrap() = Some(hold(&dir, false).map(|(_, path)| path));
        })
        .unwrap();
        let refused = meanwhile
            .into_inner()
            .unwrap()
            .expect("held meanwhile")
            .unwrap_err();
        assert!(refused.busy, "{refused}");
        assert!(aside.ends_with("MisterCleaner.refused-1"), "{aside:?}");
        make_private_dir(&dir).unwrap();
        let (_, path) = hold(&dir, false).unwrap();
        assert_eq!(path, canonical(&dir));
    }

    /// A folder the Administrators own but whose rule lets the account's programs change it is
    /// set aside too; the app's own, made by an elevated copy, never. Elevated runs only (CI): a
    /// run that isn't elevated can neither give the Administrators a folder nor make the app's.
    #[test]
    fn an_elevated_copy_sets_aside_a_folder_they_can_change_but_never_its_own() {
        if is_elevated() != Some(true) {
            return;
        }
        let tmp = scratch();
        let open = tmp.path().join("open").join("MisterCleaner");
        let sid = user_sid().unwrap();
        make_dirs_ruled(
            &open,
            &format!("O:BAD:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)"),
        )
        .unwrap();
        assert_eq!(link_owner(&open).as_deref(), Some("S-1-5-32-544"));
        let aside = set_aside(&open, true).unwrap();
        assert!(aside.ends_with("MisterCleaner.refused-1"), "{aside:?}");
        let mine = tmp.path().join("mine").join("MisterCleaner");
        make_private_dir(&mine).unwrap();
        let why = set_aside(&mine, true).unwrap_err();
        assert!(why.contains("is kept from the account's programs"), "{why}");
        assert!(mine.is_dir());
    }

    /// The way the data folder goes for real, as mcl-ipc takes it: the hold refuses the folder the
    /// account's programs made, it is set aside with what it holds, the place is made new with
    /// nothing in it, and an elevated copy (CI) holds the new one. A run that isn't elevated
    /// makes a folder of the account's, which the elevated judgement refuses in turn.
    #[test]
    fn a_refused_data_folder_is_set_aside_and_made_new() {
        let tmp = scratch();
        let dir = tmp.path().join("Roaming").join("MisterCleaner");
        std::fs::create_dir(tmp.path().join("Roaming")).unwrap();
        as_unelevated(|| {
            std::fs::create_dir(&dir).expect("their folder");
            std::fs::write(dir.join("settings.json"), b"{}").expect("their file");
        });
        let why = hold(&dir, true).unwrap_err().why;
        assert!(why.contains("wasn't elevated"), "{why}");
        let aside = set_aside(&dir, true).unwrap();
        assert!(aside.join("settings.json").is_file());
        make_private_dir(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "nothing taken");
        let elevated = is_elevated() == Some(true);
        match hold(&dir, true) {
            Ok((_, path)) => {
                assert!(elevated);
                assert_eq!(path, canonical(&dir));
            }
            Err(why) => assert!(!elevated, "{why}"),
        }
    }

    /// The places for backups and tools are taken as the data folder is (#73): one the account's
    /// programs made is refused by an elevated copy, and nothing is written in it.
    #[test]
    fn a_backups_place_their_programs_made_is_refused() {
        let tmp = scratch();
        let backups = tmp.path().join("MisterCleaner").join("backups");
        as_unelevated(|| std::fs::create_dir_all(&backups).expect("their folder"));
        let held = |d: &std::path::Path| hold(d, true).map(|(_, path)| path).map_err(|r| r.why);
        let why = mcl_ipc::writable::take_writable_with(&backups, held).unwrap_err();
        assert!(why.contains("wasn't elevated"), "{why}");
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 0);
    }

    /// A folder that was reached through a link higher on the way, the link taken away once it
    /// was open (a race the check of the path's text can lose): it is set aside only when the
    /// account's own programs could have renamed it where it is, and here they can't (its folder
    /// lets them only read). Never renamed; in an elevated run (CI) refused by that check.
    #[test]
    fn a_folder_reached_through_a_link_taken_away_isnt_set_aside() {
        let tmp = scratch();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let found = elsewhere.join("MisterCleaner");
        as_unelevated(|| std::fs::create_dir(&found).expect("their folder"));
        // The folder it is in: only read for the account's programs (and owned by the
        // Administrators when elevated, so they can't rewrite that); kept below.
        let sid = user_sid().unwrap();
        let elevated = is_elevated() == Some(true);
        let head = if elevated { "O:BAD:P" } else { "D:P" };
        let close = format!("{head}(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;;0x1200a9;;;{sid})");
        set_rule(&elsewhere, &close).unwrap();
        let roaming = tmp.path().join("Roaming");
        junction(&roaming, &elsewhere);
        let dir = roaming.join("MisterCleaner");
        let taken_away = std::sync::OnceLock::new();
        let why = set_aside_with(&dir, true, || {
            std::fs::remove_dir(&roaming).unwrap();
            taken_away.set(()).unwrap();
        })
        .unwrap_err();
        // A run that isn't elevated can't even open it to rename it (its folder lets this account
        // only read): the link is taken away here instead.
        if taken_away.get().is_none() {
            assert!(!elevated, "{why}");
            std::fs::remove_dir(&roaming).unwrap();
        }
        if elevated {
            assert!(taken_away.get().is_some());
            assert!(
                why.contains("couldn't be renamed by the account's own programs"),
                "{why}"
            );
        }
        assert!(why.ends_with("not set aside"), "{why}");
        assert!(found.is_dir(), "left where it is");
        assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 1);
        // Opened again for the temporary folder's removal.
        set_rule(
            &elsewhere,
            &format!("D:(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"),
        )
        .unwrap();
    }

    /// A folder another account owns (here the Users group, given by an administrator restoring
    /// files) is never set aside, whoever can rename it. Elevated runs only (CI): a run that isn't
    /// can't give a folder another owner.
    #[test]
    fn a_folder_another_account_owns_isnt_set_aside() {
        if is_elevated() != Some(true) {
            return;
        }
        let tmp = scratch();
        let dir = tmp.path().join("Roaming").join("MisterCleaner");
        std::fs::create_dir_all(&dir).unwrap();
        let sid = user_sid().unwrap();
        set_rule(
            &dir,
            &format!("D:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;{sid})"),
        )
        .unwrap();
        set_owner_restoring(&dir, "S-1-5-32-545").unwrap();
        assert_eq!(link_owner(&dir).as_deref(), Some("S-1-5-32-545"));
        let why = set_aside(&dir, true).unwrap_err();
        assert!(why.contains("belongs to another account"), "{why}");
        assert!(dir.is_dir());
    }

    /// What the account's own programs could rename themselves: a folder of theirs in a folder of
    /// theirs (the temporary folder), yes; Windows' own folder, no.
    #[test]
    fn what_the_accounts_programs_could_rename_themselves() {
        let tmp = scratch();
        let theirs = tmp.path().join("theirs");
        as_unelevated(|| std::fs::create_dir(&theirs).expect("their folder"));
        assert_eq!(
            theirs_to_rename(&open_entry(&theirs, SHARE_ALL).unwrap()),
            Ok(())
        );
        let windows = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap());
        let why = theirs_to_rename(&open_entry(&windows, SHARE_ALL).unwrap()).unwrap_err();
        assert!(why.contains("couldn't be renamed"), "{why}");
    }

    /// CI runs these tests elevated (the workflow sets `MCL_EXPECT_ELEVATED=1`), so the checks
    /// that only an elevated run makes are made there; this fails if it ever isn't. A run without
    /// the variable (a developer's) checks nothing here.
    #[test]
    fn ci_runs_these_tests_elevated() {
        if std::env::var_os("MCL_EXPECT_ELEVATED").is_some_and(|v| v == "1") {
            assert_eq!(
                is_elevated(),
                Some(true),
                "MCL_EXPECT_ELEVATED=1, but this run isn't elevated: the elevated-only checks \
                 returned early"
            );
        }
    }

    /// The profile's folder as the list of profiles writes it: `%SystemDrive%` and `%SystemRoot%`
    /// (any case) given by the system's own folder; any other variable refused (the environment is
    /// the account's to set), and so is a path that isn't full.
    #[test]
    fn a_profiles_folder_is_expanded_by_the_system_only() {
        let system = std::path::Path::new(r"D:\Windows");
        let got = |raw: &str| expand_system(raw, system);
        assert_eq!(got(r"C:\Users\someone"), Ok(r"C:\Users\someone".into()));
        assert_eq!(
            got(r"%SystemDrive%\Users\someone"),
            Ok(r"D:\Users\someone".into())
        );
        assert_eq!(
            got(r"%SYSTEMDRIVE%\Users\someone"),
            Ok(r"D:\Users\someone".into())
        );
        assert_eq!(
            got(r"%systemroot%\ServiceProfiles\x"),
            Ok(r"D:\Windows\ServiceProfiles\x".into())
        );
        assert_eq!(got(r"%windir%\x"), Ok(r"D:\Windows\x".into()));
        for raw in [
            r"%USERPROFILE%\x",
            r"%HOMEDRIVE%\Users\someone",
            r"C:\Data\%x",
            r"Users\someone",
        ] {
            assert!(got(raw).is_err(), "{raw}: {:?}", got(raw));
        }
        assert!(expand_system(r"%SystemDrive%\x", std::path::Path::new("Windows")).is_err());
    }

    /// This account's profile folder, from the machine's list of profiles: a folder that is
    /// there, the one Windows gave this test run as `USERPROFILE` (unchanged here).
    #[test]
    fn the_profile_comes_from_the_machines_list() {
        let dir = profile_dir().unwrap();
        assert!(dir.is_absolute() && dir.is_dir(), "{}", dir.display());
        let env = std::env::var("USERPROFILE").unwrap();
        assert!(
            dir.to_string_lossy().eq_ignore_ascii_case(&env),
            "{} and {env}",
            dir.display()
        );
    }

    /// The prefix Windows puts before a final path comes off; other paths are left alone.
    #[test]
    fn final_paths_lose_their_prefix() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(plain(&w(r"\\?\C:\x")).as_ref(), w(r"C:\x").as_slice());
        assert_eq!(
            plain(&w(r"\\?\UNC\server\share\x")).as_ref(),
            w(r"\\server\share\x").as_slice()
        );
        assert_eq!(plain(&w(r"C:\x")).as_ref(), w(r"C:\x").as_slice());
    }

    #[test]
    fn the_start_line_facts() {
        assert!(
            windows_version().starts_with("Windows"),
            "{}",
            windows_version()
        );
        assert!(is_elevated().is_some());
        assert!(user_sid().unwrap().starts_with("S-1-5-"));
    }

    /// The helper quiets only the thread that calls it: a fresh thread gets both flags, and
    /// the thread that started it keeps its mode.
    #[test]
    fn quiet_thread_errors_is_for_its_own_thread() {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            GetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX,
        };
        // SAFETY: a plain call on this thread's own mode.
        let before = unsafe { GetThreadErrorMode() };
        let theirs = std::thread::spawn(|| {
            quiet_thread_errors();
            // SAFETY: as above.
            unsafe { GetThreadErrorMode() }
        })
        .join()
        .unwrap();
        let both = SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
        assert_eq!(theirs & both, both, "{theirs:#x}");
        // SAFETY: as above.
        assert_eq!(unsafe { GetThreadErrorMode() }, before);
    }

    // ---- System Info's OS, RAM and Motherboard readers (#77). ----

    /// `Win32_Product` is refused before any COM call, however it is spelled.
    #[test]
    fn wmi_never_queries_win32_product() {
        for q in [
            "SELECT * FROM Win32_Product",
            "select Name from win32_product where Name like '%'",
        ] {
            assert!(wmi::refused(q), "{q}");
            assert_eq!(
                wmi::query(r"root\cimv2", q),
                Err(mcl_sysinfo::os::WmiError::Denied)
            );
        }
        assert!(!wmi::refused("SELECT * FROM Win32_OperatingSystem"));
    }

    /// WMI's errors become what the page says: a missing namespace or class, access denied, a
    /// time-out, anything else with its code.
    #[test]
    fn wmi_errors_say_why() {
        use mcl_sysinfo::os::WmiError;
        assert_eq!(wmi::error(0x8004_100E_u32 as i32), WmiError::Missing);
        assert_eq!(wmi::error(0x8004_1010_u32 as i32), WmiError::Missing);
        assert_eq!(wmi::error(0x8004_1003_u32 as i32), WmiError::Denied);
        assert_eq!(wmi::error(0x8007_0005_u32 as i32), WmiError::Denied);
        assert_eq!(wmi::error(0x8004_3001_u32 as i32), WmiError::TimedOut);
        assert_eq!(wmi::error(0x8001_0002_u32 as i32), WmiError::TimedOut);
        assert_eq!(
            wmi::error(0x8004_1017_u32 as i32),
            WmiError::Failed(0x8004_1017_u32 as i32)
        );
    }

    /// The error paths run for real: a namespace and a class that don't exist, a property that
    /// doesn't, a method on an object that doesn't. Each call runs on a fresh thread, so COM is
    /// started for it and ended when it returns (WMI's libraries may be unloaded then), and its
    /// result is dropped afterwards, on this thread: a COM error object kept past the scope that
    /// made it would be released through unloaded code and crash (0xC0000005). Three rounds.
    #[test]
    fn wmi_queries_that_cannot_succeed_say_why() {
        use mcl_sysinfo::os::{WmiError, WmiRow};
        fn alone<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
            std::thread::spawn(f).join().expect("no panic")
        }
        for _ in 0..3 {
            let namespace = alone(|| wmi::query(r"root\NoSuchNamespaceForMcl", "SELECT * FROM X"));
            let class =
                alone(|| wmi::query(r"root\cimv2", "SELECT * FROM Win32_NoSuchClassForMcl"));
            let property = alone(|| {
                wmi::query(
                    r"root\cimv2",
                    "SELECT NoSuchProperty FROM Win32_OperatingSystem",
                )
            });
            let method: Result<WmiRow, WmiError> =
                alone(|| wmi::call(r"root\cimv2", "Win32_NoSuchClassForMcl=@", "IsReady"));
            assert_eq!(namespace, Err(WmiError::Missing));
            assert_eq!(class, Err(WmiError::Missing));
            assert!(property.is_err(), "{property:?}");
            assert!(method.is_err(), "{method:?}");
        }
    }

    /// A method that can succeed answers through the semi-synchronous wait: the owner of this
    /// very process (Win32_Process's `GetOwner`, which only reads), its return value 0.
    #[test]
    fn a_wmi_method_answers_within_its_time_limit() {
        use mcl_sysinfo::os::Wmi;
        let path = format!("Win32_Process.Handle=\"{}\"", std::process::id());
        let started = std::time::Instant::now();
        let got = std::thread::spawn(move || wmi::call(r"root\cimv2", &path, "GetOwner"))
            .join()
            .expect("no panic")
            .expect("GetOwner answers");
        assert!(started.elapsed() < wmi::WAIT + std::time::Duration::from_secs(5));
        assert_eq!(
            got.get("ReturnValue"),
            Some(&Wmi::Int(0)),
            "{:?}",
            got.keys()
        );
    }

    /// A query that can succeed gives its objects with their properties, typed, and the system
    /// ones too (`__RELPATH`, for a method call).
    #[test]
    fn wmi_reads_an_object_with_its_properties() {
        use mcl_sysinfo::os::Wmi;
        let rows = std::thread::spawn(|| {
            wmi::query(
                r"root\cimv2",
                "SELECT Caption, BuildNumber, OSArchitecture, MUILanguages FROM Win32_OperatingSystem",
            )
        })
        .join()
        .expect("no panic")
        .expect("Win32_OperatingSystem answers");
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert!(
            matches!(r.get("Caption"), Some(Wmi::Text(t)) if t.contains("Windows")),
            "{r:?}"
        );
        assert!(matches!(r.get("BuildNumber"), Some(Wmi::Text(_))), "{r:?}");
        assert!(
            matches!(r.get("MUILanguages"), Some(Wmi::List(l)) if !l.is_empty()),
            "{r:?}"
        );
        assert!(matches!(r.get("__RELPATH"), Some(Wmi::Text(_))), "{r:?}");
    }

    /// `f` on a thread of its own in multi-threaded COM, started and ended here. Whatever `f`
    /// does, the thread must still be in it after: COM ended once too often would leave it.
    pub(crate) fn on_multithreaded_com<T: Send + 'static>(
        f: impl FnOnce() -> T + Send + 'static,
    ) -> T {
        use windows::Win32::System::Com::{
            APTTYPE, APTTYPE_MTA, APTTYPEQUALIFIER, APTTYPEQUALIFIER_NONE, COINIT_MULTITHREADED,
            CoGetApartmentType, CoInitializeEx, CoUninitialize,
        };
        // An explicit one: a thread that never started COM may be in another thread's, with
        // another qualifier.
        fn multithreaded() -> bool {
            let mut kind = APTTYPE::default();
            let mut how = APTTYPEQUALIFIER::default();
            // SAFETY: both locals receive the answer.
            unsafe { CoGetApartmentType(&mut kind, &mut how) }.is_ok()
                && kind == APTTYPE_MTA
                && how == APTTYPEQUALIFIER_NONE
        }
        std::thread::spawn(move || {
            // SAFETY: no reserved pointer; balanced below, on this thread.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.unwrap();
            assert!(multithreaded());
            let got = f();
            assert!(
                multithreaded(),
                "COM was ended on a thread that still uses it"
            );
            // SAFETY: balances the start above; everything `f` made of COM's is gone.
            unsafe { CoUninitialize() };
            got
        })
        .join()
        .expect("no panic")
    }

    /// On a thread already in multi-threaded COM (a caller's own), a query, a method and an
    /// error answer as on any other, and leave the thread's COM as they found it. Three rounds:
    /// an end too many, or a COM object kept past it, would crash a later one.
    #[test]
    fn wmi_answers_on_a_thread_in_multithreaded_com() {
        use mcl_sysinfo::os::{Wmi, WmiError};
        for _ in 0..3 {
            let (rows, owner, missing) = on_multithreaded_com(|| {
                let path = format!("Win32_Process.Handle=\"{}\"", std::process::id());
                (
                    wmi::query(
                        r"root\cimv2",
                        "SELECT BuildNumber FROM Win32_OperatingSystem",
                    ),
                    wmi::call(r"root\cimv2", &path, "GetOwner"),
                    wmi::query(r"root\cimv2", "SELECT * FROM Win32_NoSuchClassForMcl"),
                )
            });
            let rows = rows.expect("Win32_OperatingSystem answers");
            assert_eq!(rows.len(), 1);
            assert!(matches!(rows[0].get("BuildNumber"), Some(Wmi::Text(_))));
            let owner = owner.expect("GetOwner answers");
            assert_eq!(owner.get("ReturnValue"), Some(&Wmi::Int(0)));
            assert_eq!(missing, Err(WmiError::Missing));
        }
    }

    /// An answer WMI cuts short (an object whose properties can't all be read, a success without an
    /// object, more objects than are taken) is shown as far as it goes, and refused where something
    /// is decided by it.
    #[test]
    fn a_wmi_answer_cut_short_is_kept_to_show_and_refused_to_decide_by() {
        use mcl_sysinfo::os::{Wmi, WmiError, WmiRow};
        use wmi::{Cut, Next};
        let row = |n: i64| WmiRow::from([("N".to_owned(), Wmi::Int(n))]);
        let gather = |cut, mut left: Vec<Next>| {
            left.reverse();
            wmi::gather(cut, || Ok(left.pop().expect("asked past the end")))
        };
        let denied = WmiError::Denied;
        let whole = || vec![Next::Object(row(1), Ok(())), Next::End];
        let cut_row = || {
            let cut = Next::Object(WmiRow::new(), Err(denied));
            vec![Next::Object(row(1), Ok(())), cut, Next::End]
        };
        let nothing = || vec![Next::Object(row(1), Ok(())), Next::Nothing];
        let many = |n: i64| -> Vec<Next> {
            let rows = (0..n).map(|n| Next::Object(row(n), Ok(())));
            rows.chain([Next::End]).collect()
        };
        assert_eq!(gather(Cut::Refused, whole()), Ok(vec![row(1)]));
        assert_eq!(gather(Cut::Refused, cut_row()), Err(denied));
        assert_eq!(gather(Cut::Refused, nothing()), Err(wmi::CUT));
        assert_eq!(gather(Cut::Refused, many(1024)).map(|r| r.len()), Ok(1024));
        assert_eq!(gather(Cut::Refused, many(1025)), Err(wmi::CUT));
        assert_eq!(
            gather(Cut::Kept, cut_row()),
            Ok(vec![row(1), WmiRow::new()])
        );
        assert_eq!(gather(Cut::Kept, nothing()), Ok(vec![row(1)]));
        assert_eq!(gather(Cut::Kept, many(1025)).map(|r| r.len()), Ok(1024));
        // An error of the call itself is one either way.
        for cut in [Cut::Kept, Cut::Refused] {
            assert_eq!(wmi::gather(cut, || Err(denied)), Err(denied));
        }
    }

    /// Many callers at once share the places: never more threads than places, and each gets its
    /// answer in turn. With every place held by a call that hangs, none of them starts a thread.
    #[test]
    fn many_wmi_callers_at_once_never_have_more_threads_than_places() {
        use mcl_sysinfo::os::WmiError;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
        use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
        use std::time::{Duration, Instant};
        static PLACES: wmi::Places = wmi::Places::new(3);
        static NOW: AtomicUsize = AtomicUsize::new(0);
        static MOST: AtomicUsize = AtomicUsize::new(0);
        static BACK: AtomicBool = AtomicBool::new(false);
        let long = Duration::from_secs(3);
        // Each call has its own copy of `begun`.
        type Call = fn(Sender<()>) -> Result<u8, WmiError>;
        let at_once = |limit: Duration, begun: Sender<()>, call: Call| {
            let start = std::sync::Arc::new(std::sync::Barrier::new(12));
            let callers: Vec<_> = (0..12)
                .map(|_| {
                    let (start, begun) = (start.clone(), begun.clone());
                    std::thread::spawn(move || {
                        start.wait();
                        wmi::within(&PLACES, limit, &|| false, move || call(begun))
                    })
                })
                .collect();
            callers
                .into_iter()
                .map(|c| c.join().unwrap())
                .collect::<Vec<_>>()
        };
        let got = at_once(wmi::LIMIT, channel().0, |_| {
            MOST.fetch_max(NOW.fetch_add(1, SeqCst) + 1, SeqCst);
            std::thread::sleep(Duration::from_millis(20));
            NOW.fetch_sub(1, SeqCst);
            Ok(7)
        });
        assert_eq!(got, vec![Ok(7); 12]);
        assert!(MOST.load(SeqCst) <= 3, "{MOST:?} at once");
        // Calls that hang until the test has looked (or come back by themselves after a while).
        let started = Instant::now();
        let (begun, began) = channel();
        let got = at_once(Duration::from_millis(200), begun, |begun| {
            let _ = begun.send(());
            let since = Instant::now();
            while !BACK.load(SeqCst) && since.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(7)
        });
        assert_eq!(got, vec![Err(WmiError::TimedOut); 12]);
        assert_eq!((PLACES.taken().all, PLACES.taken().behind), (3, 3));
        assert!(started.elapsed() < long);
        // Three began, however late their threads start, and no other: with every call gone, run or
        // not, nothing more can be said.
        for n in 1..=3 {
            assert_eq!(began.recv_timeout(long), Ok(()), "call {n}");
        }
        BACK.store(true, SeqCst);
        assert_eq!(
            began.recv_timeout(long),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    /// A WMI call that hangs is given up on after its limit, or when told to stop; its thread is
    /// left behind and counted until the call comes back. With as many stuck as may be, nothing
    /// more is started: repeated failures don't pile up threads.
    #[test]
    fn a_wmi_call_that_hangs_is_left_behind_and_never_piles_up() {
        use mcl_sysinfo::os::WmiError;
        use std::sync::mpsc::{RecvTimeoutError, channel};
        use std::time::{Duration, Instant};
        static BEHIND: wmi::Places = wmi::Places::new(2);
        let soon = Duration::from_secs(5);
        // Every call says here that it has begun: a thread may start late, also after `within` has
        // given its call up.
        let (begun, began) = channel();
        // Comes back when released; on its own after a while, so a call without a limit fails the
        // test instead of hanging it.
        let hang = || {
            let (release, held) = channel::<()>();
            let begun = begun.clone();
            let call = move || {
                let _ = begun.send(());
                let _ = held.recv_timeout(2 * Duration::from_secs(5));
                Ok(7)
            };
            (release, call)
        };
        let started = Instant::now();
        let (first, call) = hang();
        let got = wmi::within(&BEHIND, Duration::from_millis(200), &|| false, call);
        assert_eq!(got, Err(WmiError::TimedOut));
        assert!(started.elapsed() >= Duration::from_millis(200));
        // Told to stop: long before its limit.
        let (second, call) = hang();
        let got = wmi::within(&BEHIND, wmi::LIMIT, &|| true, call);
        assert_eq!(got, Err(WmiError::TimedOut));
        assert!(started.elapsed() < soon, "{:?}", started.elapsed());
        assert_eq!(BEHIND.taken().behind, 2);
        for call in ["first", "second"] {
            assert_eq!(began.recv_timeout(soon), Ok(()), "the {call} call");
        }
        // Full: many more calls start no thread and answer at once.
        for _ in 0..50 {
            let begun = begun.clone();
            let got = wmi::within(&BEHIND, wmi::LIMIT, &|| false, move || {
                let _ = begun.send(());
                Ok(7)
            });
            assert_eq!(got, Err(WmiError::TimedOut));
            assert_eq!((BEHIND.taken().all, BEHIND.taken().behind), (2, 2));
        }
        assert!(started.elapsed() < soon, "{:?}", started.elapsed());
        // The calls come back: their threads end, and WMI is asked again.
        drop((first, second));
        while BEHIND.taken().behind > 0 {
            assert!(started.elapsed() < 2 * soon, "still counted");
            std::thread::sleep(Duration::from_millis(5));
        }
        // None of the fifty has begun, or still can: each of them is gone.
        drop(begun);
        assert_eq!(
            began.recv_timeout(soon),
            Err(RecvTimeoutError::Disconnected)
        );
        let got = wmi::within(&BEHIND, wmi::LIMIT, &|| false, || Ok(7));
        assert_eq!(got, Ok(7));
        // One that ends without an answer is an error, not a wait, and isn't counted.
        let got = wmi::within(
            &BEHIND,
            wmi::LIMIT,
            &|| false,
            || -> Result<u8, WmiError> { std::panic::resume_unwind(Box::new(())) },
        );
        assert_eq!(got, Err(WmiError::Failed(0x8000_FFFF_u32 as i32)));
        assert_eq!(BEHIND.taken().behind, 0);
    }

    /// Registry values become what they hold, by their type; a value too short for its type
    /// is nothing.
    #[test]
    fn registry_values_decode_by_type() {
        use mcl_sysinfo::cpu::RegValue;
        use windows_sys::Win32::System::Registry::{
            REG_BINARY, REG_DWORD, REG_LINK, REG_MULTI_SZ, REG_QWORD, REG_SZ,
        };
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        assert_eq!(
            reg_decode(REG_SZ, utf16("Pro\0junk")),
            Some(RegValue::Str("Pro".into()))
        );
        assert_eq!(
            reg_decode(REG_MULTI_SZ, utf16("C:\\pagefile.sys 0 0\0\0D:\\x\0\0")),
            Some(RegValue::Multi(vec![
                "C:\\pagefile.sys 0 0".into(),
                "D:\\x".into()
            ]))
        );
        assert_eq!(
            reg_decode(REG_DWORD, vec![1, 2, 0, 0]),
            Some(RegValue::Dword(0x201))
        );
        assert_eq!(reg_decode(REG_DWORD, vec![1, 2]), None);
        assert_eq!(
            reg_decode(REG_QWORD, 0x1_0000_0002u64.to_le_bytes().to_vec()),
            Some(RegValue::Qword(0x1_0000_0002))
        );
        assert_eq!(reg_decode(REG_QWORD, vec![0; 7]), None);
        assert_eq!(
            reg_decode(REG_BINARY, vec![9]),
            Some(RegValue::Binary(vec![9]))
        );
        assert_eq!(reg_decode(REG_LINK, vec![0; 4]), None);
        // An odd byte count and a list of thousands stay within bounds.
        assert_eq!(
            reg_decode(REG_SZ, vec![b'A', 0, b'B']),
            Some(RegValue::Str("A".into()))
        );
        let many = utf16(&"x\0".repeat(5000));
        assert!(
            matches!(reg_decode(REG_MULTI_SZ, many), Some(RegValue::Multi(v)) if v.len() == 256)
        );
    }

    /// Device properties are read only as the type they say they are.
    #[test]
    fn device_properties_decode_by_type() {
        use windows_sys::Win32::Devices::Properties::{
            DEVPROP_TYPE_STRING, DEVPROP_TYPE_STRING_LIST, DEVPROP_TYPE_UINT32,
        };
        let utf16 = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        assert_eq!(
            property_text(DEVPROP_TYPE_STRING, &utf16("NVIDIA\0")),
            Some("NVIDIA".into())
        );
        assert_eq!(property_text(DEVPROP_TYPE_STRING, &utf16(" \0")), None);
        assert_eq!(property_text(DEVPROP_TYPE_UINT32, &utf16("x\0")), None);
        assert_eq!(
            property_list(
                DEVPROP_TYPE_STRING_LIST,
                &utf16("PCI\\VEN_1\0PCI\\VEN_2\0\0")
            ),
            vec!["PCI\\VEN_1".to_string(), "PCI\\VEN_2".to_string()]
        );
        assert!(property_list(DEVPROP_TYPE_STRING, &utf16("a\0")).is_empty());
        assert_eq!(property_u32(DEVPROP_TYPE_UINT32, &[4, 0, 0, 0]), Some(4));
        assert_eq!(property_u32(DEVPROP_TYPE_UINT32, &[4, 0]), None);
        assert_eq!(property_u32(DEVPROP_TYPE_STRING, &[4, 0, 0, 0]), None);
    }

    /// This PC's readers answer without failing: the version, the firmware's tables, the PCI
    /// devices, memory and page files (read-only calls; WMI is tested above).
    #[test]
    fn this_pcs_readers_answer() {
        use mcl_sysinfo::board::BoardSystem;
        use mcl_sysinfo::os::OsSystem;
        use mcl_sysinfo::ram::RamSystem;
        let (major, _, build) = OsWin.version();
        assert!(major >= 6 && build >= 7600, "{major} {build}");
        assert!(OsWin.windows_dir().is_some());
        assert!(OsWin.local(OsWin.now()).is_some());
        assert!(RamWin.installed().is_some_and(|b| b > 0));
        let pci = BoardWin.pci_devices().expect("SetupAPI's PCI list");
        assert!(
            pci.iter().all(|d| d.instance.starts_with("PCI\\")),
            "{pci:?}"
        );
        assert!(live_perf().is_some_and(|p| p.processes > 0));
        let _ = live_page_files();
        // The rest of the Operating System page: a file's version, code pages, the power plan,
        // the firmware's tables answered (yes or no, never the key), the user's registry.
        let system = OsWin.system_dir().expect("the system folder");
        let kernel = OsWin
            .file_version(&format!(r"{system}\kernel32.dll"))
            .expect("kernel32's version");
        // Its major and minor numbers may be Windows' compatibility answer (6.2) for a program
        // without a manifest, as this test is; four numbers either way.
        assert_eq!(kernel.split('.').count(), 4, "{kernel}");
        assert_eq!(
            OsWin.file_version(&format!(r"{system}\no-such-file.dll")),
            None
        );
        let (ansi, oem) = OsWin.code_pages();
        assert!(ansi > 0 && oem > 0);
        assert!(OsWin.acpi_table(*b"MSDM").is_some());
        assert!(OsWin.power_plan().is_some());
        assert!(
            !OsWin
                .value_names(mcl_sysinfo::os::View::User, r"Control Panel\Desktop")
                .is_empty(),
            "the user's own registry"
        );
    }

    /// Windows Update's COM object: asked on threads of their own, its answer (or error)
    /// dropped after each thread's COM scope ended, as WMI's are (the COM-scope rule).
    #[test]
    fn windows_update_times_outlive_their_com_scope() {
        use mcl_sysinfo::os::OsSystem;
        for _ in 0..3 {
            let got = std::thread::spawn(|| OsWin.update_times())
                .join()
                .expect("no panic");
            match got {
                Ok(t) => {
                    if let Some(c) = t.checked {
                        assert!(c > 1_000_000_000, "{c}");
                    }
                }
                Err(e) => assert!(!e.why().is_empty()),
            }
        }
    }

    /// The service manager answers for a service that exists (the firewall's, on every
    /// Windows) and says nothing for one that doesn't.
    #[test]
    fn a_services_state_is_read_without_rights() {
        use mcl_sysinfo::os::OsSystem;
        assert!(OsWin.service_running("mpssvc").is_some());
        assert_eq!(OsWin.service_running("mcl-no-such-service"), None);
    }

    /// The power manager tells hibernation on every PC.
    #[test]
    fn hibernation_is_read_from_the_power_manager() {
        use mcl_sysinfo::os::OsSystem;
        assert!(OsWin.hibernation().is_some());
    }

    /// A program that waits for its input and shows nothing.
    fn waiting_program() -> std::process::Child {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap()
    }

    const DUMP: &str = "2026-11-01_04-12-09-crash";

    fn names_in(dir: &std::path::Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A dump has its `.dmp` name only once it is whole, never one that is taken; one cut short (the
    /// disk full half way: its file is closed) leaves nothing, with no one there to remove it.
    #[test]
    fn a_dump_has_its_name_only_once_it_is_whole() {
        use mcl_crash::dumpfile;
        use std::io::Write;
        let tmp = scratch();
        let dir = tmp.path();
        let (mut file, staged) = dumpfile::stage(dir, DUMP, DUMP_FILE).unwrap();
        file.write_all(b"half").unwrap();
        assert_eq!(names_in(dir), [format!("{DUMP}.dmp.part")]);
        drop(file);
        assert!(names_in(dir).is_empty(), "{:?}", names_in(dir));
        assert!(!staged.exists());

        for name in [format!("{DUMP}.dmp"), format!("{DUMP}-2.dmp")] {
            let (mut file, staged) = dumpfile::stage(dir, DUMP, DUMP_FILE).unwrap();
            file.write_all(name.as_bytes()).unwrap();
            let placed = dumpfile::place(file, &staged, DUMP_FILE).unwrap();
            assert_eq!(placed, dir.join(&name));
        }
        assert_eq!(
            names_in(dir),
            [format!("{DUMP}-2.dmp"), format!("{DUMP}.dmp")]
        );
        for name in names_in(dir) {
            assert_eq!(std::fs::read_to_string(dir.join(&name)).unwrap(), name);
        }
    }

    /// Where a dump's writer stops, and in which folder: `<where>;<folder>`.
    const STOP: &str = "MCL_TEST_DUMP_STOPS";

    /// The writer of [`a_writer_ended_in_the_middle_leaves_no_dump`], a process of its own: it says
    /// where it is, and waits there to be ended.
    #[test]
    #[ignore = "the program another test starts and ends"]
    fn a_dumps_writer_that_stops() {
        use mcl_crash::dumpfile::{self, ByHandle};
        use std::io::Write;
        fn stop() -> ! {
            println!("stopped here");
            loop {
                std::thread::park();
            }
        }
        let Ok(told) = std::env::var(STOP) else {
            return;
        };
        let (at, dir) = told.split_once(';').unwrap();
        let (mut file, staged) = dumpfile::stage(dir.as_ref(), DUMP, DUMP_FILE).unwrap();
        if at == "empty" {
            stop();
        }
        file.write_all(&[7; 100_000]).unwrap();
        if at == "half" {
            stop();
        }
        file.write_all(&[7; 100_000]).unwrap();
        if at == "whole" {
            stop();
        }
        // The last moment: no longer marked to go, not renamed yet.
        let by = ByHandle {
            rename: |_, _| stop(),
            ..DUMP_FILE
        };
        let _ = dumpfile::place(file, &staged, by);
    }

    /// A monitor ended while it writes a dump, early, late or at the very last moment, leaves no
    /// `.dmp`: Windows removes what it wrote, and the next monitor what little that misses.
    #[test]
    fn a_writer_ended_in_the_middle_leaves_no_dump() {
        use std::io::BufRead;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        for at in ["empty", "half", "whole", "last"] {
            let tmp = scratch();
            let dir = tmp.path();
            let mut writer = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "win32::tests::a_dumps_writer_that_stops"])
                .args(["--ignored", "--nocapture"])
                .env(STOP, format!("{at};{}", dir.display()))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap();
            let said = std::io::BufReader::new(writer.stdout.take().unwrap());
            let stopped = said
                .lines()
                .map_while(Result::ok)
                .any(|l| l.contains("stopped here"));
            let there = names_in(dir);
            writer.kill().unwrap();
            writer.wait().unwrap();
            assert!(stopped, "{at}: the writer ended by itself");
            let part = format!("{DUMP}.dmp.part");
            assert_eq!(there, [part.as_str()], "{at}");
            let left = names_in(dir);
            let expected: &[String] = if at == "last" { &[part] } else { &[] };
            assert_eq!(left, expected, "{at}");
            mcl_crash::dumpfile::sweep(dir);
            assert!(names_in(dir).is_empty(), "{at}: {:?}", names_in(dir));
        }
    }

    /// The monitor holds the process of the app's id only while the app has its end of the pipe open:
    /// closed, the app has ended, and the id may be another program's. When that process started, by
    /// the clock, says nothing (one younger than the monitor is held: a clock can be set back).
    #[test]
    fn the_monitor_holds_the_app_only_while_its_pipe_is_open() {
        use std::io::Write;
        use std::os::windows::io::AsHandle;
        let mut app = waiting_program();
        let (monitors_end, apps_end) = std::io::pipe().unwrap();
        let open = hold_while_open(app.id(), monitors_end.as_handle());
        drop(apps_end);
        let closed = hold_while_open(app.id(), monitors_end.as_handle());
        // Closed with something still in it: no proof that the app is there.
        let (monitors_end, mut apps_end) = std::io::pipe().unwrap();
        apps_end.write_all(b"x").unwrap();
        drop(apps_end);
        let full = hold_while_open(app.id(), monitors_end.as_handle());
        // Not a pipe at all: nothing is known of the app, and nothing more is said.
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let unknown = hold_while_open(app.id(), file.as_handle());
        app.kill().unwrap();
        app.wait().unwrap();
        assert!(open.is_ok(), "{open:?}");
        let why = closed.expect_err("held once the app had ended").to_string();
        assert!(why.contains("the app has ended"), "{why}");
        let why = full.expect_err("held with no proof").to_string();
        assert!(why.contains("isn't empty"), "{why}");
        let why = unknown.expect_err("held with no pipe").to_string();
        assert!(why.contains("can't be told"), "{why}");
        assert!(!why.contains("has ended"), "{why}");
    }

    /// When the process open as `h` started, in Windows' file time (100 ns units).
    fn started(h: std::os::windows::io::BorrowedHandle<'_>) -> std::io::Result<u64> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::GetProcessTimes;
        const NONE: FILETIME = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut made, mut ended, mut kernel, mut user) = (NONE, NONE, NONE, NONE);
        // SAFETY: an open handle with the right to ask; the four times outlive the call.
        let ok = unsafe {
            GetProcessTimes(
                h.as_raw_handle(),
                &mut made,
                &mut ended,
                &mut kernel,
                &mut user,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(u64::from(made.dwHighDateTime) << 32 | u64::from(made.dwLowDateTime))
    }

    /// An ended process held open keeps its id: opened by it again, it is still that process, and
    /// so is what each further try of a dump opens.
    #[test]
    fn a_held_process_keeps_its_id_after_its_end() {
        use std::os::windows::io::AsHandle;
        let mut app = waiting_program();
        let pid = app.id();
        let held = open_process(pid).unwrap();
        app.kill().unwrap();
        app.wait().unwrap();
        // The test's own handle too: only `held` keeps it now.
        drop(app);
        let again = open_process(pid).expect("the id was let go of");
        assert_eq!(
            started(again.as_handle()).unwrap(),
            started(held.as_handle()).unwrap()
        );
    }
}
