//! Windows' package manager for Tools > Software Updater (#24): the programs with a newer version,
//! and the update of one, through winget's interface for programs (`abi`), not its command line,
//! whose table is translated and cut to a window's width. The rules are in `mcl-updater`.
//!
//! - Only the community's source (`winget`) is asked. Its terms, or a program's, are never
//!   accepted here: a source with terms isn't opened, a program with terms isn't updated.
//! - winget runs in its own process and calls back into no one: everything here waits on the
//!   caller's thread, which is made for it.
//! - Windows needs Microsoft's description of the interface (`WINMD`) beside the program.
//! - Started as administrator, Mister Cleaner doesn't ask: an elevated program would have to
//!   allow a server registered by the account, without administrator rights.

mod abi;

use std::time::{Duration, Instant};

use mcl_updater::act::{Answer, Installed, NoAnswer, Status, Wanted, Winget};
use mcl_updater::list::{Found, IconAt, NoList, Program, Terms, has_winget};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoCreateInstance,
    CoInitializeEx, CoUninitialize,
};
use windows::core::{Error, GUID, Interface};

use crate::tools::plain::plain;
use crate::tools::{Data, Hive, Pc};

/// Microsoft's description of winget's interface, which Windows looks for beside the program.
const WINMD: &str = "Microsoft.Management.Deployment.winmd";

/// The source's name, for the page.
const SOURCE: &str = "winget";

/// How long winget may take to open its source and to compare the programs.
const LIMIT: Duration = Duration::from_secs(300);

/// Between two looks at what winget is doing.
const PAUSE: Duration = Duration::from_millis(250);

/// `E_FAIL`, for an answer without a code of its own.
const NO_CODE: i32 = 0x8000_4005_u32 as i32;

/// Why winget can't be asked, as far as this PC tells without asking it. Nothing is started, and
/// nothing goes online.
pub fn before() -> Option<NoList> {
    use mcl_sysinfo::os::OsSystem;
    if !has_winget(super::OsWin.version()) {
        return Some(NoList::OldWindows);
    }
    if let Some(no) = rights(super::is_elevated()) {
        return Some(no);
    }
    let there = std::env::current_exe().is_ok_and(|exe| exe.with_file_name(WINMD).is_file());
    (!there).then_some(NoList::NoInterface)
}

/// Why winget isn't asked with these rights (`elevated`: none when Windows doesn't say).
fn rights(elevated: Option<bool>) -> Option<NoList> {
    match elevated {
        Some(false) => None,
        Some(true) => Some(NoList::Administrator),
        None => Some(NoList::RightsUnknown),
    }
}

/// The programs with a newer version. Goes online. `tell` hears how many of how many programs are
/// done, again and again while winget works (of 0: not known yet); its `false` ends it.
pub fn updates(tell: &dyn Fn(usize, usize) -> bool) -> Result<Found, NoList> {
    if let Some(no) = before() {
        return Err(no);
    }
    with_winget(|| {
        let beat = || tell(0, 0);
        let all = Source::open(&beat)?.programs(&beat)?;
        let n = all.size().map_err(no)?;
        let (mut programs, mut unread) = (Vec::new(), 0);
        for i in 0..n {
            if !tell(i as usize, n as usize) {
                return Err(NoList::Slow);
            }
            match all.at::<abi::Match>(i).and_then(|m| read(&m.package()?)) {
                Ok(Some(p)) => programs.push(p),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!("Software Updater: a program couldn't be read: {}", e.code());
                    unread += 1;
                }
            }
        }
        Ok(Found::new(programs, unread))
    })
}

/// A COM error as the page's reason, made while COM is still started.
fn no(e: Error) -> NoList {
    NoList::of(e.code().0)
}

/// An error code for [`Winget`]'s answers.
fn number(no: NoList) -> i32 {
    /// `ERROR_TIMEOUT` as an HRESULT.
    const TIMEOUT: i32 = 0x8007_05B4_u32 as i32;
    match no {
        NoList::Failed(n) | NoList::Source(n) => n,
        NoList::Slow => TIMEOUT,
        _ => NO_CODE,
    }
}

/// `f` with COM started on this thread, in the apartment that needs no window's messages, and
/// ended after it. What `f` gives is plain data: every interface is released by then.
fn with_winget<T>(f: impl FnOnce() -> Result<T, NoList>) -> Result<T, NoList> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: paired with the successful CoInitializeEx below, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
    // No test asks winget, whatever the machine it runs on has beside its test program.
    if cfg!(test) {
        return Err(NoList::NoInterface);
    }
    // SAFETY: no arguments but the apartment's kind; balanced by `Com`.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(no)?;
    let _com = Com;
    f()
}

/// An object of winget's class `class`, in winget's own process.
fn create<T: Interface>(class: &GUID) -> Result<T, NoList> {
    // SAFETY: COM is started ([`with_winget`]); a class identifier that outlives the call.
    unsafe { CoCreateInstance(class, None, CLSCTX_LOCAL_SERVER) }.map_err(no)
}

/// Waits until `what` is done; `beat` is called meanwhile. With `limit`, it is ended after that
/// long, or when `beat` says `false`; without, it is waited for however long it takes.
fn wait<T: Interface>(
    what: &impl abi::Wait,
    beat: &dyn Fn() -> bool,
    limit: Option<Duration>,
) -> Result<T, NoList> {
    let waiting: abi::Waiting = what.cast().map_err(no)?;
    let start = Instant::now();
    loop {
        match waiting.state().map_err(no)? {
            abi::State::Ready => return what.result().map_err(no),
            abi::State::Cancelled => return Err(NoList::Slow),
            abi::State::Failed(n) => return Err(NoList::of(n)),
            abi::State::Running => {}
        }
        let heard = beat();
        if limit.is_some_and(|l| !heard || start.elapsed() >= l) {
            waiting.cancel();
            return Err(NoList::Slow);
        }
        std::thread::sleep(PAUSE);
    }
}

/// This PC's programs compared with the source, open.
struct Source {
    manager: abi::Manager,
    catalog: abi::Catalog,
}

impl Source {
    fn open(beat: &dyn Fn() -> bool) -> Result<Source, NoList> {
        let manager: abi::Manager = create(&abi::MANAGER)?;
        let source = manager.community().map_err(no)?;
        let terms = source.terms().map_err(no)?;
        if !terms.is_empty() {
            let terms = terms.into_iter();
            return Err(NoList::Terms(
                terms
                    .map(|[label, text, url]| Terms { label, text, url })
                    .collect(),
            ));
        }
        let options: abi::CompositeOptions = create(&abi::COMPOSITE_OPTIONS)?;
        options.installed_with(&source).map_err(no)?;
        let both = manager.composite(&options).map_err(no)?;
        let pending = both.connect().map_err(no)?;
        let connected: abi::Connected = wait(&pending, beat, Some(LIMIT))?;
        // `ConnectResultStatus`: Ok, CatalogError, SourceAgreementsNotAccepted.
        match connected.status().map_err(no)? {
            0 => {}
            2 => return Err(NoList::Terms(Vec::new())),
            _ => {
                return Err(match NoList::of(coded(connected.code())) {
                    NoList::Failed(n) => NoList::Source(n),
                    other => other,
                });
            }
        }
        let catalog = connected.catalog().map_err(no)?;
        Ok(Source { manager, catalog })
    }

    /// The installed programs: a list of [`abi::Match`].
    fn programs(&self, beat: &dyn Fn() -> bool) -> Result<abi::View, NoList> {
        let options: abi::FindOptions = create(&abi::FIND_OPTIONS)?;
        let pending = self.catalog.find(&options).map_err(no)?;
        let found: abi::Matches = wait(&pending, beat, Some(LIMIT))?;
        // `FindPackagesResultStatus`: Ok, BlockedByPolicy, and errors.
        match found.status().map_err(no)? {
            0 => found.all().map_err(no),
            1 => Err(NoList::SwitchedOff),
            _ => Err(NoList::of(coded(found.code()))),
        }
    }

    /// The installed programs that go by `id`.
    fn named(&self, id: &str, beat: &dyn Fn() -> bool) -> Result<Vec<abi::Package>, NoList> {
        let all = self.programs(beat)?;
        let mut out = Vec::new();
        for i in 0..all.size().map_err(no)? {
            beat();
            let package = all
                .at::<abi::Match>(i)
                .and_then(|m| m.package())
                .map_err(no)?;
            if package.id().map_err(no)? == id {
                out.push(package);
            }
        }
        Ok(out)
    }
}

/// `n`, or a code that says "failed" when winget gave none.
fn coded(n: i32) -> i32 {
    if n == 0 { NO_CODE } else { n }
}

/// What winget knows of an installed program; none when its source doesn't have it.
fn read(package: &abi::Package) -> windows::core::Result<Option<Program>> {
    let available = package.available()?;
    if available.size()? == 0 {
        return Ok(None);
    }
    let installed = package.installed()?;
    let some = |s: String| Some(plain(&s)).filter(|s| !s.is_empty());
    // This asks the source's server for the details of a newer version, when there is one.
    let offered = if package.has_update()? {
        some(package.offered()?.version()?)
    } else {
        None
    };
    // The newest there is, when winget keeps it back.
    let withheld = if offered.is_none() {
        let newest = available.at::<abi::VersionId>(0)?.version()?;
        installed.is_older_than(&newest)?.then_some(newest)
    } else {
        None
    };
    let name = installed.name().ok().and_then(some);
    let name = match name {
        Some(name) => name,
        None => plain(&package.name()?),
    };
    Ok(Some(Program {
        id: package.id()?,
        name,
        publisher: installed.metadata(abi::PUBLISHER).ok().and_then(some),
        installed: some(installed.version()?),
        offered,
        withheld: withheld.and_then(some),
        source: SOURCE.into(),
        icon: icon(&installed),
    }))
}

/// Where the program's own icon is. What can't be read is left out: the row then has the drawing
/// for its kind.
fn icon(installed: &abi::Version) -> IconAt {
    let mut at = IconAt {
        package: first(installed.families()),
        folder: installed
            .metadata(abi::LOCATION)
            .ok()
            .filter(|f| !f.is_empty()),
        ..IconAt::default()
    };
    if at.package.is_none() {
        for code in installed.product_codes().unwrap_or_default() {
            if let Some((display, folder)) = entry(&code) {
                at.display_icon = display;
                at.folder = folder.or(at.folder);
                break;
            }
        }
    }
    at
}

fn first(all: windows::core::Result<Vec<String>>) -> Option<String> {
    all.ok()?.into_iter().find(|s| !s.is_empty())
}

/// `DisplayIcon` and `InstallLocation` of the Uninstall entry `code`.
fn entry(code: &str) -> Option<(Option<String>, Option<String>)> {
    // A key's name, never a path.
    if code.is_empty() || code.contains('\\') {
        return None;
    }
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{code}");
    [Hive::Account, Hive::Machine, Hive::Machine32]
        .into_iter()
        .find_map(|hive| {
            let values = super::programs::ThisPc.values(hive, &key).ok()?;
            let text = |name: &str| {
                values.iter().find_map(|v| match &v.data {
                    Data::Text(s) if v.name.eq_ignore_ascii_case(name) && !s.is_empty() => {
                        Some(s.clone())
                    }
                    _ => None,
                })
            };
            let both = (text("DisplayIcon"), text("InstallLocation"));
            (both.0.is_some() || both.1.is_some()).then_some(both)
        })
}

/// winget for the updates; `beat` is called while it works.
pub struct Updater<'a> {
    pub beat: &'a dyn Fn(),
}

impl Updater<'_> {
    fn beat(&self) -> bool {
        (self.beat)();
        true
    }
}

impl Winget for Updater<'_> {
    fn installed(&self, id: &str) -> Result<Installed, i32> {
        with_winget(|| {
            let beat = || self.beat();
            let found = Source::open(&beat)?.named(id, &beat)?;
            Ok(match &found[..] {
                [] => Installed::Gone,
                [one] => {
                    let version = one.installed().and_then(|v| v.version()).map_err(no)?;
                    Installed::At(Some(plain(&version)))
                }
                _ => Installed::Several,
            })
        })
        .map_err(number)
    }

    fn update(&self, wanted: &Wanted) -> Result<Answer, NoAnswer> {
        // Asked here too, where the act is: off, nothing below runs, whoever called.
        if !crate::abilities::UPDATE_PROGRAMS {
            return Err(NoAnswer::Off);
        }
        if let Some(no) = before() {
            return Err(NoAnswer::Before(number(no)));
        }
        // Whether winget was told to install it.
        let told = std::cell::Cell::new(false);
        with_winget(|| {
            let beat = || self.beat();
            let source = Source::open(&beat)?;
            let mut found = source.named(&wanted.id, &beat)?;
            let (Some(package), true) = (found.pop(), found.is_empty()) else {
                return Err(NoList::Failed(NO_CODE));
            };
            let version = version(&package, &wanted.to).map_err(no)?;
            let options: abi::InstallOptions = create(&abi::INSTALL_OPTIONS)?;
            options.set(&version, wanted.from.is_none()).map_err(no)?;
            told.set(true);
            let pending = source.manager.upgrade(&package, &options).map_err(no)?;
            // An installer that runs is never cut off.
            let done: abi::Installed = wait(&pending, &beat, None)?;
            let (status, code, installer, restart) = done.read().map_err(no)?;
            Ok(Answer {
                status: Status::of(status),
                code,
                installer,
                restart,
            })
        })
        .map_err(|no| {
            let n = number(no);
            if told.get() {
                NoAnswer::During(n)
            } else {
                NoAnswer::Before(n)
            }
        })
    }
}

/// The source's own version `wanted` of `package`.
fn version(package: &abi::Package, wanted: &str) -> windows::core::Result<abi::VersionId> {
    /// winget's "no version found matching".
    const NO_SUCH_VERSION: i32 = 0x8A15_0017_u32 as i32;
    let all = package.available()?;
    for n in 0..all.size()? {
        let one: abi::VersionId = all.at(n)?;
        if plain(&one.version()?) == wanted {
            return Ok(one);
        }
    }
    Err(windows::core::HRESULT(NO_SUCH_VERSION).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// winget is never asked in a test, and the act is off besides.
    #[test]
    fn nothing_here_reaches_winget() {
        assert!(with_winget(|| Ok(())).is_err());
        assert!(updates(&|_, _| true).is_err());
        let updater = Updater { beat: &|| {} };
        assert!(updater.installed("Example.Chat").is_err());
        let wanted = Wanted {
            id: "Example.Chat".into(),
            name: "Example Chat".into(),
            from: None,
            to: "2".into(),
        };
        // The constant's own answer: any later refusal has another.
        assert_eq!(updater.update(&wanted), Err(NoAnswer::Off));
    }

    #[test]
    fn only_a_copy_surely_without_administrator_rights_asks() {
        assert_eq!(rights(Some(false)), None);
        assert_eq!(rights(Some(true)), Some(NoList::Administrator));
        assert_eq!(rights(None), Some(NoList::RightsUnknown));
    }

    /// What winget calls an Uninstall entry is a key's name, never a way to another one.
    #[test]
    fn a_name_with_a_path_in_it_opens_no_key() {
        assert_eq!(entry(""), None);
        assert_eq!(entry(r"..\Example"), None);
    }
}
