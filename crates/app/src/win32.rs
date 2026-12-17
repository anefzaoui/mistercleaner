//! Windows-only calls (the one module allowed `unsafe`): what the header's system line shows.
#![allow(unsafe_code)]

use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A REG_SZ value under HKEY_LOCAL_MACHINE, if present.
fn reg_string(key: &str, value: &str) -> Option<String> {
    let (k, v) = (wide(key), wide(value));
    let mut buf = vec![0u16; 512];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: k and v are NUL-terminated; buf is `len` bytes long and outlives the call.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE as HKEY,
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
/// cell's height and ascent.
pub struct GdiText {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub pad: i32,
    pub advance: i32,
    pub ascent: i32,
}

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
        let w = (sz.cx + 2 * GDI_PAD).max(1);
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
            TextOutW(dc, GDI_PAD, 0, t.as_ptr(), t.len() as i32);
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
            pad: GDI_PAD,
            advance: sz.cx,
            ascent: tm.tmAscent,
        }
    }
}

/// Keeps a window's title bar light (Windows 10 1809+ and 11 draw it dark when the system is in
/// dark mode), as the reference's. Older Windows ignores the attribute.
pub fn light_title_bar(h: &impl raw_window_handle::HasWindowHandle) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Ok(handle) = h.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(w) = handle.as_raw() else {
        return;
    };
    let off: i32 = 0;
    // SAFETY: the handle is the live window's; the value is a 4-byte BOOL.
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20; 19 on Windows 10 before 20H1).
        for attr in [20u32, 19] {
            DwmSetWindowAttribute(w.hwnd.get() as _, attr, (&off as *const i32).cast(), 4);
        }
    }
}

// ---- Read-only facts about the PC, for Defrag and System Info. Nothing here writes. ----

/// One drive with a letter: what Defrag's drive list shows.
pub struct Drive {
    pub letter: char,
    pub label: String,
    pub fs: String,
    /// "Fixed", "Removable", "Network", "CD/DVD" or "Other".
    pub kind: &'static str,
    pub total: u64,
    pub free: u64,
}

pub fn drives() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    let mut out = Vec::new();
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = wide(&format!("{letter}:\\"));
        // SAFETY: root is NUL-terminated.
        let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
            2 => "Removable",
            3 => "Fixed",
            4 => "Network",
            5 => "CD/DVD",
            _ => "Other",
        };
        if kind == "Network" || kind == "Other" {
            continue;
        }
        let mut name = [0u16; 261];
        let mut fs = [0u16; 261];
        // SAFETY: buffers are as long as the lengths given; a drive without a disc just fails.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        } != 0;
        let (mut total, mut free) = (0u64, 0u64);
        if ok {
            // SAFETY: out pointers to u64s that live through the call.
            unsafe {
                GetDiskFreeSpaceExW(root.as_ptr(), std::ptr::null_mut(), &mut total, &mut free)
            };
        }
        let cut = |b: &[u16]| {
            String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())])
        };
        out.push(Drive {
            letter,
            label: cut(&name),
            fs: cut(&fs),
            kind,
            total,
            free,
        });
    }
    out
}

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
