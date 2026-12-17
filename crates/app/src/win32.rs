//! Windows-only calls (the one module allowed `unsafe`): what the header's system line shows,
//! GDI text, the title bar's theme and Windows' app theme.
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

/// Draws a window's title bar dark or light, as the app's theme (Windows 10 1809+ and 11; older
/// Windows has no dark title bar and ignores the attribute).
pub fn title_bar(h: &impl raw_window_handle::HasWindowHandle, dark: bool) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    let Ok(handle) = h.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(w) = handle.as_raw() else {
        return;
    };
    let on: i32 = i32::from(dark);
    // SAFETY: the handle is the live window's; the value is a 4-byte BOOL.
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20; 19 on Windows 10 before 20H1).
        for attr in [20u32, 19] {
            DwmSetWindowAttribute(w.hwnd.get() as _, attr, (&on as *const i32).cast(), 4);
        }
    }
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
///   read, they can't change, empty or replace the folder (a link put in its place, ipc.json
///   rewritten, a file swapped). The owner's own rights, which would let them rewrite the rule,
///   are cut to reading as well (`OW`, the owner's entry).
/// - not elevated (development and test copies): full control, as nothing more is MCL's then.
fn private_rule(sid: &str, elevated: bool) -> String {
    if elevated {
        format!("D:P(A;OICI;FRFX;;;{sid})(A;OICI;FRFX;;;OW)(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
    } else {
        format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
    }
}

/// mcl-ipc's folder maker (`set_folder_maker`, startup.rs): `dir` and each missing folder above it,
/// made with [`private_rule`] for how this copy runs. A folder that is there already, in any
/// form, is left as it is (a link among them is mcl-ipc's to refuse, checked after).
pub fn make_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    make_private_dir_as(dir, is_elevated() == Some(true))
}

/// [`make_private_dir`] with the rule for an `elevated` copy or not.
fn make_private_dir_as(dir: &std::path::Path, elevated: bool) -> std::io::Result<()> {
    let sid = user_sid().ok_or_else(|| std::io::Error::other("this account's SID wasn't given"))?;
    make_dirs_ruled(dir, &private_rule(&sid, elevated))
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

/// mcl-ipc's link check (`trust::set_link_check`, startup.rs): whether the link at `path` (a
/// junction, symbolic link or mount point; the link itself, not where it points) is owned by the
/// Administrators, the system or TrustedInstaller. An unelevated program can't give what it makes
/// such an owner, so such a link was made by an administrator or by Windows (a profile moved to
/// another disk, Windows' own links). False when its owner can't be read.
pub fn link_made_by_admin(path: &std::path::Path) -> bool {
    link_owner(path).is_some_and(|owner| ADMIN_OWNERS.contains(&owner.as_str()))
}

/// The owners [`link_made_by_admin`] takes: the Administrators, the system, TrustedInstaller.
const ADMIN_OWNERS: [&str; 3] = [
    "S-1-5-32-544",
    "S-1-5-18",
    "S-1-5-80-956008885-3418522649-1831038044-1858292724-2181434445",
];

/// The owner of the file or folder at `path` itself (a link is not followed), as a SID.
fn link_owner(path: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::OWNER_SECURITY_INFORMATION;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL,
    };
    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated path; the handle is closed below.
    let h = unsafe {
        CreateFileW(
            wide_path.as_ptr(),
            READ_CONTROL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut owner = std::ptr::null_mut();
    let mut sd = std::ptr::null_mut();
    // SAFETY: an open handle; `owner` points into `sd`, LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    // SAFETY: the handle opened above, closed once.
    unsafe { CloseHandle(h) };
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

/// `f` run on a thread of its own as one of this account's unelevated programs: with a copy of
/// this process's token in which the Administrators only deny and no privilege is left.
#[cfg(test)]
fn as_unelevated<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE, DuplicateToken,
        RevertToSelf, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, SecurityImpersonation,
        TOKEN_DUPLICATE, TOKEN_QUERY, WinBuiltinAdministratorsSid,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcessToken, SetThreadToken,
    };
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let mut process = std::ptr::null_mut();
                let mut restricted = std::ptr::null_mut();
                let mut thread = std::ptr::null_mut();
                let mut admins = [0u64; (SECURITY_MAX_SID_SIZE as usize).div_ceil(8)];
                let mut len = SECURITY_MAX_SID_SIZE;
                // SAFETY: plain calls with valid out-pointers; `admins` holds the largest SID and
                // outlives `disable`; each handle is closed below.
                unsafe {
                    assert_ne!(
                        OpenProcessToken(
                            GetCurrentProcess(),
                            TOKEN_DUPLICATE | TOKEN_QUERY,
                            &mut process
                        ),
                        0
                    );
                    assert_ne!(
                        CreateWellKnownSid(
                            WinBuiltinAdministratorsSid,
                            std::ptr::null_mut(),
                            admins.as_mut_ptr().cast(),
                            &mut len,
                        ),
                        0
                    );
                    let disable = SID_AND_ATTRIBUTES {
                        Sid: admins.as_mut_ptr().cast(),
                        Attributes: 0,
                    };
                    assert_ne!(
                        CreateRestrictedToken(
                            process,
                            DISABLE_MAX_PRIVILEGE,
                            1,
                            &disable,
                            0,
                            std::ptr::null(),
                            0,
                            std::ptr::null(),
                            &mut restricted,
                        ),
                        0
                    );
                    assert_ne!(
                        DuplicateToken(restricted, SecurityImpersonation, &mut thread),
                        0
                    );
                    assert_ne!(SetThreadToken(std::ptr::null(), thread), 0);
                }
                let out = f();
                // SAFETY: back to the process's token; the handles opened above, closed once.
                unsafe {
                    RevertToSelf();
                    CloseHandle(thread);
                    CloseHandle(restricted);
                    CloseHandle(process);
                }
                out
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

#[cfg(test)]
mod tests {
    use super::*;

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

    /// The owner of a link the test makes is this account (an unelevated run), which isn't taken
    /// as an administrator's; Windows' own links are.
    #[test]
    fn links_an_administrator_made() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        std::fs::create_dir(&target).unwrap();
        let link = tmp.path().join("link");
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(made);
        let owner = link_owner(&link).expect("the link's own owner");
        if is_elevated() == Some(false) {
            assert_eq!(owner, user_sid().unwrap());
            assert!(!link_made_by_admin(&link));
        } else {
            // An elevated run's links are owned by the Administrators (or the account).
            assert_eq!(
                link_made_by_admin(&link),
                ADMIN_OWNERS.contains(&owner.as_str())
            );
        }
        // The link, not where it points: the target is a plain folder of this account's.
        assert_eq!(link_owner(&target), link_owner(&link));
        // Windows' own: `All Users` in the folder of accounts' folders, to ProgramData; the system's.
        let windows = std::path::PathBuf::from(std::env::var("SystemDrive").unwrap() + "\\")
            .join("Users")
            .join("All Users");
        assert!(link_made_by_admin(&windows), "{:?}", link_owner(&windows));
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
