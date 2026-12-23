//! One Store app of this account for the change engine (`mcl_changes::System`): read, removed, and
//! given back from the files Windows keeps. No administrator rights are used.
//!
//! No test on a person's own PC calls [`remove`] or [`register`]: they run in a test machine.

use std::time::{Duration, Instant};

use mcl_changes::{Back, ErrorKind, PackageInfo, SysError, SysResult};
use mcl_debloat::apps::{App, Package, group};
use windows::Management::Deployment::{DeploymentOptions, PackageManager};
use windows::core::{HRESULT, HSTRING, Result, h};

use super::{Around, get_factory, manager, read, system_dir, with_com};

/// How long Windows gets to remove an app or give it back: a big one takes a minute on a slow disk.
/// After it the outcome isn't known yet, and Windows goes on (the request can't be cancelled).
const LIMIT: Duration = Duration::from_secs(180);
const STEP: Duration = Duration::from_millis(100);

/// `f` with the package manager; what it finds is put in the caller's variables, as nothing of
/// COM's may leave (`with_com`).
fn ask(f: impl FnOnce(&PackageManager) -> Result<()>) -> SysResult<()> {
    let Some(get_factory) = get_factory() else {
        return Err(SysError::new(
            ErrorKind::Unsupported,
            "this Windows has no Store apps",
        ));
    };
    let mut failed = None;
    let started = with_com(|| {
        if let Err(e) = manager(get_factory).and_then(|m| f(&m)) {
            failed = Some(e.code());
        }
        Ok(())
    });
    match (started, failed) {
        (Err(e), _) => Err(SysError::new(ErrorKind::Other, e.to_string())),
        (Ok(()), Some(code)) => Err(error(code)),
        (Ok(()), None) => Ok(()),
    }
}

/// What Windows' answer means, in words a person can use. Its own text isn't kept: it names
/// folders and packages.
fn error(code: HRESULT) -> SysError {
    use ErrorKind::*;
    let n = code.0 as u32;
    let (kind, what) = match n {
        // ERROR_INSTALL_PACKAGE_NOT_FOUND, ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND
        0x8007_3CF1 | 0x8007_0490 | 0x8007_0002 => (NotFound, "Windows no longer has it"),
        // ERROR_PACKAGES_IN_USE
        0x8007_3D02 => (InUse, "it is open"),
        0x8007_0005 => (AccessDenied, "Windows refused"),
        // ERROR_INSTALL_POLICY_FAILURE, ERROR_DEPLOYMENT_BLOCKED_BY_POLICY
        0x8007_3CFF | 0x8007_3D01 => (AccessDenied, "a rule of this PC's owner forbids it"),
        // ERROR_REMOVE_FAILED: also what an app that belongs to Windows answers.
        0x8007_3CFA => (Other, "Windows couldn't remove it"),
        // E_NOINTERFACE
        0x8000_4002 => (Unsupported, "this Windows can't do that"),
        _ => (Other, "Windows gave an error"),
    };
    SysError::new(kind, format!("{what} ({n:#010x})")).with_code(i64::from(n))
}

/// What the engine keeps of an app: its way back, and whether it has to stay. The page asks
/// [`App::removable`] too, so both refuse the same ones.
fn info(p: Package, kept: bool, from_store: bool) -> PackageInfo {
    let family = format!("{}_{}", p.name, p.publisher_id);
    let app = group(&p).map(|group| App { package: p, group });
    let needed = app.as_ref().is_none_or(|a| a.removable().is_err());
    let back = match (kept, from_store) {
        (true, _) => Back::Here,
        (false, true) => Back::Store,
        (false, false) => Back::Nowhere,
    };
    PackageInfo {
        name: app
            .as_ref()
            .map(|a| a.name().to_owned())
            .unwrap_or_default(),
        publisher: (app.as_ref().and_then(App::publisher).unwrap_or_default()).to_owned(),
        version: app.as_ref().map(App::version).unwrap_or_default(),
        family: Some(family),
        back,
        needed,
        work: app.as_ref().and_then(App::work).map(str::to_owned),
    }
}

/// Whether Windows says it keeps `family`'s files for new accounts. It tells only administrators,
/// and only from Windows 10 2004: no answer is a no, so nothing is promised on a guess.
fn kept_here(m: &PackageManager, family: &HSTRING) -> bool {
    let Ok(all) = m.FindProvisionedPackages() else {
        return false;
    };
    let count = all.Size().unwrap_or(0);
    (0..count).any(|n| {
        let own = all.GetAt(n).and_then(|p| p.Id()?.FamilyName());
        own.is_ok_and(|f| f == *family)
    })
}

/// The app with this full name, if this account has it.
pub fn installed(full_name: &str) -> SysResult<Option<PackageInfo>> {
    use windows::ApplicationModel::PackageSignatureKind;
    let windows = system_dir().and_then(|d| std::fs::canonicalize(d).ok());
    let mut found = None;
    ask(|m| {
        let name = HSTRING::from(full_name);
        // An empty security id means the current account.
        let package = match m.FindPackageByUserSecurityIdPackageFullName(h!(""), &name) {
            Ok(p) => p,
            // Nothing, without a failure: it isn't installed.
            Err(e) if e.code().is_ok() => return Ok(()),
            Err(e) => return Err(e),
        };
        let from_store = package.SignatureKind() == Ok(PackageSignatureKind::Store);
        let kept = kept_here(m, &package.Id()?.FamilyName()?);
        let package = read(&package, windows.as_deref(), &Around::read(m))?;
        found = Some(info(package, kept, from_store));
        Ok(())
    })?;
    Ok(found)
}

/// Whether this account has any version of the app.
pub fn has(family: &str) -> SysResult<bool> {
    let mut any = false;
    ask(|m| {
        let family = HSTRING::from(family);
        let found = match m.FindPackagesByUserSecurityIdPackageFamilyName(h!(""), &family) {
            Ok(found) => found,
            Err(e) if e.code().is_ok() => return Ok(()),
            Err(e) => return Err(e),
        };
        any = found.First()?.HasCurrent()?;
        Ok(())
    })?;
    Ok(any)
}

/// What came of work Windows was asked to do: its `status` (an `AsyncStatus`) until it has ended or
/// `limit` is over, then its error `code`.
fn outcome(
    limit: Duration,
    mut status: impl FnMut() -> Result<i32>,
    code: impl FnOnce() -> Result<HRESULT>,
) -> SysResult<()> {
    let no_answer = || {
        Err(SysError::new(
            ErrorKind::NoAnswer,
            "Windows hasn't said yet whether it is done",
        ))
    };
    let end = Instant::now() + limit;
    loop {
        match status() {
            // The question failed, not the work: the app may go all the same.
            Err(_) => return no_answer(),
            Ok(0) if Instant::now() >= end => return no_answer(),
            Ok(0) => std::thread::sleep(STEP.min(limit)),
            Ok(1) => return Ok(()),
            // Cancelled or failed.
            Ok(2 | 3) => {
                return match code() {
                    Ok(c) if c.is_err() => Err(error(c)),
                    Ok(_) => Err(error(windows::Win32::Foundation::E_FAIL)),
                    Err(_) => no_answer(),
                };
            }
            Ok(_) => return no_answer(),
        }
    }
}

/// Starts a deployment and waits for it. Only a start that failed is a "no": after it, what isn't
/// an answer is `NoAnswer`.
macro_rules! deploy {
    ($start:expr) => {{
        let mut came = None;
        ask(|m| {
            let work = $start(m)?;
            came = Some(outcome(
                LIMIT,
                || work.Status().map(|s| s.0),
                || work.ErrorCode(),
            ));
            Ok(())
        })?;
        came.expect("the work was started")
    }};
}

/// Removes the app with this full name for this account, and its data with it. Windows closes it
/// first if it is open.
pub fn remove(full_name: &str) -> SysResult<()> {
    let name = HSTRING::from(full_name);
    deploy!(|m: &PackageManager| m.RemovePackageAsync(&name))
}

/// Gives this account the app back from the files Windows keeps (from Windows 10 1703).
pub fn register(family: &str) -> SysResult<()> {
    let name = HSTRING::from(family);
    deploy!(
        |m: &PackageManager| m.RegisterPackageByFamilyNameAndOptionalPackagesAsync(
            &name,
            None,
            DeploymentOptions::None,
            None,
            None,
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::apps::{Additions, Linux, Place, Signed};
    use windows::core::Error;

    fn package() -> Package {
        Package {
            name: "Vendor.App".into(),
            publisher_id: "abcdefghjkmnp".into(),
            display_name: Some("Some App".into()),
            publisher: Some("Vendor".into()),
            version: [1, 2, 3, 0],
            signed: Signed::Other,
            place: Place::Elsewhere,
            additions: Additions::None,
            linux: Linux::No,
            ..Package::default()
        }
    }

    #[test]
    fn only_what_windows_said_is_promised() {
        for (kept, store, back) in [
            (true, true, Back::Here),
            (true, false, Back::Here),
            (false, true, Back::Store),
            (false, false, Back::Nowhere),
        ] {
            let i = info(package(), kept, store);
            assert_eq!((i.back, i.needed), (back, false));
        }
        let i = info(package(), false, true);
        assert_eq!(i.name, "Some App");
        assert_eq!(i.version, "1.2.3.0");
        assert_eq!(i.family.as_deref(), Some("Vendor.App_abcdefghjkmnp"));
    }

    #[test]
    fn what_may_be_a_part_of_windows_stays() {
        use mcl_debloat::apps::Part;
        let with = |f: fn(&mut Package)| {
            let mut p = package();
            f(&mut p);
            info(p, true, true).needed
        };
        assert!(with(|p| p.signed = Signed::Unread));
        assert!(with(|p| p.signed = Signed::System));
        assert!(with(|p| p.place = Place::Unread));
        assert!(with(|p| p.place = Place::Windows));
        assert!(with(|p| p.part = Part::Library));
        assert!(with(|p| p.part = Part::Addition));
        assert!(with(|p| p.additions = Additions::Some));
        assert!(with(|p| p.additions = Additions::Unread));
        assert!(with(|p| p.linux = Linux::Yes));
        assert!(with(|p| p.linux = Linux::Unread));
    }

    #[test]
    fn windows_answers_are_told_apart() {
        for (code, kind) in [
            (0x8007_3CF1u32, ErrorKind::NotFound),
            (0x8007_3D02, ErrorKind::InUse),
            (0x8007_0005, ErrorKind::AccessDenied),
            (0x8007_3CFA, ErrorKind::Other),
            (0x8000_4002, ErrorKind::Unsupported),
            (0x8000_4005, ErrorKind::Other),
        ] {
            let e = error(HRESULT(code as i32));
            assert_eq!(e.kind, kind, "{code:#x}");
            assert_eq!(e.code, Some(i64::from(code)));
        }
    }

    #[test]
    fn the_wait_ends_with_windows_or_with_its_limit() {
        let kind = |status: i32, code: u32, limit| {
            let said = outcome(limit, || Ok(status), || Ok(HRESULT(code as i32)));
            said.map_err(|e| e.kind)
        };
        let mut asked = 0;
        let soon = outcome(
            LIMIT,
            || {
                asked += 1;
                Ok(i32::from(asked > 2))
            },
            || panic!("nothing failed"),
        );
        assert_eq!((soon, asked), (Ok(()), 3));
        for ended in [2, 3] {
            assert_eq!(kind(ended, 0x8007_3D02, LIMIT), Err(ErrorKind::InUse));
            // Failed, without saying why.
            assert_eq!(kind(ended, 0, LIMIT), Err(ErrorKind::Other));
        }
        assert_eq!(kind(0, 0, Duration::ZERO), Err(ErrorKind::NoAnswer));
    }

    /// Once Windows is at it, an error on the way to its answer isn't its answer: the app may go
    /// all the same.
    #[test]
    fn a_question_that_fails_is_no_answer() {
        let broken = || Err(Error::from_hresult(HRESULT(0x8007_06BA_u32 as i32)));
        let no = |r: SysResult<()>| assert_eq!(r.unwrap_err().kind, ErrorKind::NoAnswer);
        no(outcome(
            LIMIT,
            || broken().map(|_: ()| 0),
            || Ok(HRESULT(0)),
        ));
        no(outcome(
            LIMIT,
            || Ok(3),
            || broken().map(|_: ()| HRESULT(0)),
        ));
        // Not one of the four states.
        no(outcome(LIMIT, || Ok(7), || Ok(HRESULT(0))));
    }

    /// In a test machine: who is told which apps Windows keeps the files of. Only a question.
    #[test]
    #[ignore = "lists the machine's own apps: run in a test machine"]
    fn vm_who_is_told_what_windows_keeps() {
        let mut names = Vec::new();
        let asked = ask(|m| {
            let all = m.FindProvisionedPackages()?;
            for n in 0..all.Size()? {
                names.push(all.GetAt(n)?.Id()?.FamilyName()?.to_string());
            }
            Ok(())
        });
        println!(
            "KEPT\t{:?}\t{asked:?}\t{names:?}",
            super::super::super::is_elevated()
        );
    }

    /// In a test machine, as another account: whether it has these apps (`MCL_VM_FAMILIES`).
    #[test]
    #[ignore = "asks for the machine's own apps: run in a test machine"]
    fn vm_what_this_account_has() {
        let families = std::env::var("MCL_VM_FAMILIES").expect("the apps' family names");
        for family in families.split(';').filter(|f| !f.is_empty()) {
            println!("HAS\t{family}\t{:?}", has(family));
        }
    }

    /// In a test machine: which packages don't say what they need (one is enough to make every app
    /// stay), what they need that isn't a library, and how long the look at an app takes, for 20 of
    /// them. Only questions.
    #[test]
    #[ignore = "lists the machine's own apps: run in a test machine"]
    fn vm_how_long_and_what_cant_be_read() {
        use std::time::Instant;
        use windows::Management::Deployment::PackageTypes;
        let (mut all, mut unread, mut names) = (0, 0, Vec::new());
        let asked = ask(|m| {
            for kind in [PackageTypes::Main, PackageTypes::Optional] {
                let packages = match m.FindPackagesByUserSecurityIdWithPackageTypes(h!(""), kind) {
                    Ok(found) => found.First()?,
                    Err(e) if e.code().is_ok() => continue,
                    Err(e) => return Err(e),
                };
                while packages.HasCurrent()? {
                    let package = packages.Current()?;
                    let name = package.Id()?.FullName()?.to_string();
                    let needs = || -> Result<Vec<String>> {
                        let (list, mut out) = (package.Dependencies()?, Vec::new());
                        for n in 0..list.Size()? {
                            let p = list.GetAt(n)?;
                            if !p.IsFramework()? && !p.IsResourcePackage()? {
                                out.push(p.Id()?.FullName()?.to_string());
                            }
                        }
                        Ok(out)
                    };
                    all += 1;
                    match needs() {
                        Ok(needs) if needs.is_empty() => {}
                        Ok(needs) => println!("NEEDS\t{name}\t{needs:?}"),
                        Err(e) => {
                            unread += 1;
                            println!("UNREAD\t{name}\t{:#010x}", e.code().0);
                        }
                    }
                    if kind == PackageTypes::Main {
                        names.push(name);
                    }
                    packages.MoveNext()?;
                }
            }
            Ok(())
        });
        println!("PACKAGES\t{all}\tunread {unread}\t{asked:?}");
        // The made-up app that another made-up one runs on is looked at too.
        names.sort_by_key(|n| !n.starts_with("MclMadeUp."));
        let began = Instant::now();
        for name in names.iter().take(20) {
            let one = Instant::now();
            let needed = installed(name).map(|i| i.map(|i| i.needed));
            println!(
                "LOOK\t{} ms\t{name}\tneeded {needed:?}",
                one.elapsed().as_millis()
            );
        }
        println!(
            "LOOKS\t{} in {} ms",
            names.len().min(20),
            began.elapsed().as_millis()
        );
    }

    /// Reads only, of names nothing has.
    #[test]
    fn an_app_nobody_has_isnt_there() {
        if get_factory().is_none() {
            let e = has("No.Such.Package_0000000000000").unwrap_err();
            assert_eq!(e.kind, ErrorKind::Unsupported);
            return;
        }
        assert_eq!(has("No.Such.Package_0000000000000"), Ok(false));
        let full = "No.Such.Package_1.0.0.0_x64__0000000000000";
        assert_eq!(installed(full), Ok(None));
    }
}
