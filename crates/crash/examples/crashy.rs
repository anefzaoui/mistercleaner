//! The end-to-end test's program (tests/e2e.rs): `crashy <freeze|panic|crash|thread-crash|exit>
//! <data dir> [<text>]` keeps its log in the data folder, starts its monitor (itself with
//! `--crash-monitor`), attaches the crash handler as Mister Cleaner will, and then freezes its
//! main thread, panics, crashes (on a thread of its own with `thread-crash`), or ends without its
//! clean mark (`exit`). `<text>` goes into its log and its panic's message. The monitor runs the
//! crate's own watch (`monitor::watch`): it writes the dump, then the report
//! (`<data>/crashes/*.txt`), and exits. With `CRASHY_MONITOR_LATE_MS` set, the monitor listens
//! that much later. With `CRASHY_NO_ERROR_STREAM` set, crashy's standard error is no open handle.
//!
//! It opens no window: Windows' error boxes are off for it and its monitor (`SetErrorMode`), and
//! both run in the console of whoever started them (never a console of their own).
//!
//! Test code, and the only `unsafe` in this crate, allowed function by function where nothing
//! else can do it: opening the app's process for the monitor (`OpenProcess`), marking and renaming a
//! dump's file by its handle (`SetFileInformationByHandle`), attaching the crash
//! handler (crash-handler's `make_crash_event` is an unsafe
//! fn: its closure runs inside a crash), crashing for real (a write through a null pointer: the
//! crash the reports are about), keeping Windows' error boxes off (`SetErrorMode`: no window on
//! anyone's screen), and giving itself a standard error that is no handle (`SetStdHandle`). Mister
//! Cleaner's own code keeps those calls in the app's win32.rs.
//! Adapted from Mister Download Manager's `crates/crash/examples/crashy.rs`.

#[cfg(windows)]
fn main() {
    windows::main();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("crashy: Mister Cleaner's crash reports are Windows only");
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use mcl_crash::client::Reporter;
    use mcl_crash::crash_handler::{CrashEventResult, CrashHandler, make_crash_event};
    use mcl_crash::dumpfile::ByHandle;
    use mcl_crash::logs;
    use mcl_crash::monitor::{self, Outcome};
    use mcl_crash::protocol::{Freeze, Panic, Session};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_INFO, FILE_RENAME_INFO, FileDispositionInfo, FileRenameInfo,
        SetFileInformationByHandle,
    };

    pub fn main() {
        quiet_errors();
        let args: Vec<String> = std::env::args().collect();
        if let Some(m) = mcl_crash::MonitorArgs::parse(&args) {
            run_monitor(m);
            return;
        }
        let mode = args[1].clone();
        let data = PathBuf::from(&args[2]);
        let said = args.get(3).cloned().unwrap_or_default();
        logs::init(&data, logs::APP);
        tracing::info!(target: APP, "crashy {mode} starting");
        if !said.is_empty() {
            tracing::info!(target: APP, "crashy says {said}");
        }
        if std::env::var_os(NO_ERROR_STREAM).is_some() {
            lose_error_stream();
        }
        let exe = std::env::current_exe().unwrap();
        let reporter = Reporter::start(&exe, &data).expect("the monitor starts");
        // The test waits for the monitor to be done before it removes the data folder.
        println!("monitor {}", reporter.monitor_pid().unwrap_or_default());
        reporter.session(&Session {
            version: "test".into(),
            os: "Windows".into(),
            pid: std::process::id(),
            exe: exe.display().to_string(),
            started: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64),
            ..Default::default()
        });
        let handler = Arc::new(attach(reporter.clone()));
        // Its first moments: no one is connected yet, as its monitor waits for it to be gone
        // (MONITOR_AFTER_APP).
        if mode == "early-crash" {
            assert!(!reporter.connected(), "the monitor was there already");
            tracing::info!(target: APP, "crashy crashes before its monitor is there");
            logs::flush(Duration::from_secs(2));
            crashy_crashes_here();
        }
        // The monitor answers on a thread of its own once the first half second has passed: a
        // crash before then has no one to dump it, as in the app. The tests are about the
        // reports, so they wait for the connection first (a slow CI runner can take seconds to
        // start it).
        let until = std::time::Instant::now() + Duration::from_secs(60);
        while !reporter.connected() && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        if !reporter.connected() {
            eprintln!("crashy: never connected to its monitor; {mode} goes unreported");
        }

        match mode.as_str() {
            "freeze" => {
                let lock = Arc::new(Mutex::new(()));
                let (l, h, rep) = (lock.clone(), handler.clone(), reporter.clone());
                let (held, frozen) = (std::sync::mpsc::channel(), std::sync::mpsc::channel());
                let (held_tx, held_rx) = held;
                let (frozen_tx, frozen_rx) = frozen;
                std::thread::Builder::new()
                    .name("watchdog".into())
                    .spawn(move || {
                        let _held = l.lock().unwrap();
                        held_tx.send(()).unwrap();
                        // The window thread is inside its frozen function: whenever the dump
                        // catches it, that function is on its stack.
                        frozen_rx.recv().unwrap();
                        // The window thread is the main one: the dump's first.
                        rep.freeze(&Freeze {
                            ui_thread: 0,
                            main: true,
                            seconds: 1,
                            busy: None,
                            step: "crashy's frozen lock".into(),
                        });
                        simulate(&h);
                        // The dump is written while this thread waits for the answer: done.
                        rep.clean();
                        logs::flush(Duration::from_secs(2));
                        std::process::exit(0);
                    })
                    .unwrap();
                held_rx.recv().unwrap();
                crashy_frozen_here(&lock, frozen_tx);
            }
            "panic" => {
                let (h, rep) = (handler.clone(), reporter.clone());
                std::panic::set_hook(Box::new(move |info| {
                    rep.panic(&Panic {
                        message: info.payload_as_str().unwrap_or("").to_owned(),
                        location: info.location().map(|l| l.to_string()).unwrap_or_default(),
                        thread: std::thread::current().name().unwrap_or("?").to_owned(),
                        backtrace: std::backtrace::Backtrace::force_capture().to_string(),
                    });
                    simulate(&h);
                }));
                crashy_panics_here(&said);
            }
            "thread-crash" => {
                let _ = std::thread::Builder::new()
                    .name("crasher".into())
                    .spawn(crashy_crashes_here)
                    .unwrap()
                    .join();
            }
            "exit" => {
                // Gone without the clean mark, as when the process is ended from outside: the
                // monitor sees the connection close with no word of a clean exit.
                tracing::info!(target: APP, "crashy leaves without its clean mark");
                logs::flush(Duration::from_secs(2));
                std::process::exit(3);
            }
            _ => crashy_crashes_here(),
        }
    }

    #[inline(never)]
    fn crashy_frozen_here(lock: &Mutex<()>, inside: std::sync::mpsc::Sender<()>) {
        let _ = inside.send(());
        let _never = lock.lock();
        unreachable!();
    }

    #[inline(never)]
    fn crashy_panics_here(said: &str) {
        panic!("crashy: a test panic {said}");
    }

    #[inline(never)]
    #[allow(unsafe_code)]
    fn crashy_crashes_here() {
        // A write through a null pointer: an access violation, caught natively.
        unsafe { std::ptr::write_volatile(std::ptr::null_mut::<u32>(), 1) };
    }

    fn simulate(h: &CrashHandler) {
        h.simulate_exception(None);
    }

    /// No window of Windows' own for what crashy does on purpose: no Windows Error Reporting box
    /// for its crash (whatever the crash handler misses), no box for a missing drive. Its
    /// monitor inherits the same.
    #[allow(unsafe_code)]
    fn quiet_errors() {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
        };
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX)
        };
    }

    /// Set: crashy's standard error is a number that is no open handle ([`lose_error_stream`]).
    const NO_ERROR_STREAM: &str = "CRASHY_NO_ERROR_STREAM";

    /// Leave this process with a standard error that can't be used or handed on, as a program can
    /// be started with. No safe call sets one.
    #[allow(unsafe_code)]
    fn lose_error_stream() {
        use windows_sys::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};
        /// Far above any handle of a process this small.
        const NO_HANDLE: usize = 0x00de_adb0;
        // SAFETY: only stores the number; whoever uses it gets "the handle is invalid".
        let set = unsafe { SetStdHandle(STD_ERROR_HANDLE, NO_HANDLE as _) };
        assert_ne!(set, 0, "the standard error is replaced");
    }

    /// The crash handler, as Mister Cleaner will attach it: a crash asks the monitor for its
    /// dump. crash-handler's event is an unsafe fn because its closure runs inside a crash; this
    /// one only asks the reporter, which takes no lock and allocates nothing.
    #[allow(unsafe_code)]
    fn attach(reporter: Arc<Reporter>) -> CrashHandler {
        CrashHandler::attach(unsafe {
            make_crash_event(move |cc| CrashEventResult::Handled(reporter.dump(cc)))
        })
        .unwrap()
    }

    /// The app's process held open for its monitor, as the app's win32.rs does (which also checks
    /// that it is older than the monitor). No safe call opens a process.
    #[allow(unsafe_code)]
    fn hold(pid: u32) -> std::io::Result<std::os::windows::io::OwnedHandle> {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
        };
        // SAFETY: opens a process by its id; the handle is owned right after.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
            if h.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(OwnedHandle::from_raw_handle(h))
        }
    }

    /// What the monitor does with a dump's file by its handle, as the app's win32.rs does.
    #[allow(unsafe_code)]
    const FILES: ByHandle = ByHandle {
        going: |file, going| {
            let info = FILE_DISPOSITION_INFO { DeleteFile: going };
            // SAFETY: the class's structure, read during the call.
            unsafe {
                set(
                    file,
                    FileDispositionInfo,
                    &raw const info,
                    size_of_val(&info),
                )
            }
        },
        rename: |file, to| {
            let to: Vec<u16> = to.as_os_str().encode_wide().collect();
            let names_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
            let size = names_at + (to.len() + 1) * 2;
            let mut buf = vec![0u64; size.div_ceil(8)];
            let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
            // SAFETY: `buf` is zeroed (nothing replaced, no root folder), aligned, and holds the
            // structure with the path in place of its one-character array.
            unsafe {
                (*info).FileNameLength = (to.len() * 2) as u32;
                let name = buf.as_mut_ptr().cast::<u8>().add(names_at).cast::<u16>();
                std::ptr::copy_nonoverlapping(to.as_ptr(), name, to.len());
                set(file, FileRenameInfo, buf.as_ptr(), size)
            }
        },
    };

    /// `SetFileInformationByHandle`. SAFETY: `info` points to `size` bytes of what `class` takes.
    #[allow(unsafe_code)]
    unsafe fn set<T>(file: &File, class: i32, info: *const T, size: usize) -> std::io::Result<()> {
        let h = std::os::windows::io::AsRawHandle::as_raw_handle(file);
        // SAFETY: an open handle; `info` is the caller's word.
        let ok = unsafe { SetFileInformationByHandle(h, class, info.cast(), size as u32) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// What crashy logs as: the app's own target, which the log keeps at its default filter.
    const APP: &str = "mistercleaner";

    /// `CRASHY_MONITOR_LATE_MS`: the monitor waits this long before it listens, as one slow to
    /// start does (a cold disk, a virus scan of a new program, a busy CI runner).
    const MONITOR_LATE: &str = "CRASHY_MONITOR_LATE_MS";

    /// Set: the monitor listens only once the app's process has ended, however long that takes.
    const MONITOR_AFTER_APP: &str = "CRASHY_MONITOR_AFTER_APP";

    /// Waits until the process `pid` has ended. No safe call waits for another program's process.
    #[allow(unsafe_code)]
    fn wait_until_ended(pid: u32) {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::{
            INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        // SAFETY: opens a process by its id; the handle is owned right after and open while waited on.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            // It has ended already.
            if h.is_null() {
                return;
            }
            let app = OwnedHandle::from_raw_handle(h);
            let ended = WaitForSingleObject(app.as_raw_handle(), INFINITE);
            assert_eq!(
                ended, WAIT_OBJECT_0,
                "the app's process can't be waited for"
            );
        }
    }

    /// The monitor, as `--crash-monitor` will run it in Mister Cleaner: its own log, the crate's
    /// watch, and the report made from a dump (the app's report window does that, behind it).
    fn run_monitor(m: mcl_crash::MonitorArgs) {
        if let Some(ms) = std::env::var(MONITOR_LATE)
            .ok()
            .and_then(|v| v.parse().ok())
        {
            std::thread::sleep(Duration::from_millis(ms));
        }
        if std::env::var_os(MONITOR_AFTER_APP).is_some() {
            wait_until_ended(m.parent);
        }
        logs::init_monitor(&m.data);
        // What the app says of itself, for one that ended before it could.
        let about = || Session {
            version: "test".into(),
            os: "Windows".into(),
            pid: m.parent,
            ..Default::default()
        };
        match monitor::watch(&m, hold, FILES, about) {
            Outcome::Dump {
                dump, kind, notes, ..
            } => {
                // The example's own debug info is beside it (no .sym store needed).
                mcl_crash::report::make(dump.as_deref(), kind, *notes, &m.data, &[]);
            }
            Outcome::Exited(_) | Outcome::Closed => {}
            Outcome::Failed(e) => tracing::warn!(target: APP, "monitor: {e}"),
        }
        logs::flush(Duration::from_secs(2));
    }
}
