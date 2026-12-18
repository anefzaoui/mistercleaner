//! Windows-only calls (the one module allowed `unsafe`): what the header's system line shows,
//! GDI text, the title bar's theme and Windows' app theme, and System Info's readers (the
//! traits of mcl-sysinfo, answered here).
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
    use mcl_sysinfo::cpu::RegValue;
    use windows_sys::Win32::System::Registry::{
        REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_SZ, RRF_NOEXPAND, RRF_RT_ANY,
    };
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
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let w: Vec<u16> = buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| u16::from_le_bytes(c))
                .take_while(|&c| c != 0)
                .collect();
            Some(RegValue::Str(String::from_utf16_lossy(&w)))
        }
        REG_DWORD if buf.len() >= 4 => Some(RegValue::Dword(u32::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3],
        ]))),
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

/// An item's own icon (#87), as Device Manager shows it, `px` pixels square, as RGBA rows (width,
/// height, bytes). `key` is an mcl-sysinfo icon key: `device:<instance id>` or `class:<guid>`.
/// Slow enough to stay off the UI thread. Every call exists on Windows 7 SP1.
pub fn device_icon(key: &str, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiCreateDeviceInfoList, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiLoadClassIcon, SetupDiLoadDeviceIcon,
        SetupDiOpenDeviceInfoW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
    use windows_sys::core::GUID;
    const INVALID: isize = -1;
    let new_data = || {
        // SAFETY: SP_DEVINFO_DATA is plain data; all-zero is a valid value.
        let mut d: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
        d
    };
    let mut icon: HICON = std::ptr::null_mut();
    if let Some(id) = key.strip_prefix("device:") {
        let w = wide(id);
        // SAFETY: an empty set of no class, destroyed below.
        let set = unsafe { SetupDiCreateDeviceInfoList(std::ptr::null(), std::ptr::null_mut()) };
        if set == INVALID {
            return None;
        }
        let mut d = new_data();
        // SAFETY: `w` ends with a NUL; `d` is sized; `icon` receives a handle destroyed below.
        unsafe {
            if SetupDiOpenDeviceInfoW(set, w.as_ptr(), std::ptr::null_mut(), 0, &mut d) != 0 {
                SetupDiLoadDeviceIcon(set, &d, px, px, 0, &mut icon);
            }
            SetupDiDestroyDeviceInfoList(set);
        }
    } else if let Some(root) = key.strip_prefix("volume:") {
        // A drive letter's own icon, as Explorer shows it.
        use windows_sys::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGetFileInfoW};
        const SHGFI_SMALLICON: u32 = 1;
        let w = wide(root);
        // SAFETY: SHFILEINFOW is plain data; all-zero is a valid value.
        let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
        // SAFETY: the shell wants COM on this (reader) thread, undone below; `w` ends with a
        // NUL; `info` is sized and receives an icon destroyed below.
        unsafe {
            let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
            let small = if px <= 24 { SHGFI_SMALLICON } else { 0 };
            SHGetFileInfoW(
                w.as_ptr(),
                0,
                &mut info,
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | small,
            );
            if com {
                CoUninitialize();
            }
        }
        icon = info.hIcon;
    } else if let Some(g) = key.strip_prefix("class:") {
        let guid = GUID::from_u128(u128::from_str_radix(&g.replace('-', ""), 16).ok()?);
        // The class's first present device gives the class's icon at the size asked.
        // SAFETY: a valid GUID; the set is destroyed below.
        let set = unsafe {
            SetupDiGetClassDevsW(&guid, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT)
        };
        if set != INVALID {
            let mut d = new_data();
            // SAFETY: `d` is sized; `icon` receives a handle destroyed below.
            unsafe {
                if SetupDiEnumDeviceInfo(set, 0, &mut d) != 0 {
                    SetupDiLoadDeviceIcon(set, &d, px, px, 0, &mut icon);
                }
                SetupDiDestroyDeviceInfoList(set);
            }
        }
        if icon.is_null() {
            // No such device here: the class's own icon, at the system's icon size.
            // SAFETY: a valid GUID; `icon` receives a handle destroyed below.
            unsafe { SetupDiLoadClassIcon(&guid, &mut icon, std::ptr::null_mut()) };
        }
    }
    if icon.is_null() {
        return None;
    }
    let out = icon_rgba(icon);
    // SAFETY: the icon was made for us above.
    unsafe { DestroyIcon(icon) };
    out
}

/// An icon's pixels as RGBA rows: its colour bitmap with its alpha, or with its mask for an icon
/// without alpha. A monochrome icon gives `None`.
fn icon_rgba(
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(u32, u32, Vec<u8>)> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        DeleteObject, GetDIBits, GetObjectW, HBITMAP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};
    // SAFETY: ICONINFO is plain data; all-zero is a valid value.
    let mut ii: ICONINFO = unsafe { std::mem::zeroed() };
    // SAFETY: a valid icon; the bitmaps it gives are deleted below.
    if unsafe { GetIconInfo(icon, &mut ii) } == 0 {
        return None;
    }
    // A bitmap's pixels as top-down 32-bit BGRA rows.
    let read = |bmp: HBITMAP, w: i32, h: i32| -> Option<Vec<u8>> {
        // SAFETY: BITMAPINFO is plain data; all-zero is a valid value.
        let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        // SAFETY: a memory DC, deleted below; `buf` holds `h` rows of `w` 32-bit pixels.
        let n = unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let n = GetDIBits(
                dc,
                bmp,
                0,
                h as u32,
                buf.as_mut_ptr().cast(),
                &mut bi,
                DIB_RGB_COLORS,
            );
            DeleteDC(dc);
            n
        };
        (n == h).then_some(buf)
    };
    let mut out = None;
    if !ii.hbmColor.is_null() {
        // SAFETY: BITMAP is plain data; all-zero is a valid value.
        let mut bm: BITMAP = unsafe { std::mem::zeroed() };
        // SAFETY: `bm` is a BITMAP of the size given.
        let got = unsafe {
            GetObjectW(
                ii.hbmColor,
                std::mem::size_of::<BITMAP>() as i32,
                (&mut bm as *mut BITMAP).cast(),
            )
        };
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if got != 0
            && w > 0
            && h > 0
            && let Some(mut px) = read(ii.hbmColor, w, h)
        {
            let has_alpha = px.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
            let mask = if has_alpha {
                None
            } else {
                read(ii.hbmMask, w, h)
            };
            for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                p.swap(0, 2);
                if !has_alpha {
                    // The mask is white where the icon is see-through.
                    let clear = mask.as_ref().is_some_and(|m| m[i * 4] != 0);
                    p[3] = if clear { 0 } else { 255 };
                }
            }
            out = Some((w as u32, h as u32, px));
        }
    }
    // SAFETY: the bitmaps GetIconInfo made for us.
    unsafe {
        DeleteObject(ii.hbmColor);
        DeleteObject(ii.hbmMask);
    }
    out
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

/// Each drive letter on a fixed disk, with its size and free space.
fn live_volumes() -> Vec<mcl_sysinfo::live::Volume> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };
    const DRIVE_FIXED: u32 = 3;
    let mut buf = [0u16; 512];
    // SAFETY: `buf` holds 512 characters.
    let n = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    if n == 0 || n > buf.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for root in buf[..n].split(|&c| c == 0).filter(|r| !r.is_empty()) {
        let mut w = root.to_vec();
        w.push(0);
        // SAFETY: `w` is NUL-terminated.
        if unsafe { GetDriveTypeW(w.as_ptr()) } != DRIVE_FIXED {
            continue;
        }
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: `w` is NUL-terminated; the three numbers are written.
        if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
            continue;
        }
        let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
        // SAFETY: both buffers hold 261 characters; the other outputs are optional.
        let ok = unsafe {
            GetVolumeInformationW(
                w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        } != 0;
        let text = |b: &[u16]| {
            let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            String::from_utf16_lossy(&b[..end])
        };
        let letter = String::from_utf16_lossy(root)
            .trim_end_matches('\\')
            .to_string();
        out.push(mcl_sysinfo::live::Volume {
            letter,
            label: if ok { text(&label) } else { String::new() },
            file_system: if ok { text(&fs) } else { String::new() },
            total,
            free,
        });
    }
    out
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
            last: None,
        }
    }

    /// One sample. The counters' rates need two: the first sample has no loads or clocks.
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
            volumes: live_volumes(),
            battery: live_battery(),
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
            out.push(mcl_sysinfo::live::Net {
                alias: text(&r.Alias),
                description,
                link_bps: r.ReceiveLinkSpeed.max(r.TransmitLinkSpeed),
                receive,
                send,
            });
        }
        // SAFETY: the table GetIfTable2 made.
        unsafe { FreeMibTable(table.cast()) };
        self.nets = seen;
        out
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
        SHGetFileInfoW, SHGetStockIconInfo, SHSTOCKICONINFO, SIIGBF_ICONONLY,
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

    fn until_nul(buf: &[u16]) -> String {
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

    /// COM on this thread (the shell's calls need it), started once per thread by the first
    /// call that needs it and ended when the thread ends: the loader's thread starts it once, not
    /// at every icon.
    struct Com(bool);
    impl Com {
        fn init() -> Com {
            // SAFETY: no reserved pointer; a thread that has COM already answers S_FALSE (counted,
            // so undone below) or RPC_E_CHANGED_MODE (not counted, nothing to undo).
            let hr = unsafe {
                CoInitializeEx(
                    null(),
                    (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
                )
            };
            Com(hr >= 0)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: balances this guard's own successful CoInitializeEx, on the same thread
                // (a thread-local's destructor runs on its thread).
                unsafe { CoUninitialize() };
            }
        }
    }

    thread_local! {
        static COM: Com = Com::init();
    }

    /// COM on the calling thread, from now until the thread ends.
    fn com() {
        COM.with(|_| ());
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
        com();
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
        com();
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
        let file = until_nul(&fi.szDisplayName);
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
        let file = until_nul(&s.szPath);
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
    struct DevList(HDEVINFO);
    impl Drop for DevList {
        fn drop(&mut self) {
            // SAFETY: the set is ours and used no more.
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    fn dev_list(set: HDEVINFO) -> Option<DevList> {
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
        let class = Some(guid_u128(&d.ClassGuid)).filter(|&c| c != 0);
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
    fn late(name: &CStr) -> Option<unsafe extern "system" fn() -> isize> {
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
            SIID_DRIVEFIXED, SIID_FOLDER, SIID_PRINTER, SIID_RECYCLER, SIID_RECYCLERFULL,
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

        #[test]
        fn the_stock_numbers_appicons_uses_are_windows_own() {
            use crate::appicons::Stock;
            assert_eq!(Stock::RecycleBin.siid(), SIID_RECYCLER);
            assert_eq!(Stock::RecycleBinFull.siid(), SIID_RECYCLERFULL);
            assert_eq!(Stock::Folder.siid(), SIID_FOLDER);
            assert_eq!(Stock::DriveFixed.siid(), SIID_DRIVEFIXED);
            assert_eq!(Stock::Printer.siid(), SIID_PRINTER);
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
