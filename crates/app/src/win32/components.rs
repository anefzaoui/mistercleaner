//! Windows' optional features and the packages of its capabilities, for Debloat > Windows
//! components (#30). Only reads, without administrator rights: WMI's `Win32_OptionalFeature`,
//! and the package states Windows' servicing keeps in the registry. Every call is one Windows 7
//! SP1 has.
//!
//! Each list is read whole or refused with the reason: a row that is missing here would be shown
//! as something this PC doesn't have.

use std::time::{Duration, Instant};

use mcl_debloat::components::{FIRST_WITH_CAPABILITIES, Feature, Found, Package, Why, wanted};
use mcl_sysinfo::os::{View, Wmi, WmiError, WmiRow};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND,
    ERROR_SUCCESS,
};

use super::RegKeyHandle;

/// How long the features are waited for: less than the page waits for both lists, so that the
/// capabilities are shown when WMI doesn't answer.
/// WMI's usual 15 seconds may be too few: Windows looks at each feature for this answer.
pub const FEATURES_LIMIT: Duration = Duration::from_secs(45);

const FEATURES: &str = "SELECT Name, Caption, InstallState FROM Win32_OptionalFeature";

/// Where servicing keeps its packages: a key for each, with its `CurrentState`.
const PACKAGES: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\Packages";

/// A key servicing makes while something it did waits for a restart.
const RESTART: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending";

const CURRENT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// Windows has thousands of packages. More than this isn't a list of them.
const MOST_KEYS: usize = 200_000;

/// What this PC has. The two lists don't depend on each other: one that fails leaves the other.
pub fn found() -> Found {
    let build = super::build_number();
    if build == 0 {
        tracing::warn!("Debloat: Windows' build number couldn't be read");
    }
    let packages = if build < FIRST_WITH_CAPABILITIES {
        Err(Why::Missing)
    } else {
        packages(View::Native, PACKAGES)
    };
    Found {
        build,
        edition: super::reg_string(CURRENT, "EditionID"),
        // Only a key that is there says yes; one that can't be read says nothing.
        restart: open(View::Native, RESTART).is_ok(),
        features: features(),
        packages,
    }
}

/// Every optional feature Windows lists to this account.
fn features() -> Result<Vec<Feature>, Why> {
    let started = Instant::now();
    let late = || started.elapsed() >= FEATURES_LIMIT;
    let rows = super::wmi::query_whole_for(r"ROOT\CIMV2", FEATURES, FEATURES_LIMIT, &late)
        .map_err(|e| {
            tracing::warn!("Debloat: Windows gave no list of its features: {}", e.why());
            why(e)
        })?;
    features_of(&rows)
}

fn why(e: WmiError) -> Why {
    match e {
        WmiError::Missing => Why::Missing,
        WmiError::Denied => Why::Denied,
        WmiError::TimedOut => Why::TimedOut,
        WmiError::Failed(_) => Why::Failed,
    }
}

/// The features in WMI's answer: all of them, or an error. A state that isn't a number is not
/// known; a row without a name leaves the list without one of its features.
fn features_of(rows: &[WmiRow]) -> Result<Vec<Feature>, Why> {
    let text = |row: &WmiRow, name: &str| match row.get(name) {
        Some(Wmi::Text(t)) if !t.trim().is_empty() => Some(t.clone()),
        _ => None,
    };
    let of = |row: &WmiRow| {
        let Some(name) = text(row, "Name") else {
            tracing::warn!("Debloat: Windows gave a feature without a name");
            return Err(Why::Failed);
        };
        Ok(Feature {
            name,
            caption: text(row, "Caption"),
            state: match row.get("InstallState") {
                Some(Wmi::Int(n)) => Some(*n),
                _ => None,
            },
        })
    };
    rows.iter().map(of).collect()
}

/// The packages under `key` that belong to a capability the page lists, each with its state.
fn packages(view: View, key: &str) -> Result<Vec<Package>, Why> {
    let said = |code: u32| {
        tracing::warn!("Debloat: Windows' packages couldn't be listed: error {code}");
        match code {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Why::Missing,
            ERROR_ACCESS_DENIED => Why::Denied,
            _ => Why::Failed,
        }
    };
    let h = open(view, key).map_err(said)?;
    let names = steady(|| look(&h), || names(|i| name_at(&h, i))).map_err(|e| match e {
        Unlisted::Windows(code) => said(code),
        Unlisted::Moving => {
            tracing::warn!("Debloat: Windows' packages changed while they were listed");
            Why::Failed
        }
        Unlisted::TooMany => {
            tracing::warn!("Debloat: more than {MOST_KEYS} packages");
            Why::Failed
        }
    })?;
    if names.is_empty() {
        return Err(Why::Empty);
    }
    let own = names.into_iter().filter(|n| wanted(n));
    Ok(own
        .map(|name| Package {
            // One whose state can't be read, or isn't there, is not known: never "not added".
            state: number(view, &format!(r"{key}\{name}"), "CurrentState"),
            name,
        })
        .collect())
}

/// Why a key's subkeys aren't known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unlisted {
    /// Windows' error code.
    Windows(u32),
    /// The list changed each time it was read.
    Moving,
    TooMany,
}

/// How many subkeys a key has, and when it last changed.
type Look = (u32, u64);

/// The names `list` gives, when `look` says the same before and after and as many: a key added
/// or removed meanwhile moves the others' places, and one could be passed over. Read again once.
fn steady(
    look: impl Fn() -> Result<Look, u32>,
    list: impl Fn() -> Result<Vec<String>, Unlisted>,
) -> Result<Vec<String>, Unlisted> {
    for _ in 0..2 {
        let before = look().map_err(Unlisted::Windows)?;
        let names = list()?;
        let after = look().map_err(Unlisted::Windows)?;
        if before == after && names.len() == before.0 as usize {
            return Ok(names);
        }
    }
    Err(Unlisted::Moving)
}

/// Every name `at` gives, from 0 until it says there are no more. Any other answer refuses the
/// whole list.
fn names(at: impl Fn(u32) -> Result<String, u32>) -> Result<Vec<String>, Unlisted> {
    let mut out = Vec::new();
    for i in 0.. {
        match at(i) {
            Err(ERROR_NO_MORE_ITEMS) => break,
            Err(code) => return Err(Unlisted::Windows(code)),
            Ok(_) if out.len() >= MOST_KEYS => return Err(Unlisted::TooMany),
            Ok(name) => out.push(name),
        }
    }
    Ok(out)
}

/// A key opened for reading its subkeys' names; Windows' error code when it can't be.
fn open(view: View, key: &str) -> Result<RegKeyHandle, u32> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
        KEY_WOW64_32KEY, KEY_WOW64_64KEY, RegOpenKeyExW,
    };
    let (root, flag) = match view {
        View::Native => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        View::Wow32 => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        View::User => (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
    };
    let path = super::wide(key);
    let access = KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | flag;
    let mut h: HKEY = std::ptr::null_mut();
    // SAFETY: `path` is NUL-terminated and outlives the call; `h` receives the opened key,
    // which RegKeyHandle closes.
    match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut h) } {
        ERROR_SUCCESS => Ok(RegKeyHandle(h)),
        code => Err(code),
    }
}

/// How many subkeys an open key has, and when it last changed.
fn look(h: &RegKeyHandle) -> Result<Look, u32> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Registry::RegQueryInfoKeyW;
    let mut count = 0u32;
    let mut changed = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: an open key; the count and the time are written, nothing else is asked for.
    let r = unsafe {
        RegQueryInfoKeyW(
            h.0,
            null_mut(),
            null_mut(),
            null(),
            &mut count,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut changed,
        )
    };
    let time = (u64::from(changed.dwHighDateTime) << 32) | u64::from(changed.dwLowDateTime);
    if r == ERROR_SUCCESS {
        Ok((count, time))
    } else {
        Err(r)
    }
}

/// The name of an open key's subkey number `i`.
fn name_at(h: &RegKeyHandle, i: u32) -> Result<String, u32> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::RegEnumKeyExW;
    // A key's name has 255 characters at most.
    let mut name = [0u16; 256];
    let mut len = name.len() as u32;
    // SAFETY: an open key; `name` holds `len` characters; nothing else is asked for.
    let r = unsafe {
        RegEnumKeyExW(
            h.0,
            i,
            name.as_mut_ptr(),
            &mut len,
            null(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    if r == ERROR_SUCCESS {
        Ok(String::from_utf16_lossy(&name[..len as usize]))
    } else {
        Err(r)
    }
}

/// A value that is a 32-bit number; none when it isn't there, is something else or can't be read.
fn number(view: View, key: &str, value: &str) -> Option<u32> {
    match super::reg_in(view, key, value) {
        Some(mcl_sysinfo::cpu::RegValue::Dword(n)) => Some(n),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
