//! What changes something in Windows Update's name: install, hide, show again, remove, and a
//! driver's roll back. Nothing in the app starts any of it while the three constants in
//! abilities.rs are off, and [`change`] asks them itself.
//!
//! The person's answer was about an update as the page showed it. So each one is found anew by its
//! id and revision, among what Windows already knows on this PC, and left when it no longer has
//! the title, or the licence terms, that were shown.

use std::process::Command;

use mcl_changes::{NoRestorePoint, RunProgress, System};
use mcl_winupdate::acts::{Act, Became, NoPoint, Plan, Report, Updater, run};
use mcl_winupdate::history::Ended;
use mcl_winupdate::update::{Device, Update, kb_number};
use windows::Win32::Foundation::{E_FAIL, VARIANT_BOOL};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::UpdateAgent::{
    IUpdate, IUpdateCollection, IUpdateInstaller, IUpdateInstaller2, IUpdateSession,
    UpdateCollection,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Error, Interface, Result};

use super::super::changes::Win32System;
use super::super::{OsWin, icon, is_elevated, system_dir, wide};
use super::{Fail, OsSystem, Waited, on_com, plain, restart_waits, session, text, told, wait, yes};
use crate::abilities;

/// Whether the app does `act` for people at all.
pub fn is_on(act: Act) -> bool {
    match act {
        Act::Install => abilities::INSTALL_UPDATES,
        Act::Hide | Act::Unhide => abilities::HIDE_UPDATES,
        Act::Remove | Act::RollBack => abilities::REMOVE_UPDATES,
    }
}

/// Does what the person said yes to ([`run`]). Blocks: on a thread of its own.
pub fn change(
    plan: &Plan,
    without_point: bool,
    tell: &dyn Fn(usize, u8),
    stop: &(dyn Fn() -> bool + Sync),
) -> Report {
    if !is_on(plan.act) {
        return Report::Refused("Mister Cleaner doesn't do this yet. Nothing was changed.");
    }
    run(plan, &mut Pc, without_point, tell, stop)
}

/// This PC.
struct Pc;

impl Updater for Pc {
    fn is_administrator(&self) -> bool {
        is_elevated() == Some(true)
    }

    fn restart_waits(&self) -> bool {
        on_com(|| Ok(restart_waits())).unwrap_or(false)
    }

    fn restore_point(
        &mut self,
        description: &str,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> std::result::Result<(), NoPoint> {
        let progress = RunProgress::new();
        let over = std::sync::atomic::AtomicBool::new(false);
        let order = std::sync::atomic::Ordering::SeqCst;
        let made = std::thread::scope(|s| {
            // The point is made in one blocking call: a stop is passed on from beside it.
            s.spawn(|| {
                while !over.load(order) {
                    if stop() {
                        progress.cancel();
                        return;
                    }
                    std::thread::sleep(super::LOOK);
                }
            });
            /// Ends the thread beside, also when the call breaks.
            struct Over<'a>(&'a std::sync::atomic::AtomicBool);
            impl Drop for Over<'_> {
                fn drop(&mut self) {
                    self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            let _over = Over(&over);
            Win32System::new().create_restore_point(description, &progress)
        });
        match made {
            Ok(_) => Ok(()),
            Err(NoRestorePoint::Cancelled(_)) => Err(NoPoint::Stopped),
            Err(NoRestorePoint::Failed(e)) => Err(NoPoint::Failed(e.to_string())),
        }
    }

    fn act(
        &mut self,
        act: Act,
        update: &Update,
        tell: &dyn Fn(u8),
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Became {
        // Once more, right where the PC would be changed.
        if !is_on(act) {
            return Became::NotTried("Mister Cleaner doesn't do this yet.");
        }
        let became = match act {
            Act::Install => with(update, |s, u| install(s, u, update, tell, stop)),
            Act::Hide => with(update, |_, u| hide(u, true)),
            Act::Unhide => with(update, |_, u| hide(u, false)),
            Act::Remove if update.removable => with(update, |s, u| uninstall(s, u, tell, stop)),
            Act::Remove => by_wusa(update),
            Act::RollBack => roll_back(update),
        };
        let kind = match &became {
            Became::Done { .. } => "done",
            Became::DoneWithErrors { .. } => "done with errors",
            Became::Failed(_) => "failed",
            Became::Stopped => "stopped",
            Became::NotTried(_) => "not tried",
        };
        tracing::info!("Windows Update: {act:?}: {kind}");
        became
    }
}

/// Finds the update as it was shown, and does `f` with it.
fn with(shown: &Update, f: impl FnOnce(&IUpdateSession, &IUpdate) -> Result<Became>) -> Became {
    if !shown.id.is_sound() {
        return Became::NotTried("Windows gave no id for it that can be used.");
    }
    let done = on_com(|| {
        let session = session()?;
        match find(&session, shown)? {
            Some(u) => f(&session, &u),
            None => Ok(Became::NotTried(
                "Windows Update no longer has it as it was shown. Check for updates again.",
            )),
        }
    });
    done.unwrap_or_else(|e| match e {
        Fail::Code(code) => Became::Failed(code),
        Fail::Stopped => Became::Stopped,
        Fail::NoAgent => Became::NotTried("This Windows has no Windows Update Agent."),
    })
}

fn find(session: &IUpdateSession, shown: &Update) -> Result<Option<IUpdate>> {
    let criteria = format!(
        "UpdateID='{}' and RevisionNumber={}",
        shown.id.guid, shown.id.revision
    );
    // SAFETY: calls on live objects; the only index is below the count.
    unsafe {
        let searcher = session.CreateUpdateSearcher()?;
        searcher.SetOnline(VARIANT_BOOL::from(false))?;
        // One that was shown is found, also when another replaces it.
        searcher.SetIncludePotentiallySupersededUpdates(VARIANT_BOOL::from(true))?;
        let found = searcher.Search(&BSTR::from(criteria))?.Updates()?;
        if found.Count()? != 1 {
            return Ok(None);
        }
        let u = found.get_Item(0)?;
        let same = plain(&u.Title()?.to_string()) == shown.title;
        Ok(same.then_some(u))
    }
}

fn only(u: &IUpdate) -> Result<IUpdateCollection> {
    // SAFETY: a known class and interface, then a call on the live object.
    unsafe {
        let one: IUpdateCollection =
            CoCreateInstance(&UpdateCollection, None, CLSCTX_INPROC_SERVER)?;
        one.Add(u)?;
        Ok(one)
    }
}

/// A result of Windows' as ours.
fn became(ended: i32, code: i32, restart: bool) -> Became {
    match Ended::from_number(ended) {
        Ended::Well => Became::Done { restart },
        Ended::WithErrors => Became::DoneWithErrors { code, restart },
        Ended::Stopped => Became::Stopped,
        _ => Became::Failed(if code < 0 { code } else { E_FAIL.0 }),
    }
}

/// Said when Windows didn't let a stopped job go: what became of it isn't known.
const GOES_ON: Became = Became::NotTried(
    "Windows is still at it and didn't stop when asked. The History tab says what became of it.",
);

fn install(
    session: &IUpdateSession,
    u: &IUpdate,
    shown: &Update,
    tell: &dyn Fn(u8),
    stop: &dyn Fn() -> bool,
) -> Result<Became> {
    // SAFETY: calls on live objects with values that outlive them; the callback is an object of
    // ours that any thread may call; the only index is that of the one update.
    unsafe {
        if !yes(u.EulaAccepted()) {
            if shown.terms.as_deref() != Some(u.EulaText()?.to_string().as_str()) {
                return Ok(Became::NotTried(
                    "Its licence terms aren't the ones that were shown. Check for updates again.",
                ));
            }
            u.AcceptEula()?;
        }
        let one = only(u)?;
        if !yes(u.IsDownloaded()) {
            let downloader = session.CreateUpdateDownloader()?;
            downloader.SetUpdates(&one)?;
            let job = downloader.BeginDownload(&told(), &told(), &VARIANT::default())?;
            // The first half of the way.
            let done = || {
                if let Ok(p) = job.GetProgress().and_then(|p| p.PercentComplete()) {
                    tell((p.clamp(0, 100) / 2) as u8);
                }
                job.IsCompleted().map(|b| b.as_bool())
            };
            match wait(done, || job.RequestAbort(), stop)? {
                Waited::Left => return Ok(GOES_ON),
                Waited::Stopped => {
                    // Nothing was installed yet.
                    let _ = downloader.EndDownload(&job);
                    return Ok(Became::Stopped);
                }
                Waited::Done => {}
            }
            let of = downloader.EndDownload(&job)?.GetUpdateResult(0)?;
            let ended = became(of.ResultCode()?.0, of.HResult()?, false);
            if !matches!(ended, Became::Done { .. } | Became::DoneWithErrors { .. }) {
                return Ok(ended);
            }
        }
        if stop() {
            return Ok(Became::Stopped);
        }
        let installer = quiet_installer(session)?;
        installer.SetUpdates(&one)?;
        let job = installer.BeginInstall(&told(), &told(), &VARIANT::default())?;
        let done = || {
            if let Ok(p) = job.GetProgress().and_then(|p| p.PercentComplete()) {
                tell((50 + p.clamp(0, 100) / 2) as u8);
            }
            job.IsCompleted().map(|b| b.as_bool())
        };
        if wait(done, || job.RequestAbort(), stop)? == Waited::Left {
            return Ok(GOES_ON);
        }
        // Also after a stop: Windows may have been done before it heard.
        let of = installer.EndInstall(&job)?.GetUpdateResult(0)?;
        Ok(became(
            of.ResultCode()?.0,
            of.HResult()?,
            yes(of.RebootRequired()),
        ))
    }
}

/// An installer that asks nothing on the screen.
fn quiet_installer(session: &IUpdateSession) -> Result<IUpdateInstaller> {
    // SAFETY: calls on live objects.
    unsafe {
        let installer = session.CreateUpdateInstaller()?;
        installer.SetAllowSourcePrompts(VARIANT_BOOL::from(false))?;
        installer
            .cast::<IUpdateInstaller2>()?
            .SetForceQuiet(VARIANT_BOOL::from(true))?;
        Ok(installer)
    }
}

fn hide(u: &IUpdate, hidden: bool) -> Result<Became> {
    // SAFETY: calls on a live object.
    unsafe {
        u.SetIsHidden(VARIANT_BOOL::from(hidden))?;
        // What Windows says now, not what was asked of it.
        Ok(match u.IsHidden()?.as_bool() == hidden {
            true => Became::Done { restart: false },
            false => return Err(Error::from(E_FAIL)),
        })
    }
}

fn uninstall(
    session: &IUpdateSession,
    u: &IUpdate,
    tell: &dyn Fn(u8),
    stop: &dyn Fn() -> bool,
) -> Result<Became> {
    // SAFETY: as in `install`.
    unsafe {
        let installer = quiet_installer(session)?;
        installer.SetUpdates(&only(u)?)?;
        let job = installer.BeginUninstall(&told(), &told(), &VARIANT::default())?;
        let done = || {
            if let Ok(p) = job.GetProgress().and_then(|p| p.PercentComplete()) {
                tell(p.clamp(0, 100) as u8);
            }
            job.IsCompleted().map(|b| b.as_bool())
        };
        if wait(done, || job.RequestAbort(), stop)? == Waited::Left {
            return Ok(GOES_ON);
        }
        let of = installer.EndUninstall(&job)?.GetUpdateResult(0)?;
        Ok(became(
            of.ResultCode()?.0,
            of.HResult()?,
            yes(of.RebootRequired()),
        ))
    }
}

/// Removes an update by its KB number with Windows' own tool, which asks once more in its window.
fn by_wusa(update: &Update) -> Became {
    let (Some(kb), Some(windows)) = (update.kbs.first().and_then(|k| kb_number(k)), system_dir())
    else {
        return Became::NotTried("It has no KB number that can be used.");
    };
    // By its full path: no other folder is looked in.
    let wusa = windows.join("System32").join("wusa.exe");
    let ran = Command::new(wusa)
        .arg("/uninstall")
        .arg(format!("/kb:{kb}"))
        .arg("/norestart")
        .status();
    match ran.map(|s| s.code()) {
        Ok(Some(code)) => by_exit_code(code),
        Ok(None) => Became::Failed(E_FAIL.0),
        Err(e) => Became::Failed(from_win32(e.raw_os_error().unwrap_or(0) as u32)),
    }
}

/// `HRESULT_FROM_WIN32`; 0 is no error's number, so it becomes the general one.
fn from_win32(code: u32) -> i32 {
    match code {
        0 => E_FAIL.0,
        1..=0xFFFF => (0x8007_0000 | code) as i32,
        code => code as i32,
    }
}

/// What `wusa` ended with: 0, a Windows error's number, or a code of Windows Update's.
fn by_exit_code(code: i32) -> Became {
    match code as u32 {
        0 => Became::Done { restart: false },
        // ERROR_SUCCESS_REBOOT_REQUIRED, ERROR_SUCCESS_REBOOT_INITIATED, WU_S_REBOOT_REQUIRED.
        3010 | 1641 | 0x0024_0005 => Became::Done { restart: true },
        // ERROR_CANCELLED, ERROR_INSTALL_USEREXIT: the person said no in its window.
        1223 | 1602 => Became::Stopped,
        code => Became::Failed(from_win32(code)),
    }
}

/// Gives each device of the driver the one it had before (`DiRollbackDriver`, newdev.dll, Windows
/// Vista and later; looked up at run time).
fn roll_back(update: &Update) -> Became {
    // Read again, right before: only a device that was shown and still runs this very driver.
    let now = super::devices();
    let shown = update.running_on();
    let is_shown = |d: &Device| shown.iter().any(|s| s.instance == d.instance);
    let all = now.iter().map(|p| &p.device);
    let devices: Vec<&Device> = all.filter(|d| is_shown(d) && update.runs_on(d)).collect();
    if devices.is_empty() {
        return Became::NotTried("No device of this PC uses it now.");
    }
    let (mut restart, mut failed, mut done) = (false, None, 0);
    for device in devices {
        match roll_back_one(&device.instance) {
            Ok(needs) => {
                restart |= needs;
                done += 1;
            }
            Err(code) => failed = Some(code),
        }
    }
    match failed {
        None => Became::Done { restart },
        Some(code) if done > 0 => Became::DoneWithErrors { code, restart },
        Some(code) => Became::Failed(code),
    }
}

fn roll_back_one(instance: &str) -> std::result::Result<bool, i32> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        HDEVINFO, SP_DEVINFO_DATA, SetupDiCreateDeviceInfoList, SetupDiOpenDeviceInfoW,
    };
    use windows_sys::Win32::Foundation::{GetLastError, HWND};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type RollBack =
        unsafe extern "system" fn(HDEVINFO, *const SP_DEVINFO_DATA, HWND, u32, *mut i32) -> i32;
    /// `ROLLBACK_FLAG_NO_UI`.
    const NO_WINDOW: u32 = 1;

    // SAFETY: no arguments.
    let last = || from_win32(unsafe { GetLastError() });
    // By its full path in the system's folder.
    let dll = wide(&(OsWin.system_dir().ok_or(E_FAIL.0)? + r"\newdev.dll"));
    // SAFETY: a NUL-terminated path; the library is never unloaded.
    let lib = unsafe { LoadLibraryW(dll.as_ptr()) };
    if lib.is_null() {
        return Err(last());
    }
    // SAFETY: a loaded library and a NUL-terminated name.
    let f = unsafe { GetProcAddress(lib, c"DiRollbackDriver".as_ptr().cast()) }.ok_or_else(last)?;
    // SAFETY: DiRollbackDriver has this signature (newdev.h).
    let f = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, RollBack>(f) };
    // SAFETY: an empty set of no class, with no window.
    let list = unsafe { SetupDiCreateDeviceInfoList(std::ptr::null(), std::ptr::null_mut()) };
    let list = icon::dev_list(list).ok_or_else(last)?;
    let id = wide(instance);
    let mut d = SP_DEVINFO_DATA {
        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    };
    // SAFETY: id is NUL-terminated; d's size is set.
    let opened =
        unsafe { SetupDiOpenDeviceInfoW(list.0, id.as_ptr(), std::ptr::null_mut(), 0, &mut d) };
    if opened == 0 {
        return Err(last());
    }
    let mut restart = 0;
    // SAFETY: d is a member of the set; no window; `restart` outlives the call.
    let done = unsafe { f(list.0, &d, std::ptr::null_mut(), NO_WINDOW, &mut restart) };
    if done == 0 {
        return Err(last());
    }
    Ok(restart != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update() -> Update {
        Update {
            id: mcl_winupdate::update::Id {
                guid: "00000000-0000-4000-8000-000000000001".into(),
                revision: 1,
            },
            title: "Example".into(),
            ..Update::default()
        }
    }

    /// Each act is refused twice: where it starts and right where the PC would be changed. Were one
    /// on, this would stop before it touches anything: the test doesn't start it then.
    #[test]
    fn an_act_that_is_off_does_nothing() {
        for act in [
            Act::Install,
            Act::Hide,
            Act::Unhide,
            Act::Remove,
            Act::RollBack,
        ] {
            if is_on(act) {
                continue;
            }
            let plan = Plan {
                act,
                takes: vec![update()],
                leaves: Vec::new(),
            };
            let told = |_: usize, _: u8| panic!("{act:?} started");
            let report = change(&plan, true, &told, &|| false);
            assert!(
                matches!(report, Report::Refused(w) if w.contains("yet")),
                "{act:?}"
            );
            let one = Pc.act(act, &update(), &|_| panic!("{act:?} started"), &|| false);
            assert!(matches!(one, Became::NotTried(_)), "{act:?}");
        }
    }

    #[test]
    fn the_removal_tools_answers_are_read_as_they_are_meant() {
        let failed = |c: u32| Became::Failed(c as i32);
        for (code, want) in [
            (0_u32, Became::Done { restart: false }),
            (3010, Became::Done { restart: true }),
            (0x0024_0005, Became::Done { restart: true }),
            (1223, Became::Stopped),
            (5, failed(0x8007_0005)),
            // Not installed: nothing was removed.
            (0x0024_0007, failed(0x0024_0007)),
            (0x800F_0825, failed(0x800F_0825)),
        ] {
            assert_eq!(by_exit_code(code as i32), want, "{code:#x}");
        }
    }

    #[test]
    fn a_result_without_a_code_is_still_a_failure() {
        assert_eq!(became(2, 0, true), Became::Done { restart: true });
        assert_eq!(became(4, 0, false), Became::Failed(E_FAIL.0));
        assert_eq!(became(5, 0, false), Became::Stopped);
        assert_eq!(became(77, 0, false), Became::Failed(E_FAIL.0));
        let code = 0x8007_0070_u32 as i32;
        assert_eq!(became(4, code, false), Became::Failed(code));
        assert_eq!(
            became(3, code, false),
            Became::DoneWithErrors {
                code,
                restart: false
            }
        );
    }
}
