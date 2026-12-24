//! Which Store apps are Linux systems (WSL): such an app holds the system's whole disk among its own
//! data, so removing the app deletes every file in it.
//!
//! Windows notes each system under `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss`, in a key of
//! its own; its `BasePath` is `...\AppData\Local\Packages\<family>\LocalState`, where the disk is
//! (Microsoft: "How to locate the .vhdx file", learn.microsoft.com/windows/wsl/disk-space). Its
//! `PackageFamilyName`, which that page doesn't describe, names the app also when the disk was moved.

use std::collections::HashSet;
use std::io;
use std::path::Path;

use mcl_changes::{ErrorKind, RegKey, RegRoot, RegValue, SysError, SysResult, System};
use mcl_debloat::apps::Linux;

use crate::win32::changes::{Win32System, local_app_data, subkeys};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

/// What Windows notes of this account's Linux systems, read once for a whole list.
pub struct Systems {
    /// The apps they came from, by family name in lower case; none: it couldn't be read.
    families: Option<HashSet<String>>,
    /// The account's `AppData\Local`, for the apps' own data.
    local: Option<std::path::PathBuf>,
}

impl Systems {
    pub fn read() -> Systems {
        let families = noted(&RegKey::new(RegRoot::CurrentUser, KEY));
        if let Err(e) = &families {
            tracing::warn!("Debloat: no list of Linux systems ({})", e.log_form());
        }
        Systems {
            families: families.ok(),
            local: local_app_data().ok(),
        }
    }

    /// Whether the app `family` holds a Linux system.
    pub fn of(&self, family: &str) -> Linux {
        let disk = self.local.as_deref().map(|l| disk_in(l, family));
        match (&self.families, disk) {
            (Some(noted), _) if noted.contains(&family.to_lowercase()) => Linux::Yes,
            (_, Some(Ok(true))) => Linux::Yes,
            (Some(_), Some(Ok(false))) => Linux::No,
            _ => Linux::Unread,
        }
    }
}

/// The families of the apps named under `key`.
fn noted(key: &RegKey) -> SysResult<HashSet<String>> {
    let sys = Win32System::new();
    let mut out = HashSet::new();
    for name in subkeys(key)? {
        let system = RegKey::new(key.root, &format!(r"{}\{name}", key.path));
        let text = |value: &str| match sys.reg_value(&system, value)? {
            None => Ok(None),
            Some(v) if v.kind == RegValue::SZ || v.kind == RegValue::EXPAND_SZ => {
                Ok(Some(v.text()))
            }
            Some(_) => Err(SysError::new(ErrorKind::Other, "not a text")),
        };
        out.extend(text("PackageFamilyName")?.map(|f| f.to_lowercase()));
        out.extend(text("BasePath")?.as_deref().and_then(family_in));
    }
    out.remove("");
    Ok(out)
}

/// The family whose own data the folder `base` is in.
fn family_in(base: &str) -> Option<String> {
    let mut parts = base.split(['\\', '/']);
    parts.find(|p| p.eq_ignore_ascii_case("Packages"))?;
    let family = parts.next().filter(|f| f.contains('_'))?;
    Some(family.to_lowercase())
}

/// Whether the app `family` has a system's disk or, of an older kind of Linux system, its files
/// (`rootfs`) in its own data: Linux systems keep `ext4.vhdx` in `LocalState`, the Android one
/// `userdata.vhdx` in `LocalCache`.
fn disk_in(local: &Path, family: &str) -> io::Result<bool> {
    let data = local.join("Packages").join(family);
    Ok(disk_among(&data.join("LocalState"))? || disk_among(&data.join("LocalCache"))?)
}

fn disk_among(folder: &Path) -> io::Result<bool> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".vhdx") || name == "rootfs" {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_is_found_in_a_systems_folder() {
        let base = r"C:\Users\me\AppData\Local\Packages\Some.Linux_abc\LocalState";
        assert_eq!(family_in(base).as_deref(), Some("some.linux_abc"));
        assert_eq!(
            family_in(&format!(r"\\?\{base}")).as_deref(),
            Some("some.linux_abc")
        );
        for other in [r"D:\Linux\Work", r"C:\Packages", r"C:\Packages\tools", ""] {
            assert_eq!(family_in(other), None, "{other}");
        }
    }

    #[test]
    fn a_disk_or_an_older_systems_files_are_found() {
        let temp = tempfile::tempdir().unwrap();
        let data = |family: &str| temp.path().join(format!(r"Packages\{family}\LocalState"));
        for (family, file) in [("Disk_a", "ext4.vhdx"), ("Files_a", "rootfs")] {
            std::fs::create_dir_all(data(family)).unwrap();
            assert!(!disk_in(temp.path(), family).unwrap());
            std::fs::write(data(family).join(file), "").unwrap();
            assert!(disk_in(temp.path(), family).unwrap(), "{file}");
        }
        assert!(!disk_in(temp.path(), "Not.There_a").unwrap());
        // The Android system's.
        let cache = temp.path().join(r"Packages\Android_a\LocalCache");
        std::fs::create_dir_all(&cache).unwrap();
        assert!(!disk_in(temp.path(), "Android_a").unwrap());
        std::fs::write(cache.join("userdata.vhdx"), "").unwrap();
        assert!(disk_in(temp.path(), "Android_a").unwrap());
    }

    #[test]
    fn an_app_isnt_a_linux_system_only_when_both_places_say_so() {
        let temp = tempfile::tempdir().unwrap();
        let with = |families: Option<&str>, local: bool| Systems {
            families: families.map(|f| HashSet::from([f.to_owned()])),
            local: local.then(|| temp.path().to_owned()),
        };
        let noted = Some("some.linux_abc");
        assert_eq!(with(noted, true).of("Some.Linux_abc"), Linux::Yes);
        assert_eq!(with(noted, false).of("Some.Linux_abc"), Linux::Yes);
        assert_eq!(with(noted, true).of("Other_abc"), Linux::No);
        assert_eq!(with(noted, false).of("Other_abc"), Linux::Unread);
        assert_eq!(with(None, true).of("Other_abc"), Linux::Unread);
        let data = temp.path().join(r"Packages\Disk_a\LocalState");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("ext4.vhdx"), "").unwrap();
        assert_eq!(with(None, true).of("Disk_a"), Linux::Yes);
    }

    /// A key of this test's own, written and removed again.
    #[test]
    fn windows_notes_are_read_from_each_systems_key() {
        let own = format!(r"Software\MisterCleanerTest-linux-{}", std::process::id());
        let key = RegKey::new(RegRoot::CurrentUser, &own);
        assert_eq!(noted(&key), Ok(HashSet::new()), "none was ever there");
        let mut sys = Win32System::new();
        let base = r"C:\U\AppData\Local\Packages\By.Folder_abc\LocalState";
        for (n, value, text) in [
            (1, "BasePath", base),
            (2, "PackageFamilyName", "By.Name_abc"),
            (3, "BasePath", r"D:\Linux\Own"),
        ] {
            let sub = RegKey::new(key.root, &format!(r"{}\{{{n}}}", key.path));
            sys.reg_set_value(&sub, value, &RegValue::sz(text)).unwrap();
        }
        let got = noted(&key);
        let odd = RegKey::new(key.root, &format!(r"{}\{{1}}", key.path));
        sys.reg_set_value(&odd, "BasePath", &RegValue::dword(1))
            .unwrap();
        let unreadable = noted(&key);
        sys.reg_delete_key(&key).unwrap();
        let want = ["by.folder_abc", "by.name_abc"].map(str::to_owned);
        assert_eq!(got, Ok(HashSet::from(want)));
        assert!(unreadable.is_err());
    }
}
