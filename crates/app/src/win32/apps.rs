//! The Store apps (AppX, MSIX) Windows has for this account, for Debloat > Apps (#30). Only
//! reads: of Windows' package manager (`Windows.Management.Deployment.PackageManager`) nothing
//! here calls more than its list.
//!
//! Windows 7 has no Store and no WinRT: `RoGetActivationFactory` is looked up in combase.dll
//! (Windows 8's) when the list is asked for, never imported, or the app wouldn't start there.
//! For the same reason nothing here may use windows-rs's own constructors
//! (`PackageManager::new`), which import it.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use mcl_debloat::apps::{NoList, Package, Part, Signed};
use mcl_sysinfo::os::{OsSystem, filetime_unix};
use windows::ApplicationModel::{Package as WinPackage, PackageSignatureKind};
use windows::Management::Deployment::PackageManager;
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::System::WinRT::IActivationFactory;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, Result, RuntimeName, h};

use super::{OsWin, icon, system_dir, wide, with_com};

/// `RoGetActivationFactory` (roapi.h): a WinRT class's factory by the class's name.
type GetFactory = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;

/// [`GetFactory`] from Windows 8's combase.dll; none on Windows 7. The library stays loaded, as
/// the objects made through it need it.
fn get_factory() -> Option<GetFactory> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    // By its full path in the system's folder: no other folder is looked in.
    let dll = wide(&(OsWin.system_dir()? + r"\combase.dll"));
    // SAFETY: a NUL-terminated path; the library is never unloaded.
    let lib = unsafe { LoadLibraryW(dll.as_ptr()) };
    if lib.is_null() {
        return None;
    }
    // SAFETY: a loaded library and a NUL-terminated name.
    let f = unsafe { GetProcAddress(lib, c"RoGetActivationFactory".as_ptr().cast()) }?;
    // SAFETY: RoGetActivationFactory has this signature (roapi.h).
    Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, GetFactory>(f) })
}

/// Windows' package manager. COM started on this thread.
fn manager(get_factory: GetFactory) -> Result<PackageManager> {
    let class = HSTRING::from(PackageManager::NAME);
    let mut raw = null_mut();
    // SAFETY: an HSTRING is one pointer, borrowed for the call; `raw` receives an interface of
    // the kind asked for, which `from_raw` owns from then on.
    let factory = unsafe {
        get_factory(
            std::mem::transmute_copy(&class),
            &IActivationFactory::IID,
            &mut raw,
        )
        .ok()?;
        if raw.is_null() {
            return Err(Error::from(E_NOTIMPL));
        }
        IActivationFactory::from_raw(raw)
    };
    // SAFETY: the factory's own method, with no arguments.
    unsafe { factory.ActivateInstance() }?.cast()
}

/// The most packages read: a real account has a few hundred at most.
const MAX: usize = 10_000;

/// The packages installed for the account this program runs as, or, for tests, only those of
/// `family`. No administrator rights are needed for one's own account.
fn list(family: Option<&HSTRING>) -> std::result::Result<Vec<Package>, NoList> {
    let get_factory = get_factory().ok_or(NoList::NoStore)?;
    let windows = system_dir().and_then(|d| std::fs::canonicalize(d).ok());
    let mut out = Vec::new();
    // Plain values only leave the COM scope (`with_com`).
    with_com(|| {
        let manager = manager(get_factory)?;
        // An empty security id means the current account.
        let found = match family {
            None => manager.FindPackagesByUserSecurityId(h!("")),
            Some(f) => manager.FindPackagesByUserSecurityIdPackageFamilyName(h!(""), f),
        };
        let found = match found {
            Ok(found) => found,
            // No list at all, without a failure: nothing is installed.
            Err(e) if e.code().is_ok() => return Ok(()),
            Err(e) => return Err(e),
        };
        let packages = found.First()?;
        while packages.HasCurrent()? && out.len() < MAX {
            match read(&packages.Current()?, windows.as_deref()) {
                Ok(p) => out.push(p),
                // Without even a name there is nothing to show; the others still count.
                Err(e) => tracing::warn!("Debloat: a package has no name ({:#010x})", e.code().0),
            }
            packages.MoveNext()?;
        }
        Ok(())
    })
    .map_err(|e| NoList::Failed(e.to_string()))?;
    Ok(out)
}

/// [`list`] of every package of this account.
pub fn packages() -> std::result::Result<Vec<Package>, NoList> {
    list(None)
}

/// What Windows says of one package. Only its names are required: older systems lack the rest
/// (display names before Windows 8.1, dates before 10, signatures before 10 1607), and a damaged
/// package fails some.
fn read(p: &WinPackage, windows: Option<&Path>) -> Result<Package> {
    let id = p.Id()?;
    let version = id.Version()?;
    let full_name = id.FullName()?.to_string();
    let folder = icon::package_folder(&full_name);
    let part = if p.IsFramework().unwrap_or(false) {
        Part::Library
    } else if p.IsResourcePackage().unwrap_or(false) {
        Part::Resource
    } else {
        Part::App
    };
    let installed = p
        .InstalledDate()
        .ok()
        .and_then(|d| filetime_unix(u64::try_from(d.UniversalTime).ok()?))
        .and_then(|unix| Some((unix, OsWin.local(unix)?)))
        .map(|(unix, t)| (unix, format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)));
    Ok(Package {
        name: id.Name()?.to_string(),
        publisher_id: id.PublisherId()?.to_string(),
        display_name: p.DisplayName().ok().map(|s| s.to_string()),
        publisher: p.PublisherDisplayName().ok().map(|s| s.to_string()),
        version: [
            version.Major,
            version.Minor,
            version.Build,
            version.Revision,
        ],
        installed,
        signed: match p.SignatureKind() {
            Ok(PackageSignatureKind::System) => Signed::System,
            _ => Signed::Other,
        },
        part,
        in_windows: is_under(folder.as_deref(), windows),
        folder,
        full_name,
    })
}

/// Whether `folder` is inside `windows` (Windows' own folder, canonical), both as the file system
/// itself names them: letter case, short names and links make no difference.
fn is_under(folder: Option<&Path>, windows: Option<&Path>) -> bool {
    let folder: Option<PathBuf> = folder.and_then(|f| std::fs::canonicalize(f).ok());
    matches!((folder, windows), (Some(f), Some(w)) if f.starts_with(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way to the package manager works on this Windows, without reading this PC's own list:
    /// a family that doesn't exist has no packages.
    #[test]
    fn a_family_that_isnt_there_has_no_packages() {
        let got = list(Some(h!("No.Such.Package_0000000000000")));
        if get_factory().is_some() {
            assert_eq!(got, Ok(Vec::new()));
        } else {
            assert_eq!(got, Err(NoList::NoStore));
        }
    }

    #[test]
    fn a_folder_is_under_windows_whatever_its_spelling() {
        let windows = system_dir().unwrap();
        let real = std::fs::canonicalize(&windows).unwrap();
        let shout = PathBuf::from(windows.join("System32").to_string_lossy().to_uppercase());
        assert!(is_under(Some(&windows.join("System32")), Some(&real)));
        assert!(is_under(Some(&shout), Some(&real)));
        let temp = tempfile::tempdir().unwrap();
        assert!(!is_under(Some(temp.path()), Some(&real)));
        assert!(!is_under(None, Some(&real)));
        assert!(!is_under(Some(&windows), None));
    }

    /// In a test machine only (its own apps are printed): the real list, one line per package, to
    /// compare with `Get-AppxPackage`; on Windows 7, that there is none.
    #[test]
    #[ignore = "reads the machine's real apps: run in a test machine"]
    fn vm_the_real_list() {
        let list = match packages() {
            Ok(list) => list,
            Err(why) => {
                println!("NOLIST\t{why:?}");
                return;
            }
        };
        for p in &list {
            println!(
                "PACKAGE\t{}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{}\t{}\t{:?}",
                p.full_name,
                p.display_name,
                p.publisher,
                p.version,
                p.installed,
                p.signed,
                p.part,
                p.in_windows,
                p.folder.is_some(),
                mcl_debloat::apps::group(p),
            );
        }
        assert!(!list.is_empty());
    }
}
