//! What the Tools pages' lists ask this PC ([`crate::tools::Pc`]): registry keys and values, what
//! is at a path, a file's company. Everything is read only, and every function is in advapi32,
//! kernel32 or version.dll as on Windows 7 SP1.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_SZ, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW,
};

use super::{RegKeyHandle, wide};
use crate::appicons::{Live, System};
use crate::tools::{Data, Hive, Look, Pc, Value};

/// The most values, or keys, read of one key: a list with more than that is not a list any more.
const MOST_ITEMS: u32 = 5000;
/// The longest value read, in bytes: a command line has at most 32,767 characters.
const MOST_DATA: u32 = 64 * 1024;
/// The most names read of one folder.
const MOST_NAMES: usize = 5000;

/// This PC, for the lists of the Tools pages.
pub struct ThisPc;

impl System for ThisPc {
    fn env(&self, name: &str) -> Option<String> {
        Live.env(name)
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

/// Value number `i` of `key`: none past the last one.
fn value(key: &RegKeyHandle, i: u32, data: &mut Vec<u8>) -> Result<Option<Value>, String> {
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
        let named = |data| {
            Ok(Some(Value {
                name: String::from_utf16_lossy(&name[..n as usize]),
                data,
            }))
        };
        return match r {
            0 => named(as_data(kind, &data[..(len as usize).min(data.len())])),
            ERROR_NO_MORE_ITEMS => Ok(None),
            // The data's size is known now; the name's length isn't told in this case.
            ERROR_MORE_DATA if len > MOST_DATA => {
                return Ok(Some(Value {
                    name: until_nul(&name),
                    data: Data::TooLong,
                }));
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

fn until_nul(buf: &[u16]) -> String {
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// A value's data by its kind. Text ends at its first NUL, as Windows reads it, or at the data's
/// end when a program left the NUL out.
fn as_data(kind: u32, data: &[u8]) -> Data {
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Data::Text(until_nul(&units))
        }
        REG_BINARY => Data::Bytes(data.to_vec()),
        REG_DWORD => match data.try_into() {
            Ok(b) => Data::Number(u32::from_le_bytes(b)),
            Err(_) => Data::Other,
        },
        _ => Data::Other,
    }
}

impl Pc for ThisPc {
    fn has_32_bit_view(&self) -> bool {
        // A 64-bit program runs on 64-bit Windows only; a 32-bit one asks for the folder that
        // only 64-bit Windows has.
        cfg!(target_pointer_width = "64") || super::machine_folders().program_files_x86.is_some()
    }

    fn windows(&self) -> (u32, u32) {
        super::windows_numbers().unwrap_or((10, 0))
    }

    fn values(&self, hive: Hive, key: &str) -> Result<Vec<Value>, String> {
        let Some(h) = open(hive, key)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut data = vec![0u8; 4096];
        for i in 0..MOST_ITEMS {
            match value(&h, i, &mut data)? {
                Some(v) => out.push(v),
                None => break,
            }
        }
        Ok(out)
    }

    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, String> {
        let Some(h) = open(hive, key)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for i in 0..MOST_ITEMS {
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
        let Ok(md) = std::fs::symlink_metadata(path) else {
            return Look::Nothing;
        };
        if md.file_type().is_symlink() {
            return match std::fs::read_link(path) {
                Ok(to) => link_to(to),
                Err(_) => Look::Nothing,
            };
        }
        if md.is_dir() {
            return Look::Dir;
        }
        let away = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        if md.file_attributes() & away != 0 {
            Look::Online
        } else {
            Look::File
        }
    }

    fn names_in(&self, dir: &Path) -> Result<Vec<String>, String> {
        let list = std::fs::read_dir(dir).map_err(|e| e.to_string())?;
        Ok(list
            .flatten()
            .take(MOST_NAMES)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect())
    }

    fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>> {
        use std::io::Read;
        let mut out = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(cap + 1)
            .read_to_end(&mut out)
            .ok()?;
        (out.len() as u64 <= cap).then_some(out)
    }

    fn company(&self, path: &Path) -> Option<String> {
        company(path)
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
    use std::os::windows::ffi::OsStrExt;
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
    use crate::tools::{Found, local_dir, local_file};
    use windows_sys::Win32::System::Registry::{
        KEY_WRITE, REG_QWORD, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
    };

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
                let n = wide(name);
                let r = RegSetValueExW(h.0, n.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32);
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
        assert_eq!(ThisPc.names_in(&real.join("folder")).unwrap(), ["a.txt"]);
        assert_eq!(ThisPc.read(&real.join(r"folder\a.txt"), 1).unwrap(), b"x");
        assert_eq!(ThisPc.read(&real.join(r"folder\a.txt"), 0), None);
        // SAFETY of the clean-up: the link itself, not what it leads to.
        std::fs::remove_dir(real.join("link")).unwrap();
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
                "ROW\t{}\t{}\t{}\t{}\t{}\t{}",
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
}
