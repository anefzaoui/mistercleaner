//! A minidump made readable: every thread's stack with function, file and line where symbols are
//! found, what went wrong, and the system it happened on.
//!
//! Symbols come from two places, tried in turn: Breakpad `.sym` files in symbol folders (a
//! release's symbols, made in CI: `symbols.rs`), and, with the `native-symbols` feature, the
//! native debug info beside the program (a build from source: its PDB).
//!
//! Adapted from Mister Download Manager's `crates/crash/src/analyze.rs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use minidump::Module;
use minidump_unwind::{
    FileError, FileKind, LocateSymbolsResult, MultiSymbolProvider, SymbolError, SymbolFile,
    SymbolSupplier, Symbolizer, simple_symbol_supplier,
};
use serde::{Deserialize, Serialize};

/// One frame of a stack.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Frame {
    /// The function, when symbols are found (inlined callers are frames of their own).
    pub function: Option<String>,
    pub file: Option<String>,
    pub line: Option<u32>,
    /// The module's file name ("mistercleaner.exe", "ntdll.dll").
    pub module: Option<String>,
    /// The address within the module (what maps it back to the symbols later).
    pub offset: u64,
}

/// One thread.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Thread {
    pub id: u32,
    pub name: Option<String>,
    pub frames: Vec<Frame>,
}

/// A loaded module, with what identifies its symbols.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ModuleInfo {
    pub name: String,
    pub version: Option<String>,
    pub debug_file: Option<String>,
    pub debug_id: Option<String>,
    pub base: u64,
    pub size: u64,
}

/// What a dump says.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Analysis {
    /// The exception ("EXCEPTION_ACCESS_VIOLATION_WRITE").
    pub reason: Option<String>,
    /// The dump was asked for (a panic, a freeze: crash-handler's simulated exception), not caused
    /// by a crash.
    pub requested: bool,
    pub address: Option<u64>,
    /// The thread the dump was taken for (the one that crashed, panicked or asked for it).
    pub requesting: Option<u32>,
    pub threads: Vec<Thread>,
    pub modules: Vec<ModuleInfo>,
    pub os: String,
    pub os_version: Option<String>,
    pub cpu: String,
    pub cpu_info: Option<String>,
    pub cpu_count: usize,
    /// Modules whose symbols weren't found (their frames show as module + offset).
    pub missing_symbols: Vec<String>,
}

impl Analysis {
    pub fn thread(&self, id: u32) -> Option<&Thread> {
        self.threads.iter().find(|t| t.id == id)
    }
}

/// Read `dump` with the `.sym` folders in `symbols` and, failing them, each module's own debug
/// info (the monitor's reading of the dump it wrote itself, of its own app).
pub fn analyze(dump: &Path, symbols: &[PathBuf]) -> Result<Analysis, String> {
    let bytes = crate::place::read(dump).map_err(|e| e.to_string())?;
    analyze_bytes(bytes, symbols, true)
}

/// [`analyze`], reading the modules' own files (their unwind tables and debug info) only when
/// `native` is true. A dump is anyone's to write and names the files it was taken with: those
/// are opened only on a local drive ([`readable_module`]) and only when asked for, so reading a
/// dump someone sent can't make Windows sign in to a share they named.
pub fn analyze_with(dump: &Path, symbols: &[PathBuf], native: bool) -> Result<Analysis, String> {
    let bytes = std::fs::read(dump).map_err(|e| e.to_string())?;
    analyze_bytes(bytes, symbols, native)
}

/// [`analyze_with`], for the dump whose content is `bytes`.
fn analyze_bytes(bytes: Vec<u8>, symbols: &[PathBuf], native: bool) -> Result<Analysis, String> {
    let dump = minidump::Minidump::read(bytes).map_err(|e| e.to_string())?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        let system_info = dump
            .get_stream::<minidump::MinidumpSystemInfo>()
            .map_err(|e| e.to_string())?;
        let modules = dump
            .get_stream::<minidump::MinidumpModuleList>()
            .map_err(|e| e.to_string())?;
        let mut provider = MultiSymbolProvider::new();
        let dirs: Vec<PathBuf> = symbols.iter().filter(|d| d.is_dir()).cloned().collect();
        if !dirs.is_empty() {
            let by_id = ById::new(&dirs);
            provider.add(Box::new(Symbolizer::new(simple_symbol_supplier(dirs))));
            provider.add(Box::new(Symbolizer::new(by_id)));
        }
        // The modules' own debug info unwinds x86-64 and ARM64 programs only (it panics on any
        // other, such as a 32-bit Windows one): those are read with the .sym files alone, which
        // carry their unwinding too. (Its unwinding is always on; its names need the
        // `native-symbols` feature.)
        if native
            && matches!(
                system_info.cpu,
                minidump::system_info::Cpu::X86_64 | minidump::system_info::Cpu::Arm64
            )
        {
            // Only the modules whose files are on a local drive: the provider opens every
            // module's file it is given, and the dump says where they are.
            let local = minidump::MinidumpModuleList::from_modules(
                modules
                    .iter()
                    .filter(|m| readable_module(&m.code_file(), m.debug_file().as_deref()))
                    .cloned()
                    .collect(),
            );
            provider.add(Box::new(
                minidump_unwind::debuginfo::DebugInfoSymbolProvider::new(&system_info, &local)
                    .await,
            ));
        }
        let state = minidump_processor::process_minidump(&dump, &provider)
            .await
            .map_err(|e| e.to_string())?;
        Ok(from_state(&state))
    })
}

fn from_state(state: &minidump_processor::ProcessState) -> Analysis {
    let mut missing = std::collections::BTreeSet::new();
    let threads = state
        .threads
        .iter()
        .map(|t| Thread {
            id: t.thread_id,
            name: t.thread_name.clone().filter(|n| !n.is_empty()),
            frames: t
                .frames
                .iter()
                .flat_map(|f| {
                    let module = f.module.as_ref().map(|m| file_name(&m.code_file()));
                    let offset = f
                        .module
                        .as_ref()
                        .map_or(f.instruction, |m| f.instruction - m.base_address());
                    if f.function_name.is_none()
                        && let Some(m) = &module
                    {
                        missing.insert(m.clone());
                    }
                    // Inlined calls first (innermost), then the frame's own function.
                    let mut out: Vec<Frame> = f
                        .inlines
                        .iter()
                        .map(|i| Frame {
                            function: Some(i.function_name.clone()),
                            file: i.source_file_name.clone(),
                            line: i.source_line,
                            module: module.clone(),
                            offset,
                        })
                        .collect();
                    out.push(Frame {
                        function: f.function_name.clone(),
                        file: f.source_file_name.clone(),
                        line: f.source_line,
                        module: module.clone(),
                        offset,
                    });
                    out
                })
                .collect(),
        })
        .collect();
    let modules = state
        .modules
        .iter()
        .map(|m| ModuleInfo {
            name: file_name(&m.code_file()),
            version: m.version().map(|v| v.to_string()),
            debug_file: m.debug_file().map(|d| file_name(&d)),
            debug_id: m.debug_identifier().map(|d| d.breakpad().to_string()),
            base: m.base_address(),
            size: m.size(),
        })
        .collect();
    let si = &state.system_info;
    let reason = state.exception_info.as_ref().map(|e| e.reason.to_string());
    Analysis {
        requested: reason.as_deref().is_some_and(is_requested),
        reason,
        address: state.exception_info.as_ref().map(|e| e.address.0),
        requesting: state
            .requesting_thread
            .and_then(|i| state.threads.get(i))
            .map(|t| t.thread_id),
        threads,
        modules,
        os: si.os.to_string(),
        os_version: si.os_version.clone(),
        cpu: si.cpu.to_string(),
        cpu_info: si.cpu_info.clone(),
        cpu_count: si.cpu_count,
        missing_symbols: missing.into_iter().collect(),
    }
}

/// The reason of a dump asked for: crash-handler's simulated exception (Windows' user code
/// 0x0cca11ed), as a panic's or a freeze's dump has it.
fn is_requested(reason: &str) -> bool {
    let r = reason.to_ascii_lowercase();
    r.contains("0x0cca11ed")
        || r.contains("0xcca11ed")
        || r.contains("sigusr2")
        || r.contains("simulated")
}

/// A module whose files may be opened: its own file on a local drive, and its debug file on
/// one too, or named without a folder (looked for beside the module's file), and no device's.
fn readable_module(code_file: &str, debug_file: Option<&str>) -> bool {
    local_drive_path(code_file)
        && debug_file.is_none_or(|d| {
            local_drive_path(d) || (!d.contains(['/', '\\', ':']) && !device_name(d))
        })
}

/// A full path on a drive letter (`C:\…`, or `\\?\C:\…`): never a share (`\\server\…`,
/// `\\?\UNC\…`), a device (`\\.\…`, `\\?\GLOBALROOT\…`, or a part named as one:
/// [`device_name`]), an NT path (`\??\…`) or a path relative to a drive's current folder (`C:x`). `/` reads as `\`, as Windows reads it.
fn local_drive_path(p: &str) -> bool {
    let p = p.replace('/', "\\");
    let p = p.strip_prefix(r"\\?\").unwrap_or(&p);
    let b = p.as_bytes();
    b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && b[2] == b'\\'
        && !p[3..].split('\\').any(device_name)
}

/// Whether a part of a path is a DOS device's name (`CON`, `NUL`, `COM1`…), which Windows 7 to
/// 10 open as the device in any folder: in any letters' case, whatever extension or stream
/// follows it, and with spaces before those.
fn device_name(part: &str) -> bool {
    let stem = part.split(['.', ':']).next().unwrap_or(part);
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    // COM and LPT with one digit, or one of the superscript digits Windows takes for them.
    let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    let mut number = port.unwrap_or_default().chars();
    matches!(
        (number.next(), number.next()),
        (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
    )
}

/// The last part of a path, whichever its separators.
fn file_name(p: &str) -> String {
    p.rsplit(['/', '\\']).next().unwrap_or(p).to_owned()
}

/// The .sym files of symbol folders (`<debug file>/<id>/<name>.sym`) by their debug id alone,
/// for the modules the lookup by name can't find: a dump can leave a module without its path,
/// which the monitor couldn't read from the frozen process (it is then named "<Unknown>"), and
/// its symbols, under the program's name, are still the ones with its id (no other program has
/// it).
struct ById(HashMap<String, PathBuf>);

impl ById {
    fn new(dirs: &[PathBuf]) -> ById {
        fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
        }
        let mut by_id = HashMap::new();
        for dir in dirs {
            for id_dir in entries(dir)
                .filter(|d| d.is_dir())
                .flat_map(|d| entries(&d))
                .filter(|d| d.is_dir())
            {
                let Some(id) = id_dir.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if let Some(sym) = entries(&id_dir)
                    .find(|f| f.is_file() && f.extension().is_some_and(|x| x == "sym"))
                {
                    by_id.entry(id.to_ascii_uppercase()).or_insert(sym);
                }
            }
        }
        ById(by_id)
    }
}

#[async_trait::async_trait]
impl SymbolSupplier for ById {
    async fn locate_symbols(
        &self,
        module: &(dyn Module + Sync),
    ) -> Result<LocateSymbolsResult, SymbolError> {
        let path = self
            .locate_file(module, FileKind::BreakpadSym)
            .await
            .map_err(|_| SymbolError::NotFound)?;
        Ok(LocateSymbolsResult {
            symbols: SymbolFile::from_file(&path)?,
            extra_debug_info: None,
        })
    }

    async fn locate_file(
        &self,
        module: &(dyn Module + Sync),
        file_kind: FileKind,
    ) -> Result<PathBuf, FileError> {
        let id = module
            .debug_identifier()
            .filter(|_| file_kind == FileKind::BreakpadSym)
            .ok_or(FileError::NotFound)?;
        self.0
            .get(&id.breakpad().to_string().to_ascii_uppercase())
            .cloned()
            .ok_or(FileError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program's own module, named "<Unknown>" in a dump: its symbols are found by its id,
    /// under the program's name; another id finds nothing.
    #[test]
    fn a_module_without_its_name_finds_its_symbols_by_id() {
        let store = tempfile::tempdir().unwrap();
        let id = "DE257B5D861C3C3788B9A77E9E4B137A0";
        let dir = store.path().join("mistercleaner.pdb").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("mistercleaner.sym"),
            format!("MODULE windows x86_64 {id} mistercleaner.pdb\nFUNC 24220 6c 0 analyze_tick\n"),
        )
        .unwrap();
        let module = breakpad_symbols::SimpleModule::new("<Unknown>", id.parse().unwrap());
        let by_id = ById::new(&[store.path().to_path_buf()]);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let found = rt
            .block_on(by_id.locate_symbols(&module))
            .expect("found by id");
        assert_eq!(found.symbols.module_id, id);
        let other = breakpad_symbols::SimpleModule::new(
            "<Unknown>",
            "0E257B5D861C3C3788B9A77E9E4B137A0".parse().unwrap(),
        );
        assert!(rt.block_on(by_id.locate_symbols(&other)).is_err());
    }

    /// A dump names its modules' files, and a dump is anyone's to write: only a path on a local
    /// drive is ever opened. A share (`\\server\share`, `\\?\UNC\…`, `//server/…`) would
    /// have Windows sign in to that server with this account's credentials; a device
    /// (`\\.\…`, `\\?\GLOBALROOT`) is no module's file.
    #[test]
    fn only_local_drive_paths_are_opened() {
        for local in [
            r"C:\Program Files\Mister Cleaner\mistercleaner.exe",
            r"d:\build\mcl\target\debug\mistercleaner.pdb",
            r"\\?\C:\Windows\System32\ntdll.dll",
            "C:/Windows/System32/kernel32.dll",
        ] {
            assert!(local_drive_path(local), "{local}");
        }
        for remote in [
            r"\\attacker\share\x.pdb",
            r"\\attacker@SSL\share\x.pdb",
            "//attacker/share/x.pdb",
            r"\\?\UNC\attacker\share\x.pdb",
            r"\\?\unc\attacker\share\x.pdb",
            r"\\.\pipe\x",
            r"\\.\C:\x.pdb",
            r"\\?\GLOBALROOT\Device\Mup\attacker\x.pdb",
            r"\??\UNC\attacker\x.pdb",
            r"C:relative.pdb",
            "x.pdb",
            "",
        ] {
            assert!(!local_drive_path(remote), "{remote}");
        }
        // A module is read only when its file and its debug file are local; a debug file named
        // by its name alone is looked for beside the module's file.
        assert!(readable_module(r"C:\a\app.exe", Some(r"C:\a\app.pdb")));
        assert!(readable_module(r"C:\a\app.exe", Some("app.pdb")));
        assert!(readable_module(r"C:\a\app.exe", None));
        assert!(!readable_module(
            r"C:\a\app.exe",
            Some(r"\\attacker\s\app.pdb")
        ));
        assert!(!readable_module(r"\\attacker\s\app.exe", Some("app.pdb")));
        assert!(!readable_module(
            r"C:\a\app.exe",
            Some(r"\\?\UNC\attacker\s\app.pdb")
        ));
    }

    /// A device's name in any part of a path is refused: Windows 7 to 10 open the device whatever
    /// the folder, the letters' case, the extension, or the spaces and dots after it.
    #[test]
    fn device_names_are_never_opened() {
        for device in [
            r"C:\x\CON",
            r"C:\x\con",
            r"C:\x\AUX.dll",
            r"C:\x\nul.tar.gz",
            r"C:\x\PRN .pdb",
            r"C:\x\COM1",
            r"C:\x\com9.dll",
            r"C:\x\LPT1. .",
            "C:\\x\\LPT\u{b9}",
            r"C:\x\COM1:stream",
            r"C:\x\CONIN$",
            r"C:\x\conout$.txt",
            r"C:\AUX\app.exe",
            r"\\?\C:\x\CON",
            "C:/x/NUL/app.dll",
        ] {
            assert!(!local_drive_path(device), "{device}");
            assert!(!readable_module(r"C:\a\app.exe", Some(device)), "{device}");
        }
        assert!(!readable_module(r"C:\a\app.exe", Some("CON")));
        assert!(!readable_module(r"C:\a\app.exe", Some("aux.pdb")));
        for file in [
            r"C:\x\console.dll",
            r"C:\x\com.dll",
            r"C:\x\com10.dll",
            r"C:\x\lpt.pdb",
            r"C:\x\my.con",
            r"C:\auxiliary\null.dll",
        ] {
            assert!(local_drive_path(file), "{file}");
        }
    }

    #[test]
    fn file_names_from_either_kind_of_path() {
        assert_eq!(
            super::file_name(r"C:\Program Files\Mister Cleaner\mistercleaner.exe"),
            "mistercleaner.exe"
        );
        assert_eq!(super::file_name("/usr/lib/libc.so.6"), "libc.so.6");
        assert_eq!(super::file_name("plain"), "plain");
    }
}
