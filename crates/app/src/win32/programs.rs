//! What the Tools pages' lists ask this PC ([`crate::tools::Pc`]): registry keys and values, what
//! is at a path, a file's company. Everything is read only, and every function is in advapi32,
//! kernel32 or version.dll as on Windows 7 SP1.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_BAD_PATHNAME, ERROR_FILE_NOT_FOUND, ERROR_INVALID_NAME, ERROR_MORE_DATA,
    ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND,
};
use windows_sys::Win32::Globalization::{
    CP_ACP, CSTR_EQUAL, CSTR_LESS_THAN, CompareStringOrdinal, MultiByteToWideChar,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, GetFileVersionInfoSizeW,
    GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
};

use super::{RegKeyHandle, wide};
use crate::appicons::{Live, System};
use crate::tools::startup::exact::{Contents, Reader};
use crate::tools::{Data, Hive, Look, MOST_ITEMS, Pc, Raw, Stored, Value, is_misread, local_dir};

/// The longest value read, in bytes: a command line has at most 32,767 characters.
const MOST_DATA: u32 = 64 * 1024;

/// A file kept online only: reading it would download it.
const AWAY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;

/// This PC, for the lists of the Tools pages.
pub struct ThisPc;

impl System for ThisPc {
    fn env(&self, name: &str) -> Option<String> {
        // A 32-bit program on 64-bit Windows is told the 32-bit programs' folders; an entry is
        // started by Windows itself, which means the others.
        let native = match name.to_lowercase().as_str() {
            "programfiles" => "ProgramW6432",
            "commonprogramfiles" => "CommonProgramW6432",
            _ => name,
        };
        if cfg!(target_pointer_width = "64") {
            return Live.env(name);
        }
        Live.env(native).or_else(|| Live.env(name))
    }
    fn is_file(&self, p: &Path) -> bool {
        Live.is_file(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        Live.is_dir(p)
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        Live.app_path(exe)
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        Live.exes_in(dir)
    }
    fn local_drive(&self, letter: char) -> bool {
        Live.local_drive(letter)
    }
}

/// Opens a key for reading in its hive's own view; none when it isn't there.
fn open(hive: Hive, key: &str) -> Result<Option<RegKeyHandle>, String> {
    let (root, view) = match hive {
        Hive::Account => (HKEY_CURRENT_USER, 0),
        Hive::Machine => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        Hive::Machine32 => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    };
    let path = wide(key);
    let mut h: HKEY = null_mut();
    // SAFETY: `path` is NUL-terminated and outlives the call; `h` receives the key, which its
    // handle closes.
    match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, KEY_READ | view, &mut h) } {
        0 => Ok(Some(RegKeyHandle(h))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(format!("error {e}")),
    }
}

/// Value number `i` of `key`, as Windows has it: none past the last one.
fn value(key: &RegKeyHandle, i: u32, data: &mut Vec<u8>) -> Result<Option<Raw>, String> {
    // A value's name has at most 16,383 characters.
    let mut name = vec![0u16; 16_384];
    for _ in 0..4 {
        let (mut n, mut kind, mut len) = (name.len() as u32, 0u32, data.len() as u32);
        // SAFETY: an open key; `name` holds `n` characters and `data` `len` bytes.
        let r = unsafe {
            RegEnumValueW(
                key.0,
                i,
                name.as_mut_ptr(),
                &mut n,
                null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut len,
            )
        };
        return match r {
            0 => Ok(Some(Raw {
                name: name[..n as usize].to_vec(),
                data: stored(kind, data, len),
            })),
            ERROR_NO_MORE_ITEMS => Ok(None),
            // The data's size is known now. The name may not have been given with it: it is asked for
            // alone.
            ERROR_MORE_DATA if len > MOST_DATA => {
                let mut n = name.len() as u32;
                // SAFETY: an open key; `name` holds `n` characters; no data is asked for.
                let r = unsafe {
                    RegEnumValueW(
                        key.0,
                        i,
                        name.as_mut_ptr(),
                        &mut n,
                        null(),
                        null_mut(),
                        null_mut(),
                        null_mut(),
                    )
                };
                return match r {
                    0 => Ok(Some(Raw {
                        name: name[..n as usize].to_vec(),
                        data: Stored::TooLong,
                    })),
                    ERROR_NO_MORE_ITEMS => Ok(None),
                    e => Err(format!("error {e}")),
                };
            }
            ERROR_MORE_DATA => {
                // It may have grown since: a little more than was told.
                data.resize(len as usize + 256, 0);
                continue;
            }
            e => Err(format!("error {e}")),
        };
    }
    Err("the value kept growing".into())
}

/// The value of `key` that Windows finds by `name`, by its own rule for letter case.
fn value_named(key: &RegKeyHandle, name: &[u16]) -> Result<Option<Stored>, String> {
    let name: Vec<u16> = name.iter().copied().chain(Some(0)).collect();
    let mut data = vec![0u8; 256];
    for _ in 0..4 {
        let (mut kind, mut len) = (0u32, data.len() as u32);
        // SAFETY: an open key; `name` is NUL-terminated and `data` holds `len` bytes.
        let r = unsafe {
            RegQueryValueExW(
                key.0,
                name.as_ptr(),
                null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut len,
            )
        };
        return match r {
            0 => Ok(Some(stored(kind, &data, len))),
            ERROR_FILE_NOT_FOUND => Ok(None),
            ERROR_MORE_DATA if len > MOST_DATA => Ok(Some(Stored::TooLong)),
            ERROR_MORE_DATA => {
                data.resize(len as usize + 256, 0);
                continue;
            }
            e => Err(format!("error {e}")),
        };
    }
    Err("the value kept growing".into())
}

/// The first `len` bytes of `data`, or that there are more than is read.
fn stored(kind: u32, data: &[u8], len: u32) -> Stored {
    if len > MOST_DATA {
        return Stored::TooLong;
    }
    Stored::Whole {
        kind,
        data: data[..(len as usize).min(data.len())].to_vec(),
    }
}

fn until_nul(buf: &[u16]) -> String {
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Whether an error says that nothing is at a path: no such file or folder, or a name no file can
/// have. Any other (no right to look, a drive that isn't ready) says nothing of the kind.
fn says_nothing_there(e: &std::io::Error) -> bool {
    let code = e.raw_os_error().and_then(|e| u32::try_from(e).ok());
    code.is_some_and(|e| {
        [
            ERROR_FILE_NOT_FOUND,
            ERROR_PATH_NOT_FOUND,
            ERROR_INVALID_NAME,
            ERROR_BAD_PATHNAME,
        ]
        .contains(&e)
    })
}

/// `path` as this program has to ask for it. A 32-bit program that asks 64-bit Windows for System32
/// is given another folder; the real one goes by the name Sysnative there.
pub(super) fn asked_as(path: &Path) -> PathBuf {
    if cfg!(target_pointer_width = "64") || !ThisPc.has_32_bit_view() {
        return path.to_path_buf();
    }
    match super::machine_folders().windows {
        Some(windows) => native(path, &windows),
        None => path.to_path_buf(),
    }
}

/// `path`, with Windows' System32 folder in it named Sysnative.
fn native(path: &Path, windows: &Path) -> PathBuf {
    let mut parts = path.components();
    let same = |a: Option<std::path::Component>, b: &std::ffi::OsStr| {
        a.is_some_and(|a| a.as_os_str().eq_ignore_ascii_case(b))
    };
    let inside = windows
        .components()
        .all(|w| same(parts.next(), w.as_os_str()))
        && same(parts.next(), "System32".as_ref());
    if inside {
        windows.join("Sysnative").join(parts.as_path())
    } else {
        path.to_path_buf()
    }
}

impl Reader for ThisPc {
    fn has_32_bit_view(&self) -> bool {
        // A 64-bit program runs on 64-bit Windows only; a 32-bit one asks for the folder that
        // only 64-bit Windows has.
        cfg!(target_pointer_width = "64") || super::machine_folders().program_files_x86.is_some()
    }

    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String> {
        let Some(h) = open(hive, key)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut data = vec![0u8; 4096];
        for i in 0..MOST_ITEMS as u32 {
            match value(&h, i, &mut data)? {
                Some(v) => out.push(v),
                None => break,
            }
        }
        Ok(out)
    }

    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String> {
        if name.contains(&0) {
            return Err("Windows would take the name to end at its NUL".into());
        }
        match open(hive, key)? {
            Some(h) => value_named(&h, name),
            None => Ok(None),
        }
    }

    fn everyones_folder(&self) -> Option<PathBuf> {
        const FOLDERS: &str =
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
        let name: Vec<u16> = "Common Startup".encode_utf16().collect();
        match self.raw_value(Hive::Machine, FOLDERS, &name).ok()??.says() {
            Data::Text(raw) => local_dir(&super::common_startup(&raw)?, self),
            _ => None,
        }
    }

    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String> {
        std::fs::read_dir(asked_as(dir))
            .map_err(|e| e.to_string())?
            .take(MOST_ITEMS)
            .map(|e| match e {
                Ok(e) => Ok(e.file_name().encode_wide().collect()),
                Err(e) => Err(e.to_string()),
            })
            .collect()
    }

    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf {
        dir.join(OsString::from_wide(name))
    }

    fn raw_file(&self, path: &Path, cap: u64) -> Contents {
        use std::io::Read;
        if path.file_name().is_some_and(is_misread) {
            return Contents::Unread;
        }
        // A link is opened itself, not what it leads to; then the open file says what it is. One
        // that doesn't open may be a folder or a file another program holds: Windows says which.
        let path = asked_as(path);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&path);
        let what = match &file {
            Ok(file) => file.metadata(),
            Err(_) => std::fs::symlink_metadata(&path),
        };
        match what {
            Ok(md) if !md.is_file() => return Contents::NoFile,
            // It is there, and opening it so doesn't give its own bytes.
            Ok(md) if md.file_attributes() & (AWAY | FILE_ATTRIBUTE_REPARSE_POINT) != 0 => {
                return Contents::Unread;
            }
            Ok(_) => {}
            Err(e) if says_nothing_there(&e) => return Contents::NoFile,
            Err(_) => return Contents::Unread,
        }
        let mut out = Vec::new();
        if file
            .and_then(|f| f.take(cap + 1).read_to_end(&mut out))
            .is_err()
        {
            return Contents::Unread;
        }
        if out.len() as u64 > cap {
            return Contents::TooLong;
        }
        Contents::Whole(out)
    }

    fn order(&self, a: &[u16], b: &[u16]) -> Ordering {
        let len = |s: &[u16]| i32::try_from(s.len()).unwrap_or(i32::MAX);
        // SAFETY: each name is as long as is told.
        match unsafe { CompareStringOrdinal(a.as_ptr(), len(a), b.as_ptr(), len(b), 1) } {
            CSTR_LESS_THAN => Ordering::Less,
            CSTR_EQUAL => Ordering::Equal,
            _ => Ordering::Greater,
        }
    }
}

impl Pc for ThisPc {
    fn account(&self) -> Option<String> {
        super::user_name()
    }

    fn windows(&self) -> (u32, u32) {
        super::windows_numbers().unwrap_or((10, 0))
    }

    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String> {
        let raw = self.raw_values(hive, key)?;
        Ok(raw.into_iter().map(Value::from).collect())
    }

    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String> {
        let Some(h) = open(hive, key)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for i in 0..MOST_ITEMS as u32 {
            // A key's name has at most 255 characters.
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            // SAFETY: an open key; `name` holds `n` characters; nothing else is asked for.
            let r = unsafe {
                RegEnumKeyExW(
                    h.0,
                    i,
                    name.as_mut_ptr(),
                    &mut n,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            match r {
                0 => out.push(String::from_utf16_lossy(&name[..n as usize])),
                ERROR_NO_MORE_ITEMS => break,
                e => return Err(format!("error {e}")),
            }
        }
        Ok(out)
    }

    fn look(&self, path: &Path) -> Look {
        look_at(&asked_as(path))
    }

    fn look_whole(&self, path: &Path) -> Look {
        let path = asked_as(path);
        let text = path.as_os_str().to_string_lossy();
        if text.starts_with(r"\\") {
            return look_at(&path);
        }
        // After this prefix Windows takes the path to the letter.
        let mut whole = std::ffi::OsString::from(r"\\?\");
        whole.push(&path);
        look_at(Path::new(&whole))
    }

    fn final_path(&self, path: &Path) -> Option<PathBuf> {
        let file = super::open_entry(&asked_as(path), super::SHARE_ALL).ok()?;
        super::final_path(&file).ok()
    }

    fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>> {
        use std::io::Read;
        let mut out = Vec::new();
        std::fs::File::open(asked_as(path))
            .ok()?
            .take(cap + 1)
            .read_to_end(&mut out)
            .ok()?;
        (out.len() as u64 <= cap).then_some(out)
    }

    fn company(&self, path: &Path) -> Option<String> {
        company(&asked_as(path))
    }

    fn ansi(&self, bytes: &[u8]) -> String {
        let Ok(len) = i32::try_from(bytes.len()) else {
            return String::new();
        };
        if len == 0 {
            return String::new();
        }
        // A code page gives at most one UTF-16 unit for each byte.
        let mut out = vec![0u16; bytes.len()];
        // SAFETY: `bytes` is `len` long and `out` has room for as many characters.
        let n =
            unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, out.as_mut_ptr(), len) };
        String::from_utf16_lossy(&out[..usize::try_from(n).unwrap_or(0)])
    }
}

/// What is at `path`, which is asked for as it stands.
fn look_at(path: &Path) -> Look {
    let md = match std::fs::symlink_metadata(path) {
        Ok(md) => md,
        Err(e) if says_nothing_there(&e) => return Look::Nothing,
        Err(_) => return Look::Unknown,
    };
    if md.file_type().is_symlink() {
        return match std::fs::read_link(path) {
            Ok(to) => link_to(to),
            Err(_) => Look::Unknown,
        };
    }
    if md.is_dir() {
        return Look::Dir;
    }
    if md.file_attributes() & AWAY != 0 {
        Look::Online
    } else {
        Look::File
    }
}

/// Where a link leads. Rust gives a link's target without NT's own prefix: a share then starts
/// with `UNC\` and a folder a volume is mounted on with `Volume{`, neither a path as written.
fn link_to(to: PathBuf) -> Look {
    let text = to.to_string_lossy();
    let starts = |p: &str| {
        text.get(..p.len())
            .is_some_and(|t| t.eq_ignore_ascii_case(p))
    };
    if starts("UNC\\") {
        return Look::Link(format!(r"\\{}", &text[4..]).into());
    }
    // A volume mounted on a folder: a disk of this PC, its folders go on from here.
    if starts("Volume{") || starts(r"\\?\Volume{") {
        return Look::Dir;
    }
    Look::Link(to)
}

/// The company in a file's version information: in the language it names first, else in the ones
/// programs use when they name none (US English, Unicode or Western; neutral).
fn company(path: &Path) -> Option<String> {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated name; asks for the resource's size only.
    let len = unsafe { GetFileVersionInfoSizeW(name.as_ptr(), null_mut()) };
    if len == 0 || len > 1 << 20 {
        return None;
    }
    let mut data = vec![0u8; len as usize];
    // SAFETY: `data` is `len` bytes long and outlives the call.
    if unsafe { GetFileVersionInfoW(name.as_ptr(), 0, len, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let mut languages: Vec<(u16, u16)> = part(&data, r"\VarFileInfo\Translation", 1)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .take(16)
        .map(|c| {
            (
                u16::from_le_bytes([c[0], c[1]]),
                u16::from_le_bytes([c[2], c[3]]),
            )
        })
        .collect();
    languages.extend([(0x0409, 0x04B0), (0x0409, 0x04E4), (0, 0x04B0)]);
    languages.iter().find_map(|(language, page)| {
        let what = format!(r"\StringFileInfo\{language:04x}{page:04x}\CompanyName");
        let units: Vec<u16> = part(&data, &what, 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(until_nul(&units)).filter(|s| !s.trim().is_empty())
    })
}

/// The bytes of one part of a version resource; its length is told in units of `unit` bytes.
fn part<'a>(data: &'a [u8], what: &str, unit: usize) -> Option<&'a [u8]> {
    let what = wide(what);
    let mut at: *mut core::ffi::c_void = null_mut();
    let mut size = 0u32;
    // SAFETY: a resource GetFileVersionInfoW filled; `at` receives a pointer into it.
    if unsafe { VerQueryValueW(data.as_ptr().cast(), what.as_ptr(), &mut at, &mut size) } == 0
        || at.is_null()
    {
        return None;
    }
    // Inside `data` by its contract, and checked: a file's own lengths aren't trusted.
    let from = (at as usize).checked_sub(data.as_ptr() as usize)?;
    let len = (size as usize).checked_mul(unit)?;
    let end = from.checked_add(len)?.min(data.len());
    data.get(from..end)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{junction, scratch};
    use super::*;
    use crate::tools::startup::exact;
    use crate::tools::startup::{Place, details, listed};
    use crate::tools::{Found, file_to_start, local_dir, local_file};
    use windows_sys::Win32::System::Registry::{
        KEY_WRITE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ, RegCreateKeyExW,
        RegDeleteTreeW, RegSetValueExW,
    };

    /// A file goes by the path it really has: a short name the drive keeps is told by its long one,
    /// folders too, and another way to its folder by the folder. What isn't there has none. (A drive's
    /// letter that stands for a folder isn't made here: the whole account would see it.)
    #[test]
    fn a_file_goes_by_the_path_it_has() {
        use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
        let scratch = scratch();
        let folder = scratch.path().join("A folder with a long name");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("an uninstaller with a long name.exe");
        std::fs::write(&file, "made up").unwrap();
        // As Windows itself says it: the temporary folder may be given in short names.
        let long = ThisPc.final_path(&file).unwrap();
        assert_eq!(long.file_name(), file.file_name());
        assert_eq!(ThisPc.final_path(&long).as_ref(), Some(&long));
        let asked = wide(&long.to_string_lossy());
        let mut buf = [0u16; 512];
        // SAFETY: a NUL-terminated path; `buf` holds as many characters as it says.
        let n = unsafe { GetShortPathNameW(asked.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        let short = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize]));
        println!("the drive keeps short names: {}", short != long);
        assert!(short.is_file());
        assert_eq!(ThisPc.final_path(&short).as_ref(), Some(&long));
        assert_eq!(ThisPc.final_path(&long.with_file_name("GONE~1.EXE")), None);
        // A long name that only looks like a short one is what it is.
        let own = long.with_file_name("tool~1 of ours.exe");
        std::fs::write(&own, "made up").unwrap();
        assert_eq!(ThisPc.final_path(&own), Some(own));
        // Windows' own folder by the name a 32-bit program needs, or this one's own.
        let windows = super::super::machine_folders().windows.unwrap();
        let system = windows.join("System32").join("msiexec.exe");
        let real = ThisPc.final_path(&system).unwrap();
        assert!(
            real.to_string_lossy()
                .eq_ignore_ascii_case(&system.to_string_lossy())
        );
    }

    /// A key of this test's own under the account's, gone at its end.
    struct TestKey(String);

    impl TestKey {
        fn new(name: &str) -> TestKey {
            TestKey(format!(
                r"Software\MisterCleanerTest-programs-{}-{name}",
                std::process::id()
            ))
        }

        fn set(&self, sub: &str, name: &str, kind: u32, data: &[u8]) {
            self.set_exact(sub, &wide(name), kind, data);
        }

        /// `name` ends with its NUL.
        fn set_exact(&self, sub: &str, name: &[u16], kind: u32, data: &[u8]) {
            let path = wide(&format!("{}{sub}", self.0));
            let mut h: HKEY = null_mut();
            // SAFETY: NUL-terminated names; `h` is closed by its handle.
            unsafe {
                assert_eq!(
                    RegCreateKeyExW(
                        HKEY_CURRENT_USER,
                        path.as_ptr(),
                        0,
                        null(),
                        0,
                        KEY_WRITE,
                        null(),
                        &mut h,
                        null_mut()
                    ),
                    0
                );
                let h = RegKeyHandle(h);
                let r = RegSetValueExW(
                    h.0,
                    name.as_ptr(),
                    0,
                    kind,
                    data.as_ptr(),
                    data.len() as u32,
                );
                assert_eq!(r, 0);
            }
        }

        fn values(&self) -> Vec<Value> {
            let mut v = ThisPc.values(Hive::Account, &self.0).unwrap();
            v.sort_by(|a, b| a.name.cmp(&b.name));
            v
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let path = wide(&self.0);
            // SAFETY: a NUL-terminated name of this test's own key.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
        }
    }

    fn bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Names, types and bytes come back as they were written, and Windows finds each value by its
    /// own rule for letter case.
    #[test]
    fn a_value_is_read_exactly() {
        let k = TestKey::new("exact");
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        // Pairs that are one name in Rust's lower case, then two names that aren't valid text.
        let names = [
            units("\u{212A}ey"),
            units("key"),
            units("\u{212B}ng"),
            units("\u{E5}ng"),
            units("Stra\u{1E9E}e"),
            units("stra\u{DF}e"),
            vec![0x41, 0xD800],
            vec![0x41, 0xD801],
            Vec::new(),
        ];
        let ended = |n: &[u16]| n.iter().copied().chain(Some(0)).collect::<Vec<u16>>();
        for (i, n) in names.iter().enumerate() {
            // Text with a NUL inside and an odd length.
            k.set_exact("", &ended(n), REG_EXPAND_SZ, &[b'a', 0, 0, 0, i as u8]);
        }
        let held = |i: usize| Stored::Whole {
            kind: REG_EXPAND_SZ,
            data: vec![b'a', 0, 0, 0, i as u8],
        };
        let mut got = ThisPc.raw_values(Hive::Account, &k.0).unwrap();
        got.sort_by(|a, b| a.name.cmp(&b.name));
        let mut want: Vec<Raw> = names
            .iter()
            .enumerate()
            .map(|(i, n)| Raw {
                name: n.clone(),
                data: held(i),
            })
            .collect();
        want.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(got, want);
        let asked = |n: &[u16]| ThisPc.raw_value(Hive::Account, &k.0, n);
        for (i, n) in names.iter().enumerate() {
            assert_eq!(asked(n), Ok(Some(held(i))), "{n:x?}");
            for (j, other) in names.iter().enumerate() {
                assert_eq!(ThisPc.order(n, other).is_eq(), i == j, "{n:x?} {other:x?}");
            }
        }
        // One name to Windows, both when it is asked for and when it is compared.
        for (a, i) in [("KEY", 1), ("\u{C5}NG", 3)] {
            assert_eq!(asked(&units(a)), Ok(Some(held(i))), "{a}");
            assert!(ThisPc.order(&units(a), &names[i]).is_eq(), "{a}");
        }
        assert_eq!(asked(&units("gone")), Ok(None));
        assert!(asked(&units("key\0x")).is_err());
        let gone = ThisPc.raw_value(Hive::Account, &format!(r"{}\gone", k.0), &units("a"));
        assert_eq!(gone, Ok(None));
    }

    #[test]
    fn a_value_asked_by_name_grows_to_its_size() {
        let k = TestKey::new("named");
        let name: Vec<u16> = "a".encode_utf16().collect();
        for (len, whole) in [(0, true), (256, true), (60_000, true), (70_000, false)] {
            k.set("", "a", REG_BINARY, &vec![7; len]);
            let got = ThisPc.raw_value(Hive::Account, &k.0, &name).unwrap();
            let want = if whole {
                Stored::Whole {
                    kind: REG_BINARY,
                    data: vec![7; len],
                }
            } else {
                Stored::TooLong
            };
            assert_eq!(got, Some(want), "{len}");
        }
    }

    /// Only a plain file's bytes: what a link leads to isn't read, a folder isn't either.
    #[test]
    fn a_files_bytes_are_read_and_no_link_is_followed() {
        let own = scratch();
        let dir = own.path();
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real").join("a.lnk"), b"abc").unwrap();
        // A name that isn't valid text, too.
        let odd = ThisPc.at(dir, &[0x41, 0xD800]);
        std::fs::write(&odd, b"odd").unwrap();
        junction(&dir.join("link"), &dir.join("real"));
        let read = |p: &Path, cap| ThisPc.raw_file(p, cap);
        let a = dir.join("real").join("a.lnk");
        assert_eq!(read(&a, 3), Contents::Whole(b"abc".to_vec()));
        assert_eq!(read(&a, 2), Contents::TooLong);
        assert_eq!(read(&odd, 9), Contents::Whole(b"odd".to_vec()));
        for p in ["link", "real", "gone"] {
            assert_eq!(read(&dir.join(p), 9), Contents::NoFile, "{p}");
        }
        let names = ThisPc.raw_names(dir).unwrap();
        assert!(names.contains(&vec![0x41, 0xD800]), "{names:x?}");
    }

    /// What the page and the reader say of each entry in `dir`, read as a Startup folder.
    fn told(dir: &Path) -> Vec<(String, Contents, Option<bool>, Option<&'static str>)> {
        let held = exact::in_folder(&ThisPc, Place::AccountFolder, dir).unwrap();
        let mut out: Vec<_> = held
            .entries
            .iter()
            .map(|e| {
                let row = listed(&ThisPc, e).unwrap();
                (
                    e.text().unwrap(),
                    exact::contents(&ThisPc, e),
                    row.on,
                    details(&row, &ThisPc).why,
                )
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// A shortcut another program holds open is there, on or off is told, and it isn't called gone.
    #[test]
    fn a_shortcut_held_open_couldnt_be_read() {
        let own = scratch();
        let a = own.path().join("mcl test held.lnk");
        std::fs::write(&a, b"abc").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&a)
            .unwrap();
        let name = || "mcl test held.lnk".to_string();
        let why = Some("couldn't be read");
        assert_eq!(
            told(own.path()),
            [(name(), Contents::Unread, Some(true), why)]
        );
        drop(held);
        assert_eq!(told(own.path())[0].1, Contents::Whole(b"abc".to_vec()));
    }

    /// Windows itself opens `a.lnk` for `a.lnk.`, and finds no `b.lnk.` that is there.
    #[test]
    fn a_file_windows_takes_for_another_is_told_as_unread() {
        let own = scratch();
        let names = ["mcl a.lnk", "mcl a.lnk ", "mcl a.lnk.", "mcl b.lnk."];
        let whole = |n: &str| PathBuf::from(format!(r"\\?\{}\{n}", own.path().display()));
        for n in names {
            std::fs::write(whole(n), n).unwrap();
        }
        let ordinary = std::fs::read(own.path().join(names[2]));
        let missed = std::fs::metadata(own.path().join(names[3])).is_err();
        let got = told(own.path());
        // Removed by their whole names before anything can fail: the folder's own clean-up can't.
        for n in names {
            std::fs::remove_file(whole(n)).unwrap();
        }
        assert_eq!(ordinary.unwrap(), names[0].as_bytes(), "Windows' rule");
        assert!(missed, "Windows' rule");
        let row = |n: &str, what| (n.to_string(), what, Some(true), Some("couldn't be read"));
        assert_eq!(
            got,
            [
                row(names[0], Contents::Whole(names[0].into())),
                row(names[1], Contents::Unread),
                row(names[2], Contents::Unread),
                row(names[3], Contents::Unread),
            ]
        );
    }

    /// Everyone's Startup folder comes from the computer's registry and Windows' own list, whatever
    /// variables this program was started with.
    #[test]
    fn everyones_folder_takes_no_variable_of_the_account() {
        let at = |raw: &str| {
            let (data, windows) = (Path::new(r"D:\Data"), Path::new(r"C:\Windows"));
            super::super::common_startup_in(raw, data, windows)
        };
        let some = |p: &str| Some(PathBuf::from(p));
        assert_eq!(
            at(r"%ProgramData%\Start\StartUp"),
            some(r"D:\Data\Start\StartUp")
        );
        assert_eq!(at(r"%PROGRAMDATA%\Start"), some(r"D:\Data\Start"));
        assert_eq!(at(r"%SystemDrive%\Start"), some(r"C:\Start"));
        assert_eq!(at(r"E:\Start"), some(r"E:\Start"));
        for raw in [
            r"%APPDATA%\Start",
            r"%ProgramData%\%USERNAME%",
            "%ProgramData%",
            "",
        ] {
            assert_eq!(at(raw), None, "{raw}");
        }
    }

    #[test]
    fn values_of_every_kind_are_read() {
        let k = TestKey::new("kinds");
        k.set("", "a text", REG_SZ, &bytes("C:\\é.exe -x\0"));
        k.set(
            "",
            "b variables",
            REG_EXPAND_SZ,
            &bytes("%windir%\\a.exe\0"),
        );
        k.set("", "c without its end", REG_SZ, &bytes("abc"));
        k.set("", "d odd length", REG_SZ, &[b'a', 0, b'b']);
        k.set("", "e empty", REG_SZ, &[]);
        k.set(
            "",
            "f long",
            REG_SZ,
            &bytes(&format!("{}\0", "x".repeat(30_000))),
        );
        k.set("", "g longer", REG_SZ, &bytes(&"x".repeat(40_000)));
        k.set("", "h record", REG_BINARY, &[3, 0, 0, 0]);
        k.set("", "i number", REG_DWORD, &[1, 0, 0, 0]);
        k.set("", "j other", REG_QWORD, &[0; 8]);
        let got: Vec<Data> = k.values().into_iter().map(|v| v.data).collect();
        let text = |s: &str| Data::Text(s.into());
        assert_eq!(
            got,
            [
                text("C:\\é.exe -x"),
                text("%windir%\\a.exe"),
                text("abc"),
                text("a"),
                text(""),
                text(&"x".repeat(30_000)),
                Data::TooLong,
                Data::Bytes(vec![3, 0, 0, 0]),
                Data::Number(1),
                Data::Other,
            ]
        );
        assert_eq!(k.values()[6].name, "g longer");
    }

    /// Windows leaves the name out when the first buffer is far too small for the data.
    #[test]
    fn a_value_too_long_to_read_keeps_its_name() {
        let k = TestKey::new("long");
        k.set("", "Long one", REG_SZ, &bytes(&"x".repeat(40_000)));
        assert_eq!(
            k.values(),
            [Value {
                name: "Long one".into(),
                data: Data::TooLong,
            }]
        );
    }

    #[test]
    fn keys_are_named_and_a_missing_one_is_empty() {
        let k = TestKey::new("keys");
        k.set(r"\One", "", REG_SZ, &bytes("1\0"));
        k.set(r"\Two^Ü", "", REG_SZ, &bytes("2\0"));
        assert_eq!(ThisPc.keys(Hive::Account, &k.0).unwrap(), ["One", "Two^Ü"]);
        let gone = format!(r"{}\Gone", k.0);
        assert_eq!(ThisPc.values(Hive::Account, &gone), Ok(vec![]));
        assert_eq!(ThisPc.keys(Hive::Account, &gone), Ok(vec![]));
    }

    #[test]
    fn a_junction_is_a_link_and_is_followed_here_only() {
        let dir = scratch();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        let real = PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\"));
        std::fs::create_dir(real.join("folder")).unwrap();
        std::fs::write(real.join(r"folder\a.txt"), "x").unwrap();
        junction(&real.join("link"), &real.join("folder"));
        assert_eq!(
            ThisPc.look(&real.join("link")),
            Look::Link(real.join("folder"))
        );
        assert_eq!(
            local_file(&real.join(r"link\a.txt"), &ThisPc),
            Found::File(real.join(r"folder\a.txt"))
        );
        assert_eq!(
            local_dir(&real.join("link"), &ThisPc),
            Some(real.join("folder"))
        );
        assert_eq!(
            ThisPc.raw_names(&real.join("folder")).unwrap(),
            ["a.txt".encode_utf16().collect::<Vec<u16>>()]
        );
        assert_eq!(ThisPc.read(&real.join(r"folder\a.txt"), 1).unwrap(), b"x");
        assert_eq!(ThisPc.read(&real.join(r"folder\a.txt"), 0), None);
        // SAFETY of the clean-up: the link itself, not what it leads to.
        std::fs::remove_dir(real.join("link")).unwrap();
    }

    /// Windows itself makes `Example Inc` for `Example Inc.` and opens it by both names, unless a
    /// folder has the name to the letter.
    #[test]
    fn a_folder_written_with_a_dot_is_started_from_by_its_own_name() {
        let own = scratch();
        let real = std::fs::canonicalize(own.path()).unwrap();
        let real = PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\"));
        let dotted = real.join("Example Inc.");
        std::fs::create_dir(&dotted).unwrap();
        std::fs::write(dotted.join("un.exe"), "x").unwrap();
        let written = dotted.join("un.exe");
        let plain = real.join("Example Inc").join("un.exe");
        let alone = file_to_start(&written, &ThisPc);
        let name = file_to_start(&real.join(r"Example Inc\un.exe."), &ThisPc);
        let whole = PathBuf::from(format!(r"\\?\{}", dotted.display()));
        std::fs::create_dir(&whole).unwrap();
        let both = file_to_start(&written, &ThisPc);
        // Removed by its whole name before anything can fail: the folder's own clean-up can't.
        std::fs::remove_dir(&whole).unwrap();
        assert_eq!(alone, Found::File(plain));
        assert_eq!(both, Found::Misread);
        assert_eq!(name, Found::Misread);
    }

    /// Only what surely isn't there is nothing: each error as Windows gives it.
    #[test]
    fn an_error_that_isnt_not_found_doesnt_say_nothing_is_there() {
        let e = std::io::Error::from_raw_os_error;
        for (code, nothing) in [
            (2, true),     // no such file
            (3, true),     // no such folder on the way
            (123, true),   // a name no file can have
            (161, true),   // a path no file can have
            (5, false),    // access denied
            (21, false),   // the drive isn't ready
            (32, false),   // in use
            (1920, false), // can't be accessed by the system
        ] {
            assert_eq!(says_nothing_there(&e(code)), nothing, "{code}");
        }
        let dir = scratch();
        assert_eq!(ThisPc.look(&dir.path().join("gone.exe")), Look::Nothing);
        assert_eq!(ThisPc.look(&dir.path().join(r"gone\a.exe")), Look::Nothing);
        assert_eq!(ThisPc.look(&dir.path().join("a\"b")), Look::Nothing);
        assert_eq!(ThisPc.look(dir.path()), Look::Dir);
    }

    #[test]
    fn a_32_bit_programs_system32_is_the_real_one() {
        let windows = Path::new(r"C:\Windows");
        let to = |p: &str| native(Path::new(p), windows);
        assert_eq!(
            to(r"c:\windows\system32\a.exe"),
            Path::new(r"C:\Windows\Sysnative\a.exe")
        );
        for p in [
            r"C:\Windows\System32x\a.exe",
            r"C:\Windows\a.exe",
            r"D:\System32\a.exe",
        ] {
            assert_eq!(to(p), Path::new(p));
        }
    }

    #[test]
    fn a_links_target_is_told_as_a_path() {
        let to = |s: &str| link_to(PathBuf::from(s));
        assert_eq!(
            to(r"UNC\server\share"),
            Look::Link(r"\\server\share".into())
        );
        assert_eq!(
            to(r"Volume{1b2c3d4e-0000-0000-0000-100000000000}\"),
            Look::Dir
        );
        assert_eq!(to(r"C:\a"), Look::Link(r"C:\a".into()));
        assert_eq!(to("a"), Look::Link("a".into()));
    }

    #[test]
    fn a_windows_programs_company_is_read() {
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let explorer = root.join("explorer.exe");
        assert_eq!(
            ThisPc.company(&explorer).as_deref(),
            Some("Microsoft Corporation")
        );
        assert_eq!(ThisPc.company(&root.join("no such file.exe")), None);
        assert_eq!(ThisPc.company(&root.join("win.ini")), None);
    }

    #[test]
    fn text_in_the_code_page_is_read() {
        assert_eq!(ThisPc.ansi(b"C:\\a.exe"), "C:\\a.exe");
        assert_eq!(ThisPc.ansi(b""), "");
    }

    /// In a test machine: what the Startup page lists there, a line each, for a look beside an
    /// independent reading. It names what a person's PC starts, so it needs `MCL_TEST_MACHINE=1`.
    #[test]
    #[ignore = "prints what this PC starts: in a test machine only"]
    fn what_starts_here() {
        use crate::tools::startup::{details, entries};
        assert_eq!(
            std::env::var("MCL_TEST_MACHINE").as_deref(),
            Ok("1"),
            "only in a test machine"
        );
        let began = std::time::Instant::now();
        let listed = entries(&ThisPc);
        for e in &listed.entries {
            let d = details(e, &ThisPc);
            println!(
                "ROW\t{:?}\t{}\t{}\t{}\t{}\t{}",
                e.on,
                e.place.label(),
                e.name,
                d.publisher.unwrap_or_default(),
                d.why.unwrap_or_default(),
                d.file
            );
        }
        println!("UNREAD\t{:?}", listed.unread);
        println!("TOOK\t{} ms", began.elapsed().as_millis());
    }

    /// In a test machine: what the Uninstall page lists there, as [`what_starts_here`] does.
    #[test]
    #[ignore = "prints what is installed on this PC: in a test machine only"]
    fn what_is_installed_here() {
        use crate::tools::uninstall::{icon, programs};
        assert_eq!(
            std::env::var("MCL_TEST_MACHINE").as_deref(),
            Ok("1"),
            "only in a test machine"
        );
        let began = std::time::Instant::now();
        let listed = programs(&ThisPc);
        for p in &listed.programs {
            println!(
                "ROW\t{}\t{}\t{}\t{}\t{}\t{:?}",
                p.name,
                p.publisher.as_deref().unwrap_or_default(),
                p.version.as_deref().unwrap_or_default(),
                p.installed.map(|d| d.to_string()).unwrap_or_default(),
                p.size.unwrap_or_default(),
                icon(p, &ThisPc).files.first()
            );
        }
        println!("UNREAD\t{:?}\t{:?}", listed.unread, listed.cut);
        println!("TOOK\t{} ms", began.elapsed().as_millis());
    }
}
