//! The Store apps (AppX, MSIX) Windows has for this account, for Debloat > Apps (#30). This file
//! only reads: of Windows' package manager (`Windows.Management.Deployment.PackageManager`) nothing
//! here calls more than its list. What changes something is in `removal`, for the change engine.
//!
//! Windows 7 has no Store and no WinRT: `RoGetActivationFactory` is looked up in combase.dll
//! (Windows 8's) when the list is asked for, never imported, or the app wouldn't start there.
//! For the same reason nothing here may use windows-rs's own constructors
//! (`PackageManager::new`), which import it.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use mcl_debloat::apps::{Additions, Found, NoList, Package, Part, Place, Signed};
use mcl_sysinfo::os::{OsSystem, filetime_unix};
use windows::ApplicationModel::{Package as WinPackage, PackageSignatureKind};
use windows::Management::Deployment::{PackageManager, PackageTypes};
use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE, E_NOTIMPL};
use windows::Win32::System::WinRT::IActivationFactory;
use windows::core::{Error, GUID, HRESULT, HSTRING, Interface, Result, RuntimeName, h};

use super::{OsWin, icon, system_dir, wide, with_com};

mod linux;
mod program;
pub mod removal;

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

/// Why there is no way to the package manager: Windows older than 8 (6.2) has none; on a later
/// one, or one that doesn't tell its version, something failed, and the page mustn't say that
/// this Windows has no Store apps.
fn no_way(version: (u32, u32, u32)) -> NoList {
    match version {
        (0, ..) => NoList::Failed("no combase.dll, and Windows' version isn't known".into()),
        (major, minor, _) if (major, minor) < (6, 2) => NoList::NoStore,
        _ => NoList::Failed("RoGetActivationFactory couldn't be loaded from combase.dll".into()),
    }
}

/// The apps other packages of this account add to (optional packages) or run on, by family name in
/// lower case.
#[derive(Debug, Default, PartialEq)]
struct Added {
    apps: HashSet<String>,
    /// An addition doesn't say what it adds to: it may be any app.
    loose: bool,
}

impl Added {
    /// One more package, of the family `own`, which needs the packages of these families; whether it
    /// is an addition, which has to add to something. A part of its own isn't what it needs.
    fn add(&mut self, own: &str, mut needs: Vec<String>, addition: bool) {
        needs.retain(|f| !f.eq_ignore_ascii_case(own));
        self.loose |= addition && needs.is_empty();
        self.apps.extend(needs.iter().map(|f| f.to_lowercase()));
    }

    /// What `added` says of the app `family`; none: it couldn't be read.
    fn of(added: Option<&Added>, family: &str) -> Additions {
        match added {
            Some(a) if a.apps.contains(&family.to_lowercase()) => Additions::Some,
            Some(a) if !a.loose => Additions::None,
            _ => Additions::Unread,
        }
    }
}

/// What this account's packages need of each other, libraries and language parts left out. The usual
/// list may leave additions out, so they are asked for by their kind (known from Windows 10 1703).
/// One that can't be read may need any app, so nothing is known then.
fn added(manager: &PackageManager) -> Result<Added> {
    let mut out = Added::default();
    for (kind, addition) in [(PackageTypes::Main, false), (PackageTypes::Optional, true)] {
        let found = manager.FindPackagesByUserSecurityIdWithPackageTypes(h!(""), kind);
        let found = match found {
            Ok(found) => found,
            // No list at all, without a failure: there is none.
            Err(e) if e.code().is_ok() => continue,
            Err(e) => return Err(e),
        };
        let packages = found.First()?;
        while packages.HasCurrent()? {
            let package = packages.Current()?;
            let all = package.Dependencies()?;
            let mut needs = Vec::new();
            for n in 0..all.Size()? {
                let p = all.GetAt(n)?;
                if !p.IsFramework()? && !p.IsResourcePackage()? {
                    needs.push(p.Id()?.FamilyName()?.to_string());
                }
            }
            out.add(&package.Id()?.FamilyName()?.to_string(), needs, addition);
            packages.MoveNext()?;
        }
    }
    Ok(out)
}

/// What is read once for all of this account's packages.
struct Around {
    /// None: it couldn't be read.
    added: Option<Added>,
    linux: linux::Systems,
}

impl Around {
    fn read(manager: &PackageManager) -> Around {
        let added = added(manager).inspect_err(|e| {
            tracing::warn!("Debloat: no list of additions ({:#010x})", e.code().0);
        });
        Around {
            added: added.ok(),
            linux: linux::Systems::read(),
        }
    }
}

/// The packages installed for the account this program runs as, or, for tests, only those of
/// `family`. No administrator rights are needed for one's own account.
fn list(family: Option<&HSTRING>) -> std::result::Result<Found, NoList> {
    let get_factory = get_factory().ok_or_else(|| no_way(OsWin.version()))?;
    let windows = system_dir().and_then(|d| std::fs::canonicalize(d).ok());
    let mut out = Found::default();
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
        if !packages.HasCurrent()? {
            return Ok(());
        }
        let around = Around::read(&manager);
        for n in 0.. {
            if !packages.HasCurrent()? {
                break;
            }
            // Never a part of a list as if it were the whole.
            if n == MAX {
                return Err(Error::new(E_FAIL, "more packages than an account can have"));
            }
            match read(&packages.Current()?, windows.as_deref(), &around) {
                Ok(p) => out.packages.push(p),
                // Nothing to show of it; the page says how many there are.
                Err(e) => {
                    out.unread += 1;
                    tracing::warn!("Debloat: a package couldn't be read ({:#010x})", e.code().0);
                }
            }
            packages.MoveNext()?;
        }
        Ok(())
    })
    .map_err(|e| NoList::Failed(e.to_string()))?;
    Ok(out)
}

/// [`list`] of every package of this account, and whose it is when it isn't the signed-in one.
pub fn packages() -> std::result::Result<Found, NoList> {
    list(None).map(|found| Found {
        account: super::other_account().map(|a| (a.ours, a.desktop)),
        ..found
    })
}

/// What Windows says of one package. Only its names and whether it is an app are required: older
/// systems lack the rest
/// (display names before Windows 8.1, dates before 10, signatures before 10 1607), and a damaged
/// package fails some.
fn read(p: &WinPackage, windows: Option<&Path>, around: &Around) -> Result<Package> {
    let id = p.Id()?;
    let version = id.Version()?;
    let full_name = id.FullName()?.to_string();
    let family = id.FamilyName()?.to_string();
    let folder = icon::package_folder(&full_name);
    // Windows 8.0 has no resource packages, nor the question; any other failure is one.
    let resource = match p.IsResourcePackage() {
        Err(e) if e.code() == E_NOINTERFACE => false,
        said => said?,
    };
    // Windows older than 10 1607 has no such question, nor additions.
    let addition = match p.IsOptional() {
        Err(e) if e.code() == E_NOINTERFACE => false,
        said => said?,
    };
    let part = if p.IsFramework()? {
        Part::Library
    } else if resource {
        Part::Resource
    } else if addition {
        Part::Addition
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
            Ok(_) => Signed::Other,
            // Before Windows 10 1607 there is no such question.
            Err(_) => Signed::Unread,
        },
        from_store: is_from_store(p.SignatureKind()),
        part,
        additions: Added::of(around.added.as_ref(), &family),
        linux: around.linux.of(&family),
        program: program::of(folder.as_deref()),
        place: place(folder.as_deref(), windows),
        folder,
        full_name,
    })
}

/// Whether Windows says that a package came from the Store: one a person or a company put there says
/// something else, and one Windows doesn't say it of may be such a one.
fn is_from_store(signed: Result<PackageSignatureKind>) -> bool {
    matches!(signed, Ok(PackageSignatureKind::Store))
}

/// Whether `folder` is inside `windows` (Windows' own folder, canonical), both as the file system
/// itself names them: letter case, short names and links make no difference. One that can't be
/// read is never said to be elsewhere.
fn place(folder: Option<&Path>, windows: Option<&Path>) -> Place {
    let folder: Option<PathBuf> = folder.and_then(|f| std::fs::canonicalize(f).ok());
    match (folder, windows) {
        (Some(f), Some(w)) if f.starts_with(w) => Place::Windows,
        (Some(_), Some(_)) => Place::Elsewhere,
        _ => Place::Unread,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_what_windows_says_so_of_is_from_the_store() {
        use windows::ApplicationModel::PackageSignatureKind as Kind;
        assert!(super::is_from_store(Ok(Kind::Store)));
        for other in [Kind::None, Kind::Developer, Kind::Enterprise, Kind::System] {
            assert!(!super::is_from_store(Ok(other)), "{other:?}");
        }
        let error = windows::core::Error::from_hresult(windows::core::HRESULT(-1));
        assert!(!super::is_from_store(Err(error)));
    }

    use super::*;

    /// The way to the package manager works on this Windows, without reading this PC's own list:
    /// a family that doesn't exist has no packages.
    #[test]
    fn a_family_that_isnt_there_has_no_packages() {
        let got = list(Some(h!("No.Such.Package_0000000000000")));
        if get_factory().is_some() {
            assert_eq!(got, Ok(Found::default()));
        } else {
            assert_eq!(got, Err(NoList::NoStore));
        }
    }

    #[test]
    fn an_app_is_said_to_have_no_additions_only_when_that_is_known() {
        let of = |a: &Added, f: &str| Added::of(Some(a), f);
        let mut a = Added::default();
        assert_eq!(of(&a, "Some.App_abc"), Additions::None);
        a.add("Some.App.More_abc", vec!["Some.App_ABC".into()], true);
        assert_eq!(of(&a, "some.app_abc"), Additions::Some);
        assert_eq!(of(&a, "Other.App_abc"), Additions::None);
        // One that names nothing may add to any of them.
        a.add("Loose_abc", Vec::new(), true);
        assert_eq!(of(&a, "Some.App_abc"), Additions::Some);
        assert_eq!(of(&a, "Other.App_abc"), Additions::Unread);
        // Its own language part, of its own family, says nothing of what it adds to.
        let mut a = Added::default();
        a.add("More_abc", vec!["more_ABC".into()], true);
        assert_eq!(of(&a, "Some.App_abc"), Additions::Unread);
        // An app of its own that needs nothing, and one that runs on another app.
        let mut a = Added::default();
        a.add("Plain_abc", Vec::new(), false);
        assert_eq!(of(&a, "Some.App_abc"), Additions::None);
        a.add("Guest_abc", vec!["Host_abc".into()], false);
        assert_eq!(of(&a, "Host_abc"), Additions::Some);
        assert_eq!(of(&a, "Guest_abc"), Additions::None);
        assert_eq!(Added::of(None, "Some.App_abc"), Additions::Unread);
    }

    /// Only a Windows older than 8 is said to have no Store apps.
    #[test]
    fn a_way_that_fails_is_told_from_a_windows_without_a_store() {
        assert_eq!(no_way((6, 1, 7601)), NoList::NoStore);
        for later in [(6, 2, 9200), (6, 3, 9600), (10, 0, 26100), (0, 0, 0)] {
            assert!(matches!(no_way(later), NoList::Failed(_)), "{later:?}");
        }
    }

    #[test]
    fn a_folder_is_under_windows_whatever_its_spelling() {
        let windows = system_dir().unwrap();
        let real = std::fs::canonicalize(&windows).unwrap();
        let shout = PathBuf::from(windows.join("System32").to_string_lossy().to_uppercase());
        let at = |folder: Option<&Path>| place(folder, Some(&real));
        assert_eq!(at(Some(&windows.join("System32"))), Place::Windows);
        assert_eq!(at(Some(&shout)), Place::Windows);
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(at(Some(temp.path())), Place::Elsewhere);
        // What can't be read may be Windows' own.
        assert_eq!(at(None), Place::Unread);
        assert_eq!(at(Some(&temp.path().join("gone"))), Place::Unread);
        assert_eq!(place(Some(&windows), None), Place::Unread);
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
        println!("UNREAD\t{}", list.unread);
        for p in &list.packages {
            println!(
                "PACKAGE\t{}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{:?}\t{}\t{:?}",
                p.full_name,
                p.display_name,
                p.publisher,
                p.version,
                p.installed,
                p.signed,
                p.part,
                p.place,
                p.folder.is_some(),
                mcl_debloat::apps::group(p),
            );
        }
        assert!(!list.packages.is_empty());
    }
}
