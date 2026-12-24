//! Whether a shortcut (`.lnk`) surely leads nowhere, read from its own bytes as Microsoft documents
//! them ([MS-SHLLINK], Shell Link Binary File Format).
//!
//! "Surely" is narrow, as a shortcut that works must never be listed. It leads nowhere when it names a
//! place on Windows' own drive, which was a fixed one when it was made, outside the Windows folder,
//! and nothing is there. Every other one is left alone:
//! - to a share, or another drive: that may only be unplugged, locked or switched off;
//! - with a link among the folders on the way: what is behind it may only be away;
//! - into the Windows folder: a 32-bit copy of ours doesn't see all of it;
//! - to what isn't a file (a Store app, a printer, a page of the Control Panel);
//! - of a program that Windows installs at its first start, or whose path has a variable;
//! - whose place can't be looked at, or whose bytes aren't as documented.
//!
//! Windows can find the target of some shortcuts again after it was moved. We don't ask it to: that
//! can search the drive and rewrite the shortcut. Such a one is listed, which is why the item asks
//! first and has an undo.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::analyze::Disk;
use crate::analyze::fold_path;
use crate::env::Env;

/// No shortcut needs more; what lies behind it isn't read.
const MOST_BYTES: u64 = 256 * 1024;

const HEADER: usize = 0x4C;
/// The class id every shortcut starts with, after its header's size.
const CLASS: [u8; 16] = [
    0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];

// The header's flags.
const HAS_ID_LIST: u32 = 1;
const HAS_LINK_INFO: u32 = 1 << 1;
const FORCE_NO_LINK_INFO: u32 = 1 << 8;
const HAS_EXPANDABLE: u32 = 1 << 9;
const HAS_INSTALLER_ID: u32 = 1 << 12;

const DRIVE_FIXED: u32 = 3;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// A text of one byte for each character. Only plain ASCII: what another byte stands for depends on
/// the language of the Windows that wrote it.
fn ascii_at(b: &[u8], at: usize) -> Option<String> {
    let rest = b.get(at..)?;
    let text = &rest[..rest.iter().position(|c| *c == 0)?];
    text.is_ascii()
        .then(|| text.iter().map(|c| char::from(*c)).collect())
}

fn wide_at(b: &[u8], at: usize) -> Option<String> {
    let units: Vec<u16> = b
        .get(at..)?
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    let end = units.iter().position(|u| *u == 0)?;
    String::from_utf16(&units[..end]).ok()
}

/// The full path on a fixed drive that a shortcut names, if that is what it names.
fn fixed_target(b: &[u8]) -> Option<String> {
    if u32_at(b, 0)? as usize != HEADER || b.get(4..20)? != CLASS {
        return None;
    }
    let flags = u32_at(b, 0x14)?;
    if flags & HAS_LINK_INFO == 0
        || flags & (FORCE_NO_LINK_INFO | HAS_EXPANDABLE | HAS_INSTALLER_ID) != 0
    {
        return None;
    }
    let mut at = HEADER;
    if flags & HAS_ID_LIST != 0 {
        at += 2 + usize::from(u16_at(b, at)?);
    }
    let size = u32_at(b, at)? as usize;
    let info = b.get(at..at.checked_add(size)?)?;
    // One local place, and no share.
    let header = u32_at(info, 4)?;
    if u32_at(info, 8)? & 3 != 1 {
        return None;
    }
    let volume = u32_at(info, 12)? as usize;
    if u32_at(info, volume.checked_add(4)?)? != DRIVE_FIXED {
        return None;
    }
    let (base, rest) = if header >= 0x24 {
        (
            wide_at(info, u32_at(info, 28)? as usize)?,
            wide_at(info, u32_at(info, 32)? as usize)?,
        )
    } else {
        (
            ascii_at(info, u32_at(info, 16)? as usize)?,
            ascii_at(info, u32_at(info, 24)? as usize)?,
        )
    };
    Some(match rest.is_empty() {
        true => base,
        false => format!("{}\\{rest}", base.trim_end_matches('\\')),
    })
}

/// Whether the shortcut at `path` surely leads nowhere (see above). Looks at the shortcut and at the
/// one place it names.
pub(crate) fn leads_nowhere(path: &Path, env: &Env, disk: &mut Disk) -> bool {
    let first = |name: &str| env.get(name).and_then(|v| v.first());
    let (Some(drive), Some(windows)) = (first("SystemDrive"), first("WinDir")) else {
        return false;
    };
    let Some(target) = read(path, disk).as_deref().and_then(fixed_target) else {
        return false;
    };
    is_missing(&target, drive, windows, disk)
}

/// Whether a name, with or without an ending, is one Windows keeps for a device.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || port.is_some_and(|n| n.chars().count() == 1)
}

/// Whether nothing is at `target`, a place on Windows' drive and outside its folder. Any doubt is a no.
pub(crate) fn is_missing(target: &str, drive: &str, windows: &str, disk: &mut Disk) -> bool {
    let named = target.replace('/', "\\");
    let names: Vec<&str> = named.trim_end_matches('\\').split('\\').collect();
    let on = |path: &str| path.get(..2).map(str::to_ascii_lowercase);
    let plain = names.len() > 1
        && names[0].len() == 2
        && names[0].ends_with(':')
        && names[1..].iter().all(|n| {
            !n.is_empty()
                && !n.contains([':', '*', '?', '"', '<', '>', '|'])
                && !n.contains(char::is_control)
                && !n.ends_with(['.', ' '])
                // A short name can be the Windows folder's; a device's name can open the device.
                && !n.contains('~')
                && !is_device(n)
        });
    if !plain || on(&named) != on(drive) {
        return false;
    }
    let target = PathBuf::from(names.join("\\"));
    let (at, windows) = (fold_path(&target), fold_path(Path::new(windows)));
    if crate::analyze::under(&at, windows.trim_end_matches('\\')) {
        return false;
    }
    disk.is_missing(&target)
}

/// The shortcut's bytes; none when it can't be read, or when reading it would fetch it from the
/// cloud.
fn read(path: &Path, disk: &mut Disk) -> Option<Vec<u8>> {
    if !disk.is_here(path) {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MOST_BYTES).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A shortcut's bytes: to `target`, on a drive of the kind `drive`, with these extra flags.
    pub(crate) fn made(target: &str, drive: u32, flags: u32, wide: bool) -> Vec<u8> {
        let mut b = vec![0u8; HEADER];
        b[0] = HEADER as u8;
        b[4..20].copy_from_slice(&CLASS);
        b[0x14..0x18].copy_from_slice(&(HAS_ID_LIST | HAS_LINK_INFO | flags).to_le_bytes());
        // An id list of one made-up entry, which nothing here reads.
        b.extend([5, 0, 3, 0, 9, 0, 0]);
        let header: u32 = if wide { 0x24 } else { 0x1C };
        let volume = header;
        let base = volume + 0x11;
        let mut texts = target.as_bytes().to_vec();
        texts.push(0);
        let rest = base + texts.len() as u32;
        texts.push(0);
        let base_wide = base + texts.len() as u32;
        if wide {
            texts.extend(target.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        let rest_wide = base + texts.len() as u32;
        if wide {
            texts.extend([0, 0]);
        }
        let size = base + texts.len() as u32;
        let mut info: Vec<u32> = vec![size, header, 1, volume, base, 0, rest];
        if wide {
            info.extend([base_wide, rest_wide]);
        }
        b.extend(info.iter().flat_map(|n| n.to_le_bytes()));
        b.extend(
            [0x11u32, drive, 7, 0x10]
                .iter()
                .flat_map(|n| n.to_le_bytes()),
        );
        b.push(0);
        b.extend(texts);
        b
    }

    #[test]
    fn a_shortcut_names_its_target() {
        let at = r"C:\Apps\Old\old.exe";
        assert_eq!(fixed_target(&made(at, 3, 0, false)).as_deref(), Some(at));
        let far = r"C:\Apps\Čaj\old.exe";
        assert_eq!(fixed_target(&made(far, 3, 0, true)).as_deref(), Some(far));
        // The text of one byte for each character isn't guessed at.
        assert_eq!(fixed_target(&made(far, 3, 0, false)), None);
    }

    #[test]
    fn what_a_shortcut_does_not_say_plainly_is_no_target() {
        let at = r"C:\Apps\Old\old.exe";
        // Removable, on the network, a CD.
        for drive in [0, 1, 2, 4, 5, 6] {
            assert_eq!(fixed_target(&made(at, drive, 0, false)), None, "{drive}");
        }
        for flag in [FORCE_NO_LINK_INFO, HAS_EXPANDABLE, HAS_INSTALLER_ID] {
            assert_eq!(fixed_target(&made(at, 3, flag, false)), None, "{flag:#x}");
        }
        let whole = made(at, 3, 0, true);
        for end in 0..whole.len() {
            assert_eq!(fixed_target(&whole[..end]), None, "cut at {end}");
        }
        // Any one byte that is wrong gives another answer or none, never a panic.
        for n in 0..whole.len() {
            for byte in [0, 1, 0x7F, 0xFF] {
                let mut other = whole.clone();
                other[n] = byte;
                let _ = fixed_target(&other);
            }
        }
        assert_eq!(
            fixed_target(b"[InternetShortcut]\r\nURL=https://example.org/"),
            None
        );
    }

    #[test]
    fn only_a_plain_place_on_windows_drive_can_be_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = crate::real_path(tmp.path()).unwrap();
        let root = root.display().to_string();
        let windows = format!(r"{root}\Windows");
        std::fs::write(format!(r"{root}\there.exe"), b"x").unwrap();
        let mut disk = Disk::default();
        let mut missing = |target: &str| is_missing(target, &root, &windows, &mut disk);
        assert!(missing(&format!(r"{root}\gone.exe")));
        assert!(missing(&format!(r"{root}\gone\deep\x.exe")));
        let other = if root.starts_with(['q', 'Q']) {
            "R"
        } else {
            "Q"
        };
        for left in [
            format!(r"{root}\there.exe"),
            format!(r"{root}\there.exe\below"),
            format!(r"{root}\GONE~1\x.exe"),
            format!(r"{root}\gone\Nul.txt"),
            root.clone(),
            format!(r"{windows}\System32\gone.exe"),
            windows.clone(),
            format!(r"{other}:\gone.exe"),
            r"\\server\share\gone.exe".into(),
            format!(r"{root}\%Var%\gone?.exe"),
            format!(r"{root}\gone."),
            r"gone\x.exe".into(),
            "C:".into(),
            String::new(),
        ] {
            assert!(!missing(&left), "{left}");
        }
    }
}
