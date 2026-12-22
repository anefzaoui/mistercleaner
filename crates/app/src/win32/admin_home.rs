//! The administrators' folder: where an elevated copy keeps what no other program may change or
//! read, the change engine's journal (`changes`) and each account's settings, logs and crash
//! reports (`<SID>`) (#177, #19).
//!
//! `%ProgramData%\Mister Cleaner-<16 random hex digits>`. Every account may add a folder to
//! `%ProgramData%`, so one with a fixed name could be made first by any program, and would then be
//! refused for ever. This one's name can't be known before it is there: it is made with its access
//! rule in the same call, never taken over when the name exists, and then written down in
//! `HKLM\SOFTWARE\Mister Cleaner`, which every account can read and only administrators can write
//! (the names alone, never a path; the key keeps the rule it inherits).
//!
//! - [`take`], in an elevated copy: the folder written down, checked as the engine's folder is
//!   (`mcl_changes::System::secure_dir`: from `%ProgramData%` down, owner and rule, no link) and held
//!   open; made where there is none. One that fails the check for who can change it isn't used and
//!   nothing in it is touched: a new one is made, and the old name stays written down as an earlier
//!   one.
//! - [`find`], in any copy: where they are, the earlier ones too. It judges and makes nothing.

use super::changes::{Rules, Win32System, make_new, program_data, secure_folder};
use mcl_changes::{ErrorKind, RegKey, RegRoot, RegValue, System};
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};

const PREFIX: &str = "Mister Cleaner-";
/// The value with the folder's name (`REG_SZ`).
const NOW: &str = "AdminFolder";
/// The value with the names of the earlier ones (`REG_MULTI_SZ`).
const BEFORE: &str = "AdminFoldersBefore";
const REG_MULTI_SZ: u32 = 7;

/// The administrators' folder, held open while this lives: it can't be renamed, removed or
/// replaced meanwhile.
#[derive(Debug)]
pub struct AdminHome {
    dir: PathBuf,
    /// The folder written down that wasn't used, and why, for the log and the page.
    refused: Option<(PathBuf, String)>,
    _held: Vec<OwnedHandle>,
}

impl AdminHome {
    // For the tests, and the change engine once the app uses it.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The change engine's folder in it. Not made here: the engine makes and checks its own.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn changes(&self) -> PathBuf {
        self.dir.join("changes")
    }

    /// The folder of the account `sid` in it (settings, logs, crash reports). Not made here.
    pub fn account(&self, sid: &str) -> PathBuf {
        self.dir.join(sid)
    }

    pub fn refused(&self) -> Option<&(PathBuf, String)> {
        self.refused.as_ref()
    }
}

/// Where the administrators' folders are, as they are written down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub now: Option<PathBuf>,
    /// Those not used any more: what they hold is still there.
    pub before: Vec<PathBuf>,
}

impl Found {
    /// All of them: Mister Cleaner's own, nothing cleans there.
    pub fn all(&self) -> impl Iterator<Item = &PathBuf> {
        self.now.iter().chain(&self.before)
    }
}

/// The administrators' folder, for an elevated copy; else why there is none, in words for the log.
pub fn take() -> Result<AdminHome, String> {
    if super::is_elevated() != Some(true) {
        return Err("the administrators' folder is for a copy started as administrator".into());
    }
    let _one_at_a_time = Turn::wait(r"Global\MisterCleaner.AdminFolder", &[], TURN);
    take_in(&Rules::default(), &Record::real(), &mut new_name)
}

/// The folder of this run, taken once and held until the app ends; or why there is none.
pub fn of_this_run() -> Result<&'static AdminHome, String> {
    static HOME: std::sync::OnceLock<Result<AdminHome, String>> = std::sync::OnceLock::new();
    HOME.get_or_init(take).as_ref().map_err(Clone::clone)
}

/// Where the administrators' folders are.
pub fn find() -> Result<Found, String> {
    let top = program_data().map_err(|e| e.to_string())?;
    find_in(&top, &Record::real())
}

fn find_in(top: &Path, record: &Record) -> Result<Found, String> {
    let names = record.read()?;
    Ok(Found {
        now: names.now.map(|n| top.join(n)),
        before: names.before.iter().map(|n| top.join(n)).collect(),
    })
}

/// [`take`] with the rules `rules`, the names in `record` and new ones from `name`.
fn take_in(
    rules: &Rules,
    record: &Record,
    name: &mut dyn FnMut() -> String,
) -> Result<AdminHome, String> {
    let top = rules.top().map_err(|e| e.to_string())?;
    let mut names = record.read()?;
    let mut refused = None;
    if let Some(now) = &names.now {
        let dir = top.join(now);
        match secure_folder(&dir, rules) {
            Ok(held) => {
                return Ok(AdminHome {
                    dir,
                    refused: None,
                    _held: held,
                });
            }
            // Judged: someone else can change it. Anything else (busy, a drive that fails) passes,
            // and is no reason to leave it for a new one.
            Err(e) if e.kind == ErrorKind::AccessDenied => refused = Some((dir, e.to_string())),
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    let (new, dir) = make(&top, rules, name)?;
    // Removed again when it can't be used: empty, and just made here.
    let given_up = |why: String| {
        let _ = std::fs::remove_dir(&dir);
        why
    };
    // Refused too: what is above it is at fault (`%ProgramData%` itself), and a new folder at each
    // start wouldn't help.
    let held =
        secure_folder(&dir, rules).map_err(|e| given_up(format!("{}: {e}", dir.display())))?;
    if let Some(old) = names.now.replace(new)
        && !names.before.contains(&old)
    {
        names.before.push(old);
    }
    if let Err(why) = record.write(&names) {
        drop(held);
        return Err(given_up(why));
    }
    Ok(AdminHome {
        dir,
        refused,
        _held: held,
    })
}

/// A new folder in `top`: its name and path. A name that is taken is passed for another, whatever has
/// it.
fn make(
    top: &Path,
    rules: &Rules,
    name: &mut dyn FnMut() -> String,
) -> Result<(String, PathBuf), String> {
    for _ in 0..8 {
        let name = name();
        match make_new(top, &name, rules) {
            Ok(()) => {
                let dir = top.join(&name);
                return Ok((name, dir));
            }
            Err(e) if e.kind == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("the administrators' folder can't be made: {e}")),
        }
    }
    Err("the administrators' folder can't be made: every name tried is taken".into())
}

fn new_name() -> String {
    format!("{PREFIX}{}", &mcl_ipc::random_token()[..16])
}

/// Whether `name` is one of these folders': a damaged record names no other place.
fn is_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|end| end.len() == 16 && end.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The names written down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Names {
    now: Option<String>,
    before: Vec<String>,
}

/// The key they are written down in.
struct Record(RegKey);

impl Record {
    fn real() -> Record {
        Record(RegKey::new(
            RegRoot::LocalMachine,
            r"SOFTWARE\Mister Cleaner",
        ))
    }

    /// The names in it, those that aren't one left out. An error when it can't be read: it is not
    /// "none", which would make a new folder.
    fn read(&self) -> Result<Names, String> {
        let sys = Win32System::new();
        let texts = |value: &str| {
            sys.reg_value(&self.0, value)
                .map(|v| v.map_or_else(Vec::new, |v| texts_of(&v)))
                .map_err(|e| format!(r"{}\{value} can't be read: {e}", self.0))
        };
        let now = texts(NOW)?.into_iter().next();
        let mut before = texts(BEFORE)?;
        before.retain(|n| is_name(n) && Some(n) != now.as_ref());
        Ok(Names {
            now: now.filter(|n| is_name(n)),
            before,
        })
    }

    /// The earlier names first: cut between the two, a folder is written down twice, never lost.
    fn write(&self, names: &Names) -> Result<(), String> {
        let mut sys = Win32System::new();
        let mut set = |name: &str, kind: u32, text: String| {
            let data = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            sys.reg_set_value(&self.0, name, &RegValue { kind, data })
                .map_err(|e| format!(r"{}\{name} can't be written: {e}", self.0))
        };
        if !names.before.is_empty() {
            let list: String = names.before.iter().map(|n| format!("{n}\0")).collect();
            set(BEFORE, REG_MULTI_SZ, format!("{list}\0"))?;
        }
        if let Some(now) = &names.now {
            set(NOW, RegValue::SZ, format!("{now}\0"))?;
        }
        Ok(())
    }
}

/// The texts of a `REG_SZ` or `REG_MULTI_SZ` value; none for one of another type.
fn texts_of(value: &RegValue) -> Vec<String> {
    if ![RegValue::SZ, REG_MULTI_SZ].contains(&value.kind) {
        return Vec::new();
    }
    let (units, _) = value.data.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|&c| u16::from_le_bytes(c)).collect();
    units
        .split(|&c| c == 0)
        .filter(|t| !t.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// This copy's turn to look the folder up and make it: two copies started at once would each make
/// one, and the first one's would be lost from the record.
struct Turn(Option<OwnedHandle>);

/// How long another copy is waited for: what it does takes milliseconds.
const TURN: std::time::Duration = std::time::Duration::from_secs(5);

impl Turn {
    /// Waited for, `limit` at most, behind the lock `name`, which only administrators can open. Any program may have
    /// taken the name for a lock of its own, to keep this one waiting: one whose owner isn't trusted
    /// (`more`: tests' own account) isn't waited for. Without the lock the work is done all the same: what
    /// may come of it is an empty folder nobody uses, not a start without settings.
    fn wait(name: &str, more: &[String], limit: std::time::Duration) -> Turn {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows_sys::Win32::Security::Authorization::SE_KERNEL_OBJECT;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        // (Tests, which may not run elevated, make one of their own account's.)
        let rule = match more {
            [] => "O:BAD:P(A;;GA;;;BA)(A;;GA;;;SY)".to_owned(),
            [own, ..] => format!("O:{own}D:P(A;;GA;;;{own})"),
        };
        let Ok(sd) = super::Descriptor::of(&rule) else {
            return Turn(None);
        };
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };
        let name = super::wide(name);
        // SAFETY: the attributes, their descriptor and the NUL-terminated name outlive the call.
        let h = unsafe { CreateMutexW(&attributes, 0, name.as_ptr()) };
        if h.is_null() {
            return Turn(None);
        }
        // SAFETY: a handle just opened, owned once.
        let h = unsafe { OwnedHandle::from_raw_handle(h) };
        let owner = super::owner_of_a(SE_KERNEL_OBJECT, &h);
        if !owner.is_some_and(|o| super::ADMIN_OWNERS.contains(&o.as_str()) || more.contains(&o)) {
            return Turn(None);
        }
        // SAFETY: an open lock's handle.
        match unsafe { WaitForSingleObject(h.as_raw_handle(), limit.as_millis() as u32) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Turn(Some(h)),
            _ => Turn(None),
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        if let Some(h) = &self.0 {
            // SAFETY: the lock this thread waited for and has.
            unsafe { windows_sys::Win32::System::Threading::ReleaseMutex(h.as_raw_handle()) };
        }
    }
}

#[cfg(test)]
mod tests;
