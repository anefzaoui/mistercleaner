//! Windows-only calls (the one module allowed `unsafe`): what the header's system line shows,
//! GDI text, the title bar's theme and Windows' app theme.
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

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
/// It also hears the session's end for the crash monitor ([`on_session_end`]): Windows asks
/// (`WM_QUERYENDSESSION`) before it logs off or shuts down, and says when that was called off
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
        WM_ENDSESSION if wp == 0 => session_ending(false),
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
static SESSION_END: std::sync::OnceLock<fn(bool)> = std::sync::OnceLock::new();

/// Tell `told` when Windows is about to end the session (log off, restart, shut down: `true`)
/// and when that was called off (`false`), from the main window's procedure. The crash monitor
/// then takes the app's end for the session's, not for an unexplained exit.
pub fn on_session_end(told: fn(bool)) {
    let _ = SESSION_END.set(told);
}

fn session_ending(ending: bool) {
    if let Some(told) = SESSION_END.get() {
        told(ending);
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

// ---- Read-only facts about the PC, for System Info. Nothing here writes. ----

/// What System Info shows. Every field is read from the registry or one system call.
pub struct Machine {
    pub os: String,
    pub cpu: String,
    pub ram: String,
    pub board: String,
    pub gpu: String,
    pub disks: Vec<String>,
    pub optical: Vec<String>,
}

pub fn machine() -> Machine {
    let (os, _) = system_lines();
    let cpu = reg_string(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
    .map(|c| clean_cpu_name(&c))
    .unwrap_or_default();
    let ram = ram_gb()
        .map(|g| format!("{:.1}GB", g.round()))
        .unwrap_or_default();
    let bios = r"HARDWARE\DESCRIPTION\System\BIOS";
    let board = [
        reg_string(bios, "BaseBoardManufacturer"),
        reg_string(bios, "BaseBoardProduct"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let gpu = reg_string(
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000",
        "DriverDesc",
    )
    .unwrap_or_default();
    // The disk driver lists its disks as device ids ("SCSI\Disk&Ven_X&Prod_MODEL\..."); the model
    // is the Prod_ part.
    let model = |id: &str| -> Option<String> {
        let p = id.split('&').find_map(|part| part.strip_prefix("Prod_"))?;
        let p = p.split('\\').next()?.replace('_', " ");
        Some(p.trim().to_string())
    };
    let disks = (0..16)
        .filter_map(|i| {
            reg_string(
                r"SYSTEM\CurrentControlSet\Services\disk\Enum",
                &i.to_string(),
            )
        })
        .filter_map(|id| model(&id))
        .collect();
    let optical = (0..8)
        .filter_map(|i| {
            reg_string(
                r"SYSTEM\CurrentControlSet\Services\cdrom\Enum",
                &i.to_string(),
            )
        })
        .filter_map(|id| model(&id))
        .collect();
    Machine {
        os,
        cpu,
        ram,
        board,
        gpu,
        disks,
        optical,
    }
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
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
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
        return Err(std::io::Error::last_os_error());
    }
    let result = make_dirs_with(dir, sd);
    // SAFETY: the descriptor allocated above, no longer used.
    unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    result
}

/// The missing folders of `dir` (topmost first), each made with the security descriptor `sd`.
fn make_dirs_with(
    dir: &std::path::Path,
    sd: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
    let missing: Vec<&std::path::Path> = dir
        .ancestors()
        .take_while(|p| !p.as_os_str().is_empty() && std::fs::symlink_metadata(p).is_err())
        .collect();
    for part in missing.into_iter().rev() {
        let path: Vec<u16> = part.as_os_str().encode_wide().chain(Some(0)).collect();
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        // SAFETY: a NUL-terminated path; `sa` and its descriptor outlive the call.
        if unsafe { CreateDirectoryW(path.as_ptr(), &sa) } == 0 {
            let e = std::io::Error::last_os_error();
            // Made in between (another start): left as it is.
            if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
                return Err(e);
            }
        }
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

/// The account's unelevated programs, as a token: a copy of this process's token in which the
/// Administrators only deny, with no privilege, no more than medium integrity and the account as
/// the owner of what it makes, as Windows gives the programs a user starts. `level`:
/// identification to check access with it, impersonation to act as it (tests).
fn user_programs_token(
    level: windows_sys::Win32::Security::SECURITY_IMPERSONATION_LEVEL,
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
    let mut raw = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle; `raw` receives a handle, owned right after.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut raw) }
        == 0
    {
        return None;
    }
    // SAFETY: a handle just opened, owned once.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let disable = SID_AND_ATTRIBUTES {
        Sid: admins.as_mut_ptr().cast(),
        Attributes: 0,
    };
    let mut raw = std::ptr::null_mut();
    // SAFETY: the process token; `disable` and the SID it points to outlive the call.
    let made = unsafe {
        CreateRestrictedToken(
            std::os::windows::io::AsRawHandle::as_raw_handle(&process),
            DISABLE_MAX_PRIVILEGE,
            1,
            &disable,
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
    let user = Token::open()?.info(windows_sys::Win32::Security::TokenUser)?;
    // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start; its SID points into
    // the same buffer, alive until the end.
    let owner = windows_sys::Win32::Security::TOKEN_OWNER {
        Owner: unsafe { &*(user.as_ptr() as *const windows_sys::Win32::Security::TOKEN_USER) }
            .User
            .Sid,
    };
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
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, OPEN_EXISTING, READ_CONTROL,
    };
    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; the handle is owned right after.
    let h = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            READ_CONTROL | FILE_READ_ATTRIBUTES | more,
            share,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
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

/// The owner of the entry open as `h`, as a SID.
fn owner_of(h: &std::os::windows::io::OwnedHandle) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::OWNER_SECURITY_INFORMATION;
    let mut owner = std::ptr::null_mut();
    let mut sd = std::ptr::null_mut();
    // SAFETY: an open handle; `owner` points into `sd`, LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            SE_FILE_OBJECT,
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
    let token = user_programs_token(SecurityIdentification)?;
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
/// place). A profile moved to another disk by an administrator, and Windows' own links, are such
/// links; a link an administrator made in the user's own folders isn't. False when it can't be
/// told.
pub fn link_kept_by_admin(path: &std::path::Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD;
    let Ok(link) = open_entry(path, SHARE_ALL) else {
        return false;
    };
    if !owner_of(&link).is_some_and(|o| ADMIN_OWNERS.contains(&o.as_str())) {
        return false;
    }
    if user_programs_rights(&link).is_none_or(|r| r & CHANGE_RIGHTS != 0) {
        return false;
    }
    match path.parent().filter(|p| !p.as_os_str().is_empty()) {
        Some(parent) => open_entry(parent, SHARE_ALL)
            .ok()
            .and_then(|h| user_programs_rights(&h))
            .is_some_and(|r| r & FILE_DELETE_CHILD == 0),
        None => true,
    }
}

/// The folders this copy holds ([`hold_dir`]), open until it ends.
static HELD: std::sync::Mutex<Vec<std::os::windows::io::OwnedHandle>> =
    std::sync::Mutex::new(Vec::new());

/// mcl-ipc's folder hold (`set_folder_hold`, startup.rs): the folder `dir` checked and held open
/// until the app ends ([`hold`]: it can't be renamed, removed or replaced meanwhile, nor a folder
/// above it moved), and the path to use for it from now on.
pub fn hold_dir(dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let (handle, path) = hold(dir, is_elevated() != Some(false))?;
    HELD.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(handle);
    Ok(path)
}

/// The folder `dir`, opened (to list it) so that no one can rename or remove it while the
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
/// in words for the log.
fn hold(
    dir: &std::path::Path,
    elevated: bool,
) -> Result<(std::os::windows::io::OwnedHandle, std::path::PathBuf), String> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let refused = |why: &str| format!("{} {why}: not used", dir.display());
    let h = open_entry_for(dir, FILE_LIST_DIRECTORY, FILE_SHARE_READ | FILE_SHARE_WRITE)
        .map_err(|e| refused(&not_opened(&e)))?;
    plain_folder(&h).map_err(|why| refused(&why))?;
    if elevated {
        kept_from_user_programs(&h).map_err(|n| refused(n.why()))?;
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
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FileRenameInfo, SetFileInformationByHandle,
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
    let here = final_path_as(h, windows_sys::Win32::Storage::FileSystem::VOLUME_NAME_DOS)?;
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
/// change it ([`set_aside`]); its path now.
pub fn set_aside_dir(dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    set_aside(dir, is_elevated() == Some(true))
}

/// The folder `dir`, renamed `<name>.refused-<n>` in the folder it is in (the first `n` from 1
/// that is free), when this copy is `elevated` and the folder, checked through the very handle it
/// is renamed by, is a plain folder (not a link, not a file) that is refused only for who made it
/// or who can change it ([`NotKept::judged`]: never one whose owner or rule can't be read), and
/// neither it nor a folder above it is a link an administrator doesn't keep. Its new path; else
/// why it was left as it is, in words for the log. Nothing in it is read, moved or removed.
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
fn set_aside(dir: &std::path::Path, elevated: bool) -> Result<std::path::PathBuf, String> {
    set_aside_with(dir, elevated, || {})
}

/// [`set_aside`], with `opened` called once the folder is open (tests: a link taken away then).
fn set_aside_with(
    dir: &std::path::Path,
    elevated: bool,
    opened: impl FnOnce(),
) -> Result<std::path::PathBuf, String> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS};
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_LIST_DIRECTORY, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let left = |why: &str| format!("{} {why}: not set aside", dir.display());
    if !elevated {
        return Err(left("is judged only by an elevated copy"));
    }
    let name = dir.file_name().ok_or_else(|| left("has no name"))?;
    let h = open_entry_for(
        dir,
        DELETE | FILE_LIST_DIRECTORY,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
    .map_err(|e| left(&format!("can't be opened to be renamed ({e})")))?;
    opened();
    plain_folder(&h).map_err(|why| left(&why))?;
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
    for n in 1..=SET_ASIDE_NAMES {
        let mut new = name.to_os_string();
        new.push(format!(".refused-{n}"));
        match rename_in_place(&h, &new) {
            Ok(()) => return Ok(final_path(&h).unwrap_or_else(|_| dir.with_file_name(&new))),
            Err(e)
                if [ERROR_ALREADY_EXISTS, ERROR_FILE_EXISTS]
                    .map(|c| Some(c as i32))
                    .contains(&e.raw_os_error()) => {}
            Err(e) => return Err(left(&format!("can't be renamed ({e})"))),
        }
    }
    Err(left(&format!(
        "can't be renamed: every name from .refused-1 to .refused-{SET_ASIDE_NAMES} is taken"
    )))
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

/// Why a folder couldn't be opened to be held, in words for the log. Open in another program
/// that doesn't share it (Windows' sharing violation): said as such, as it is no fault of the
/// folder's and passes once that program lets go (one of the account's own programs can do it,
/// while Mister Cleaner isn't running, to keep it from its folder).
fn not_opened(e: &std::io::Error) -> String {
    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
        format!(
            "is open in another program that doesn't let it be shared ({e}; it can be held again \
             once that program lets go of it)"
        )
    } else {
        format!("can't be held open ({e})")
    }
}

/// Whether the entry open as `h` is a plain folder: not a link (a junction, symbolic link or
/// mount point) nor a file; else why not, in words for the log.
fn plain_folder(h: &std::os::windows::io::OwnedHandle) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` outlives the call.
    if unsafe { GetFileInformationByHandle(h.as_raw_handle(), &mut info) } == 0 {
        let e = std::io::Error::last_os_error();
        return Err(format!("can't be looked at ({e})"));
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("is a link (a junction, symbolic link or mount point)".into());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err("is not a folder".into());
    }
    Ok(())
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
fn as_unelevated<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Security::{RevertToSelf, SecurityImpersonation};
    use windows_sys::Win32::System::Threading::SetThreadToken;
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let token = user_programs_token(SecurityImpersonation).expect("the token");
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

/// Give `dir` the owner `sid` (SDDL SID string) and the rule `dacl` (SDDL, `D:...`; empty: the
/// rule is left as it is), as an administrator who restores files may: on a thread of its own,
/// with the right to restore enabled there only (an elevated run's; tests).
#[cfg(test)]
fn set_owner_restoring(dir: &std::path::Path, sid: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, SE_FILE_OBJECT, SetNamedSecurityInfoW,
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
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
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
                let mut owner = std::ptr::null_mut();
                // SAFETY: a NUL-terminated SID string; `owner` is LocalAlloc'd, freed below.
                let result =
                    if unsafe { ConvertStringSidToSidW(sid_text.as_ptr(), &mut owner) } == 0 {
                        Err(last())
                    } else {
                        // SAFETY: a NUL-terminated path and a valid SID; only the owner is set.
                        let r = unsafe {
                            SetNamedSecurityInfoW(
                                path.as_ptr(),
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
                    };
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

impl mcl_cleaners::RegistryView for LiveRegistry {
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

/// [`open_as_desktop`]'s COM calls, on the calling thread (made for them).
fn desktop_shell_execute(target: &windows::core::BSTR) -> windows::core::Result<()> {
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
/// interface `f` used is released by then.
fn with_com<T>(f: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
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
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
    let _com = Com;
    f()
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let tmp = tempfile::tempdir().unwrap();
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
        // Already there: left alone (the temporary folder keeps what it inherits).
        let before = folder_rule(tmp.path()).unwrap();
        make_private_dir(tmp.path()).unwrap();
        assert_eq!(folder_rule(tmp.path()).unwrap(), before);
        assert!(!before.starts_with("D:P"), "{before}");
    }

    /// The rule of an elevated copy's folders: the account's unelevated programs (a token without
    /// the Administrators, as Windows gives them) read in them but can't add, change or remove
    /// anything, nor rewrite the rule. The same programs can write in a folder with the rule of a
    /// copy that isn't elevated (the test's own check).
    #[test]
    fn folders_of_an_elevated_copy_are_read_only_to_the_users_other_programs() {
        let tmp = tempfile::tempdir().unwrap();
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

    /// A link is passed only when an administrator made it and keeps it: a junction made in a
    /// folder of the account's own (the temporary folder) is refused, whether the account's
    /// programs made it (a run that isn't elevated: they own it) or an administrator did (CI runs
    /// elevated: the Administrators own it, but the folder lets the account's programs move it
    /// away and put another in its place). Windows' own `All Users` link, in the folder of
    /// accounts' folders, is the system's and kept from them: passed.
    #[test]
    fn links_an_administrator_keeps() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        junction(&link, &target);
        let owner = link_owner(&link).expect("the link's own owner");
        if is_elevated() == Some(false) {
            assert_eq!(owner, user_sid().unwrap());
        }
        assert!(!link_kept_by_admin(&link), "owner {owner}");
        // Why, in an elevated run too: the account's programs may remove what the folder holds.
        let folder = open_entry(tmp.path(), SHARE_ALL).unwrap();
        let rights = user_programs_rights(&folder).unwrap();
        assert_ne!(
            rights & windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD,
            0
        );
        // The link, not where it points: the target is a plain folder of this account's.
        assert_eq!(link_owner(&target), link_owner(&link));
        // Windows' own: `All Users` in the folder of accounts' folders, to ProgramData.
        let windows = std::path::PathBuf::from(std::env::var("SystemDrive").unwrap() + "\\")
            .join("Users")
            .join("All Users");
        assert!(link_kept_by_admin(&windows), "{:?}", link_owner(&windows));
    }

    /// A junction at `link` to `target`, made as `mklink /J` does.
    fn junction(link: &std::path::Path, target: &std::path::Path) {
        let made = std::process::Command::new("cmd")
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
        let tmp = tempfile::tempdir().unwrap();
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

    /// What is held: a folder, never a link or a file; through a link on the way, the folder's
    /// own path. When elevated, only a folder the account's unelevated programs neither made nor
    /// can change: one they made beforehand (or a plain one in their folders) is refused, the one
    /// an elevated copy makes is taken (in an elevated run: CI), and Windows' own folder passes
    /// the same check.
    #[test]
    fn an_elevated_copy_holds_only_a_folder_kept_from_user_programs() {
        let tmp = tempfile::tempdir().unwrap();
        // Theirs: made by one of the account's unelevated programs, waiting for the app.
        let theirs = tmp.path().join("theirs");
        as_unelevated(|| std::fs::create_dir(&theirs).expect("their folder"));
        assert_eq!(link_owner(&theirs), user_sid());
        let why = hold(&theirs, true).unwrap_err();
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
                assert!(why.contains("wasn't elevated"), "{why}");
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
        junction(&link, &target);
        let why = hold(&link, false).unwrap_err();
        assert!(why.contains("is a link"), "{why}");
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let why = hold(&file, false).unwrap_err();
        assert!(why.contains("is not a folder"), "{why}");
        // Through the link: the folder's own path, the link left out.
        let (_, path) = hold(&link.join("sub"), false).unwrap();
        assert_eq!(path, canonical(&target.join("sub")));
    }

    /// One of the account's own programs holding the folder open, sharing nothing (while the app
    /// isn't running): the hold fails, and the log says so in words, not by a number alone; once
    /// it lets go, the folder is held again.
    #[test]
    fn a_folder_open_elsewhere_without_sharing_is_said_so() {
        use windows_sys::Win32::Storage::FileSystem::FILE_LIST_DIRECTORY;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("MisterCleaner");
        std::fs::create_dir(&dir).unwrap();
        let theirs = as_unelevated(|| {
            open_entry_for(&dir, FILE_LIST_DIRECTORY, 0).expect("opened by their program")
        });
        let why = hold(&dir, false).unwrap_err();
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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

    /// A folder the Administrators own but whose rule lets the account's programs change it is
    /// set aside too; the app's own, made by an elevated copy, never. Elevated runs only (CI): a
    /// run that isn't elevated can neither give the Administrators a folder nor make the app's.
    #[test]
    fn an_elevated_copy_sets_aside_a_folder_they_can_change_but_never_its_own() {
        if is_elevated() != Some(true) {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Roaming").join("MisterCleaner");
        std::fs::create_dir(tmp.path().join("Roaming")).unwrap();
        as_unelevated(|| {
            std::fs::create_dir(&dir).expect("their folder");
            std::fs::write(dir.join("settings.json"), b"{}").expect("their file");
        });
        let why = hold(&dir, true).unwrap_err();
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
        let tmp = tempfile::tempdir().unwrap();
        let backups = tmp.path().join("MisterCleaner").join("backups");
        as_unelevated(|| std::fs::create_dir_all(&backups).expect("their folder"));
        let held = |d: &std::path::Path| hold(d, true).map(|(_, path)| path);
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
        let tmp = tempfile::tempdir().unwrap();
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
        let taken_away = std::cell::Cell::new(false);
        let why = set_aside_with(&dir, true, || {
            std::fs::remove_dir(&roaming).unwrap();
            taken_away.set(true);
        })
        .unwrap_err();
        // A run that isn't elevated can't even open it to rename it (its folder lets this account
        // only read): the link is taken away here instead.
        if !taken_away.get() {
            assert!(!elevated, "{why}");
            std::fs::remove_dir(&roaming).unwrap();
        }
        if elevated {
            assert!(taken_away.get());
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
        let tmp = tempfile::tempdir().unwrap();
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
        let tmp = tempfile::tempdir().unwrap();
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
}
