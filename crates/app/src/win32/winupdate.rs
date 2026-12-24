//! Windows Update for Tools > Windows Update (#80), through its own documented interface, the
//! Windows Update Agent API (wuapi.dll, the same on Windows 7 to 11). This file only reads; the
//! acts are in `acts`, and nothing starts them while their constants are off (abilities.rs).
//!
//! - Only [`search`] with [`What::Offered`] goes online, as the person's click asked for.
//! - Everything here blocks: call it on a thread of its own. A long question is asked in the
//!   background and looked at every [`LOOK`], so a stop is heard; the plain values alone leave the
//!   COM scope ([`on_com`]).
//! - A test never asks Windows Update: [`session`] refuses, but for the test machines' own tests.

use std::time::{Duration, Instant};

use mcl_sysinfo::os::OsSystem;
use mcl_winupdate::history::{Did, Ended, Entry, History};
use mcl_winupdate::standing::{Standing, Value};
use mcl_winupdate::update::{
    Answer, Class, Device, Driver, Fail, Id, MOST, Restart, Service, Update, What, kb_number,
};
use windows::Win32::Foundation::{DECIMAL, E_ABORT, E_FAIL, REGDB_E_CLASSNOTREG, VARIANT_BOOL};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoCreateInstance,
    CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::UpdateAgent::{
    ICategoryCollection, IDownloadCompletedCallback, IDownloadCompletedCallback_Impl,
    IDownloadCompletedCallbackArgs, IDownloadJob, IDownloadProgressChangedCallback,
    IDownloadProgressChangedCallback_Impl, IDownloadProgressChangedCallbackArgs,
    IInstallationCompletedCallback, IInstallationCompletedCallback_Impl,
    IInstallationCompletedCallbackArgs, IInstallationJob, IInstallationProgressChangedCallback,
    IInstallationProgressChangedCallback_Impl, IInstallationProgressChangedCallbackArgs,
    ISearchCompletedCallback, ISearchCompletedCallback_Impl, ISearchCompletedCallbackArgs,
    ISearchJob, IStringCollection, ISystemInformation, IUpdate, IUpdate2, IUpdate3,
    IUpdateCollection, IUpdateHistoryEntry, IUpdateHistoryEntry2, IUpdateSearcher, IUpdateService2,
    IUpdateServiceManager, IUpdateSession, IWindowsDriverUpdate, SystemInformation,
    UpdateServiceManager, UpdateSession, iiRequiresExclusiveHandling, utDriver,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Error, IUnknown, Interface, Ref, Result};

use super::{OsWin, icon};
use crate::tools::plain::plain;
use crate::tools::{Data, Hive, Pc};

pub mod acts;

/// How often a question in the background is looked at.
const LOOK: Duration = Duration::from_millis(200);
/// How long Windows may take to let a stopped question go.
const LET_GO: Duration = Duration::from_secs(20);

/// How Windows Update is set up here, from the registry alone.
pub fn standing() -> Standing {
    let pc = super::programs::ThisPc;
    let read = |key: &str| {
        let values = pc.values(Hive::Machine, key)?;
        let value = |d| match d {
            Data::Number(n) => Value::Number(n),
            Data::Text(t) => Value::Text(t),
            _ => Value::Other,
        };
        Ok(values
            .into_iter()
            .map(|v| (v.name, value(v.data)))
            .collect())
    };
    let is_11 = super::build_number() >= 22000;
    Standing::read(&read, pc.windows(), is_11)
}

thread_local! {
    /// A job of this thread's was left behind while it goes on ([`Waited::Left`]).
    static COM_STAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with COM started on this thread, in the multithreaded apartment: Windows Update calls back
/// from threads of its own, and this one only sleeps between two looks. Ended after `f`; an error
/// leaves as its code, its COM object released before (#108).
fn on_com<T>(f: impl FnOnce() -> Result<T>) -> std::result::Result<T, Fail> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // A job that goes on still runs Windows Update's code, which the last end of COM would
            // unload: then it stays started, for as long as the app runs.
            if COM_STAYS.get() {
                return;
            }
            // SAFETY: paired with the successful CoInitializeEx below, on the same thread.
            unsafe { CoUninitialize() };
        }
    }
    let plain = |e: Error| {
        let code = e.code();
        drop(e);
        match code {
            REGDB_E_CLASSNOTREG => Fail::NoAgent,
            code => Fail::Code(code.0),
        }
    };
    // SAFETY: no arguments but the apartment's kind; balanced by `Com`.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE) }
        .ok()
        .map_err(plain)?;
    let _com = Com;
    f().map_err(plain)
}

/// The way to Windows Update. Refused in a test: only a test machine's own (`vm_`) tests, which set
/// `MCL_VM_UPDATES`, may ask it.
fn session() -> Result<IUpdateSession> {
    if cfg!(test) && std::env::var_os("MCL_VM_UPDATES").is_none() {
        return Err(Error::from(E_ABORT));
    }
    // SAFETY: a known class and interface.
    let session: IUpdateSession =
        unsafe { CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: a live object; the name is what Windows' own log and history call us.
    unsafe { session.SetClientApplicationID(&BSTR::from("Mister Cleaner")) }?;
    Ok(session)
}

/// Told by Windows Update when something is done; the job is looked at instead, so there is nothing
/// to do. (Its interface asks for a callback.)
#[windows_core::implement(
    ISearchCompletedCallback,
    IDownloadProgressChangedCallback,
    IDownloadCompletedCallback,
    IInstallationProgressChangedCallback,
    IInstallationCompletedCallback
)]
struct Told;

impl ISearchCompletedCallback_Impl for Told_Impl {
    fn Invoke(&self, _: Ref<ISearchJob>, _: Ref<ISearchCompletedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}
impl IDownloadProgressChangedCallback_Impl for Told_Impl {
    fn Invoke(
        &self,
        _: Ref<IDownloadJob>,
        _: Ref<IDownloadProgressChangedCallbackArgs>,
    ) -> Result<()> {
        Ok(())
    }
}
impl IDownloadCompletedCallback_Impl for Told_Impl {
    fn Invoke(&self, _: Ref<IDownloadJob>, _: Ref<IDownloadCompletedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}
impl IInstallationProgressChangedCallback_Impl for Told_Impl {
    fn Invoke(
        &self,
        _: Ref<IInstallationJob>,
        _: Ref<IInstallationProgressChangedCallbackArgs>,
    ) -> Result<()> {
        Ok(())
    }
}
impl IInstallationCompletedCallback_Impl for Told_Impl {
    fn Invoke(
        &self,
        _: Ref<IInstallationJob>,
        _: Ref<IInstallationCompletedCallbackArgs>,
    ) -> Result<()> {
        Ok(())
    }
}

fn told() -> IUnknown {
    let told: ISearchCompletedCallback = Told.into();
    told.into()
}

/// How the wait for a job ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Waited {
    Done,
    /// Stopped, and Windows let the job go.
    Stopped,
    /// Stopped, but the job goes on: it is left behind.
    Left,
}

/// Waits until `done`; on a stop asks for the end once (`abort`) and gives Windows [`LET_GO`].
fn wait(
    done: impl Fn() -> Result<bool>,
    abort: impl Fn() -> Result<()>,
    stop: &dyn Fn() -> bool,
) -> Result<Waited> {
    wait_for(done, abort, stop, LET_GO)
}

fn wait_for(
    done: impl Fn() -> Result<bool>,
    abort: impl Fn() -> Result<()>,
    stop: &dyn Fn() -> bool,
    let_go: Duration,
) -> Result<Waited> {
    let mut stopped: Option<Instant> = None;
    loop {
        if done()? {
            return Ok(match stopped {
                Some(_) => Waited::Stopped,
                None => Waited::Done,
            });
        }
        match stopped {
            Some(since) if since.elapsed() > let_go => {
                COM_STAYS.set(true);
                return Ok(Waited::Left);
            }
            Some(_) => {}
            None if stop() => {
                stopped = Some(Instant::now());
                // One that can't be stopped any more ends by itself.
                let _ = abort();
            }
            None => {}
        }
        std::thread::sleep(LOOK);
    }
}

/// Every update of a collection, or the first [`MOST`]; how many weren't taken.
fn each(all: &IUpdateCollection, out: &mut Vec<Update>) -> Result<usize> {
    // SAFETY: calls on live objects, each index below the count.
    unsafe {
        let n = all.Count()?;
        let mut unread = 0;
        for i in 0..n {
            if out.len() >= MOST {
                unread += (n - i) as usize;
                break;
            }
            match all.get_Item(i).and_then(|u| update(&u)) {
                Ok(u) => out.push(u),
                Err(e) => {
                    unread += 1;
                    tracing::warn!(
                        "Windows Update: an update couldn't be read ({:#010x})",
                        e.code().0
                    );
                }
            }
        }
        Ok(unread)
    }
}

/// A search as Windows Update is asked for it.
struct Question {
    criteria: &'static str,
    /// Goes online; else only what is known on this PC answers.
    online: bool,
    /// Updates that another one replaces come too. Windows Update leaves them out by itself.
    replaced: bool,
}

/// The searches behind each list, in their order.
fn questions(what: What) -> &'static [Question] {
    match what {
        // The hidden ones from what the first search brought: nothing goes online again. A question
        // of its own, whole: a hidden update stays hidden when a newer one replaces it.
        What::Offered => &[
            Question {
                criteria: "IsInstalled=0 and IsHidden=0",
                online: true,
                replaced: false,
            },
            Question {
                criteria: "IsInstalled=0 and IsHidden=1",
                online: false,
                replaced: true,
            },
        ],
        What::Installed => &[Question {
            criteria: "IsInstalled=1",
            online: false,
            replaced: true,
        }],
    }
}

/// Asks Windows Update; None: stopped.
fn ask(
    searcher: &IUpdateSearcher,
    question: &Question,
    stop: &dyn Fn() -> bool,
    out: &mut Answer,
) -> Result<Option<()>> {
    // SAFETY: calls on live objects with values that outlive them; the callback is an object of
    // ours that any thread may call.
    unsafe {
        searcher.SetOnline(VARIANT_BOOL::from(question.online))?;
        searcher.SetIncludePotentiallySupersededUpdates(VARIANT_BOOL::from(question.replaced))?;
        let job =
            searcher.BeginSearch(&BSTR::from(question.criteria), &told(), &VARIANT::default())?;
        let waited = wait(
            || job.IsCompleted().map(|b| b.as_bool()),
            || job.RequestAbort(),
            stop,
        )?;
        if waited == Waited::Left {
            return Ok(None);
        }
        let found = searcher.EndSearch(&job);
        if waited == Waited::Stopped {
            return Ok(None);
        }
        let found = found?;
        match Ended::from_number(found.ResultCode()?.0) {
            Ended::Well => {}
            // What was found is good, but not all of it answered.
            Ended::WithErrors => {
                let first = found.Warnings().and_then(|w| w.get_Item(0));
                let code = first.and_then(|w| w.HResult());
                out.partly = Some(code.unwrap_or(E_FAIL.0));
            }
            Ended::Stopped => return Ok(None),
            _ => return Err(Error::from(E_FAIL)),
        }
        out.unread += each(&found.Updates()?, &mut out.updates)?;
        Ok(Some(()))
    }
}

/// What Windows offers, or has installed. Blocks, for minutes when it goes online; `stop` ends it.
pub fn search(what: What, stop: &dyn Fn() -> bool) -> std::result::Result<Answer, Fail> {
    let answer = on_com(|| {
        let session = session()?;
        // SAFETY: a call on a live object.
        let searcher = unsafe { session.CreateUpdateSearcher() }?;
        let mut out = Answer::default();
        for question in questions(what) {
            if ask(&searcher, question, stop, &mut out)?.is_none() {
                return Ok(None);
            }
        }
        out.service = service();
        out.restart_waits = restart_waits();
        Ok(Some(out))
    })?;
    let mut answer = answer.ok_or(Fail::Stopped)?;
    if answer.updates.iter().any(|u| u.driver.is_some()) {
        let all = devices();
        for driver in answer.updates.iter_mut().filter_map(|u| u.driver.as_mut()) {
            driver.devices = devices_of(driver.hardware_id.as_deref(), &all);
        }
    }
    Ok(answer)
}

/// Whether Windows waits for a restart to finish earlier updates; COM started.
fn restart_waits() -> bool {
    // SAFETY: a known class and interface, then a call on the live object.
    unsafe {
        CoCreateInstance(&SystemInformation, None, CLSCTX_INPROC_SERVER)
            .and_then(|s: ISystemInformation| s.RebootRequired())
            .is_ok_and(|b| b.as_bool())
    }
}

/// The service this PC's updates come from; COM started.
fn service() -> Option<Service> {
    // SAFETY: a known class and interface, then calls on live objects, each index below the count.
    unsafe {
        let manager: IUpdateServiceManager =
            CoCreateInstance(&UpdateServiceManager, None, CLSCTX_INPROC_SERVER).ok()?;
        let all = manager.Services().ok()?;
        (0..all.Count().ok()?.min(100))
            .filter_map(|i| all.get_Item(i).ok())
            .find(|s| {
                s.cast::<IUpdateService2>()
                    .and_then(|s| s.IsDefaultAUService())
                    .is_ok_and(|b| b.as_bool())
            })
            .and_then(|s| {
                Some(Service {
                    name: text(s.Name())?,
                    managed: s.IsManaged().is_ok_and(|b| b.as_bool()),
                })
            })
    }
}

/// A text Windows Update gives, on one line; none when it gives none.
fn text(s: Result<BSTR>) -> Option<String> {
    let s = s.ok()?.to_string();
    Some(plain(&s)).filter(|s| !s.is_empty())
}

fn yes(b: Result<VARIANT_BOOL>) -> bool {
    b.is_ok_and(|b| b.as_bool())
}

fn strings(all: Result<IStringCollection>) -> Vec<String> {
    let Ok(all) = all else { return Vec::new() };
    // SAFETY: calls on a live object, each index below the count.
    unsafe {
        (0..all.Count().unwrap_or(0).min(100))
            .filter_map(|i| text(all.get_Item(i)))
            .collect()
    }
}

fn class(categories: Result<ICategoryCollection>) -> Class {
    let Ok(all) = categories else {
        return Class::default();
    };
    // SAFETY: calls on live objects, each index below the count.
    let ids: Vec<String> = unsafe {
        (0..all.Count().unwrap_or(0).min(100))
            .filter_map(|i| text(all.get_Item(i).and_then(|c| c.CategoryID())))
            .collect()
    };
    Class::of(ids.iter().map(String::as_str))
}

/// A whole number as Windows Update gives sizes; none for a negative or an enormous one.
fn whole(d: DECIMAL) -> Option<u64> {
    // SAFETY: every bit pattern is valid for these plain numbers.
    let (scale, sign, low) = unsafe {
        let head = d.Anonymous1.Anonymous;
        (head.scale, head.sign, d.Anonymous2.Lo64)
    };
    (d.Hi32 == 0 && sign == 0 && scale <= 19).then(|| low / 10u64.pow(scale.into()))
}

/// A date of COM's, in UTC: seconds since 1970, and the same in this PC's time, written by `write`.
fn when(date: Result<f64>, write: fn(&mcl_sysinfo::os::Stamp) -> String) -> Option<(i64, String)> {
    let unix = mcl_sysinfo::os_more::ole_date(date.ok()?)?;
    Some((unix, write(&OsWin.local(unix)?)))
}

fn day(t: &mcl_sysinfo::os::Stamp) -> String {
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// What Windows Update says of one update. Its id and title are required.
fn update(u: &IUpdate) -> Result<Update> {
    // SAFETY: calls on live objects; each gives a value of its own or fails.
    unsafe {
        let identity = u.Identity()?;
        let behavior = u.InstallationBehavior().ok();
        let of = behavior.as_ref();
        let is_driver = u.Type().is_ok_and(|t| t == utDriver);
        let terms = (!yes(u.EulaAccepted()))
            .then(|| u.EulaText().map(|s| s.to_string()).unwrap_or_default());
        Ok(Update {
            id: Id {
                guid: identity.UpdateID()?.to_string(),
                revision: identity.RevisionNumber()?,
            },
            title: plain(&u.Title()?.to_string()),
            kbs: strings(u.KBArticleIDs())
                .iter()
                .filter_map(|s| kb_number(s))
                .collect(),
            class: class(u.Categories()),
            severity: text(u.MsrcSeverity()),
            optional: u.cast::<IUpdate3>().is_ok_and(|u| yes(u.BrowseOnly())),
            hidden: yes(u.IsHidden()),
            installed: yes(u.IsInstalled()),
            downloaded: yes(u.IsDownloaded()),
            mandatory: yes(u.IsMandatory()),
            size: u.MaxDownloadSize().ok().and_then(whole).filter(|n| *n > 0),
            published: when(u.LastDeploymentChangeTime(), day),
            restart: of
                .and_then(|b| b.RebootBehavior().ok())
                .map_or(Restart::Unknown, |r| Restart::from_number(r.0)),
            restart_waits: u.cast::<IUpdate2>().is_ok_and(|u| yes(u.RebootRequired())),
            asks: of.is_some_and(|b| yes(b.CanRequestUserInput())),
            alone: of.is_some_and(|b| b.Impact().is_ok_and(|i| i == iiRequiresExclusiveHandling)),
            terms,
            removable: yes(u.IsUninstallable()),
            support: text(u.SupportUrl()),
            driver: is_driver.then(|| driver(u)),
        })
    }
}

fn driver(u: &IUpdate) -> Driver {
    let Ok(d) = u.cast::<IWindowsDriverUpdate>() else {
        return Driver::default();
    };
    // SAFETY: calls on a live object.
    unsafe {
        Driver {
            provider: text(d.DriverProvider()),
            manufacturer: text(d.DriverManufacturer()),
            model: text(d.DriverModel()),
            class: text(d.DriverClass()),
            hardware_id: text(d.DriverHardwareID()),
            // A day without a place: never moved to this PC's time zone.
            date: d.DriverVerDate().ok().and_then(written_day),
            devices: Vec::new(),
        }
    }
}

/// The day a COM date without a time zone names.
fn written_day(date: f64) -> Option<String> {
    Some(day_of(mcl_sysinfo::os_more::ole_date(date)?))
}

/// The day of a device property that is a date, as the driver's own file has it.
fn filetime_day(kind: u32, b: &[u8]) -> Option<String> {
    use windows_sys::Win32::Devices::Properties::DEVPROP_TYPE_FILETIME;
    /// Seconds from 1601 to 1970.
    const TO_1970: i64 = 11_644_473_600;
    let ticks = u64::from_le_bytes(b.get(..8)?.try_into().ok()?);
    (kind == DEVPROP_TYPE_FILETIME && ticks > 0)
        .then(|| day_of((ticks / 10_000_000) as i64 - TO_1970))
}

/// The day of a moment in seconds since 1970, in the time it is given in: "2026-03-14".
fn day_of(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    // Days since 0000-03-01, in eras of 400 years (the proleptic Gregorian calendar).
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A present device, by what a driver is matched with.
struct Present {
    ids: Vec<String>,
    device: Device,
}

/// This PC's present devices as Plug and Play lists them. No device itself is asked.
fn devices() -> Vec<Present> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW,
    };
    use windows_sys::Win32::Devices::Properties::{
        DEVPKEY_Device_CompatibleIds, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_DriverDate,
        DEVPKEY_Device_DriverProvider, DEVPKEY_Device_DriverVersion, DEVPKEY_Device_FriendlyName,
        DEVPKEY_Device_HardwareIds, DEVPKEY_Device_MatchingDeviceId,
    };
    use windows_sys::Win32::Foundation::DEVPROPKEY;
    // SAFETY: every class's present devices, no window.
    let list = icon::dev_list(unsafe {
        SetupDiGetClassDevsW(
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    });
    let Some(list) = list else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0..MOST as u32 {
        let mut d = SP_DEVINFO_DATA {
            cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: d's size is set; the call fails past the last member.
        if unsafe { SetupDiEnumDeviceInfo(list.0, i, &mut d) } == 0 {
            break;
        }
        let mut buf = [0u16; 512];
        // SAFETY: buf's length in characters is given.
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(
                list.0,
                &d,
                buf.as_mut_ptr(),
                buf.len() as u32,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }
        let prop = |key: &DEVPROPKEY| super::device_property(list.0, &d, key);
        let text = |key: &DEVPROPKEY| prop(key).and_then(|(t, b)| super::property_text(t, &b));
        let texts = |key: &DEVPROPKEY| {
            let of = prop(key).map(|(t, b)| super::property_list(t, &b));
            of.unwrap_or_default()
        };
        let mut ids = texts(&DEVPKEY_Device_HardwareIds);
        ids.extend(texts(&DEVPKEY_Device_CompatibleIds));
        if ids.is_empty() {
            continue;
        }
        let name = text(&DEVPKEY_Device_FriendlyName).or_else(|| text(&DEVPKEY_Device_DeviceDesc));
        out.push(Present {
            ids,
            device: Device {
                instance: icon::until_nul(&buf),
                name: plain(&name.unwrap_or_else(|| "a device without a name".into())),
                version: text(&DEVPKEY_Device_DriverVersion),
                matched: text(&DEVPKEY_Device_MatchingDeviceId),
                // On one line, as the update's own is.
                provider: text(&DEVPKEY_Device_DriverProvider).map(|s| plain(&s)),
                date: prop(&DEVPKEY_Device_DriverDate).and_then(|(t, b)| filetime_day(t, &b)),
            },
        });
    }
    out
}

/// The devices among `all` that a driver for `hardware_id` is for.
fn devices_of(hardware_id: Option<&str>, all: &[Present]) -> Vec<Device> {
    let Some(id) = hardware_id else {
        return Vec::new();
    };
    all.iter()
        .filter(|p| p.ids.iter().any(|i| i.eq_ignore_ascii_case(id)))
        .map(|p| p.device.clone())
        .collect()
}

/// Windows Update's history, the newest first. Nothing goes online.
pub fn history(stop: &dyn Fn() -> bool) -> std::result::Result<History, Fail> {
    /// How many are asked for at once: a stop is heard between two of these.
    const AT_ONCE: i32 = 100;
    let got = on_com(|| {
        let session = session()?;
        let mut out = History::default();
        // SAFETY: calls on live objects, each index below the count.
        unsafe {
            let searcher = session.CreateUpdateSearcher()?;
            let total = searcher.GetTotalHistoryCount()?.max(0);
            let taken = total.min(MOST as i32);
            out.unread = (total - taken) as usize;
            let mut at = 0;
            while at < taken {
                if stop() {
                    return Ok(None);
                }
                let part = searcher.QueryHistory(at, AT_ONCE.min(taken - at))?;
                let n = part.Count()?;
                if n <= 0 {
                    // The history got shorter meanwhile.
                    break;
                }
                for i in 0..n {
                    match part.get_Item(i).and_then(|e| entry(&e)) {
                        Ok(e) => out.entries.push(e),
                        Err(_) => out.unread += 1,
                    }
                }
                at += n;
            }
        }
        Ok(Some(out))
    })?;
    got.ok_or(Fail::Stopped)
}

fn entry(e: &IUpdateHistoryEntry) -> Result<Entry> {
    // SAFETY: calls on a live object.
    unsafe {
        Ok(Entry {
            title: text(e.Title()).unwrap_or_else(|| "An update without a name".into()),
            did: Did::from_number(e.Operation()?.0),
            ended: Ended::from_number(e.ResultCode()?.0),
            code: e.HResult().unwrap_or(0),
            when: when(e.Date(), mcl_sysinfo::os::Stamp::text),
            class: e
                .cast::<IUpdateHistoryEntry2>()
                .map(|e| class(e.Categories()))
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests;
