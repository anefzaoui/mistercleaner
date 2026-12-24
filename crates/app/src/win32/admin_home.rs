//! The administrators' folder: where an elevated copy keeps what no program without administrator
//! rights may change or read: the change engine's journal (`changes`) and each account's settings, logs
//! and crash reports (`<SID>`) (#177, #19).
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
//!   one. Only that judgement leaves a folder: one Windows doesn't let us look at now, or that is in
//!   use, is an error, and stays the one written down.
//! - [`find`], in any copy: where they are, the earlier ones too. It judges and makes nothing.
//!
//! What it doesn't do:
//! - Programs that do have administrator rights can do anything there. With UAC switched off those are
//!   all the programs of an administrator's account.
//! - A folder found again is checked for who can change it, not for who can read it: one that an
//!   administrator opened to others for reading is used as it is.
//! - No page removes the folders or the key: the uninstaller does, through [`remove`]
//!   (win32/removal.rs). A start cut off between
//!   making a folder and writing it down leaves an empty one that no record names. And only names are
//!   written down: when Windows' `%ProgramData%` is moved, a folder in the old place isn't known any
//!   more.

use super::changes::{
    NotSecure, Rules, Win32System, flush_key, make_new, may_delete, program_data, secure_folder,
    secure_top,
};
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
    let turn = Turn::wait(r"Global\MisterCleaner.AdminFolder", &[], TURN);
    let no_turn = turn.as_ref().err().copied();
    take_in(&Rules::default(), &Record::real(), no_turn, &mut new_name)
}

/// The folder of this run, taken once and held until the app ends; or why there is none.
pub fn of_this_run() -> Result<&'static AdminHome, String> {
    static HOME: std::sync::OnceLock<Result<AdminHome, String>> = std::sync::OnceLock::new();
    HOME.get_or_init(take).as_ref().map_err(Clone::clone)
}

/// The folder they are all in, `%ProgramData%` as Windows gives it.
pub fn above() -> Result<PathBuf, String> {
    program_data().map_err(|e| e.to_string())
}

/// Where the administrators' folders are.
pub fn find() -> Result<Found, String> {
    let top = above()?;
    find_in(&top, &Record::real())
}

fn find_in(top: &Path, record: &Record) -> Result<Found, String> {
    let names = record.read()?;
    Ok(Found {
        now: names.now.map(|n| top.join(n)),
        before: names.before.iter().map(|n| top.join(n)).collect(),
    })
}

/// [`take`] with the rules `rules`, the names in `record` and new ones from `name`. With `no_turn` the
/// folder written down is used, but no new one is made: another copy may be writing one down now, and
/// what is put in the one whose name is lost would be lost with it.
fn take_in(
    rules: &Rules,
    record: &Record,
    no_turn: Option<NoTurn>,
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
            Err(NotSecure::Unsafe(why)) => refused = Some((dir, why)),
            // No judgement of the folder: it passes, and is no reason to leave it for a new one.
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    if let Some(no_turn) = no_turn {
        return Err(match refused {
            Some((_, why)) => format!("{why}, and a new one can't be made safely now: {no_turn}"),
            None => format!("it can't be made safely now: {no_turn}"),
        });
    }
    // Judged first, and held: a link in its place would have the folder made where it leads.
    let above = secure_top(rules).map_err(|e| e.to_string())?;
    let above = above.last().ok_or("%ProgramData% isn't a folder")?;
    let new = make(above, rules, name)?;
    let dir = top.join(&new);
    // Removed again when it can't be used: empty, and just made here.
    let given_up = |why: String| {
        let _ = std::fs::remove_dir(&dir);
        why
    };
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

/// Whether anything of the administrators' folders is on this PC: one of the folders written down, or
/// only the key. What can't be looked at counts as there.
pub fn any() -> bool {
    match above() {
        Ok(top) => any_in(&top, &Record::real()),
        Err(_) => true,
    }
}

fn any_in(top: &Path, record: &Record) -> bool {
    let sys = Win32System::new();
    let folder = |dir: &PathBuf| !matches!(sys.file_id(dir), Ok(None));
    !matches!(sys.reg_key(&record.0), Ok(None))
        || find_in(top, record).map_or(true, |found| found.all().any(folder))
}

/// What a removal left where it was, each with why.
pub type Left = Vec<(PathBuf, String)>;

/// Removes the administrators' folders written down with all they hold (for good: the change engine's
/// undo data too), then the key; an elevated copy only. A folder that fails the check of [`take`] is
/// left untouched, and stays written down. While one is in use none is removed: a copy runs.
pub fn remove() -> Result<Left, String> {
    if super::is_elevated() != Some(true) {
        return Err("only a copy started as administrator can remove them".into());
    }
    // No copy makes one, or writes one down, meanwhile.
    let _turn = Turn::wait(r"Global\MisterCleaner.AdminFolder", &[], TURN)
        .map_err(|why| format!("nothing was removed: {why}"))?;
    remove_in(&Rules::default(), &Record::real())
}

fn remove_in(rules: &Rules, record: &Record) -> Result<Left, String> {
    let top = rules.top().map_err(|e| e.to_string())?;
    let names = record.read()?;
    let mut sys = Win32System::new();
    let (mut going, mut left) = (Vec::new(), Left::new());
    let mut names: Vec<String> = names.now.into_iter().chain(names.before).collect();
    // One name written down twice (a write cut off between its two values) is one folder.
    names.sort();
    names.dedup();
    for name in &names {
        let dir = top.join(name);
        // Looked for first: the check below makes a folder that is missing.
        let id = match sys.file_id(&dir) {
            Ok(None) => continue,
            Ok(Some(id)) => id,
            Err(e) => {
                left.push((dir, e.to_string()));
                continue;
            }
        };
        // Judged, and let go of again: held, it couldn't be deleted. Only administrators can change it
        // from here on, and what is deleted must still be the folder with this identity.
        if let Err(why) = secure_folder(&dir, rules) {
            left.push((dir, why.to_string()));
            continue;
        }
        if let Err(e) = may_delete(&dir) {
            return Err(format!("nothing was removed: {}: {e}", dir.display()));
        }
        going.push((dir, id));
    }
    for (dir, id) in going {
        if let Err(e) = sys.delete_tree(&dir, id) {
            left.push((dir, e.to_string()));
        }
    }
    record.keep_only(&left)?;
    Ok(left)
}

/// A new folder in the folder open as `top`: its name. A name that is taken is passed for another,
/// whatever has it.
fn make(
    top: &OwnedHandle,
    rules: &Rules,
    name: &mut dyn FnMut() -> String,
) -> Result<String, String> {
    for _ in 0..8 {
        let name = name();
        match make_new(top, &name, rules) {
            Ok(()) => return Ok(name),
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
        // On the disk before anything is put in the folder: a journal whose folder's name a power cut
        // took back would be lost.
        flush_key(&self.0).map_err(|e| format!("{}: {e}", self.0))
    }

    /// Only the folders `left` stay written down, as earlier ones: a name whose folder is gone could be
    /// taken by any program. With none left the key goes, with all in it.
    fn keep_only(&self, left: &Left) -> Result<(), String> {
        let mut sys = Win32System::new();
        let gone = |r: mcl_changes::SysResult<()>| match r {
            Err(e) if e.kind != ErrorKind::NotFound => Err(format!("{}: {e}", self.0)),
            _ => Ok(()),
        };
        if left.is_empty() {
            return gone(sys.reg_delete_key(&self.0));
        }
        let name = |dir: &PathBuf| Some(dir.file_name()?.to_string_lossy().into_owned());
        let before = left.iter().filter_map(|(dir, _)| name(dir)).collect();
        self.write(&Names { now: None, before })?;
        gone(sys.reg_delete_value(&self.0, NOW))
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
#[derive(Debug)]
struct Turn(OwnedHandle);

/// Why this copy has no turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoTurn {
    /// The lock's name is taken by a program whose lock isn't trusted.
    Taken,
    /// Another copy still has it when the wait is over.
    Late,
    /// Windows gives none.
    Failed,
}

impl std::fmt::Display for NoTurn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NoTurn::Taken => "another program has taken the name of the lock that keeps two copies from making it \
                 at once (when that program has ended, or after a restart, it works again)",
            NoTurn::Late => "another copy is still at it",
            NoTurn::Failed => "the lock for it can't be had",
        })
    }
}

/// How long another copy is waited for: what it does takes milliseconds.
const TURN: std::time::Duration = std::time::Duration::from_secs(5);

impl Turn {
    /// Waited for, `limit` at most, behind the lock `name`, which only administrators can open. Any
    /// program may have taken the name for a lock of its own, to keep this one waiting: one whose owner
    /// isn't trusted (`more`: tests' own account) isn't waited for. Without a turn no folder is made
    /// ([`take_in`]).
    fn wait(name: &str, more: &[String], limit: std::time::Duration) -> Result<Turn, NoTurn> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::Security::Authorization::SE_KERNEL_OBJECT;
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        // (Tests, which may not run elevated, make one of their own account's.)
        let rule = match more {
            [] => "O:BAD:P(A;;GA;;;BA)(A;;GA;;;SY)".to_owned(),
            [own, ..] => format!("O:{own}D:P(A;;GA;;;{own})"),
        };
        let Ok(sd) = super::Descriptor::of(&rule) else {
            return Err(NoTurn::Failed);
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
            return Err(NoTurn::Failed);
        }
        // SAFETY: a handle just opened, owned once.
        let h = unsafe { OwnedHandle::from_raw_handle(h) };
        let owner = super::owner_of_a(SE_KERNEL_OBJECT, &h);
        if !owner.is_some_and(|o| super::ADMIN_OWNERS.contains(&o.as_str()) || more.contains(&o)) {
            return Err(NoTurn::Taken);
        }
        // SAFETY: an open lock's handle.
        match unsafe { WaitForSingleObject(h.as_raw_handle(), limit.as_millis() as u32) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Turn(h)),
            WAIT_TIMEOUT => Err(NoTurn::Late),
            _ => Err(NoTurn::Failed),
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the lock this thread waited for and has.
        unsafe { windows_sys::Win32::System::Threading::ReleaseMutex(self.0.as_raw_handle()) };
    }
}

#[cfg(test)]
mod tests;
