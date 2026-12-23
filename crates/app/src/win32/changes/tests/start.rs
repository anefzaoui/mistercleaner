//! How the helper is started, and the rule an elevated app's has on its process.
//! This test program plays the helper ([`answers_its_input`]).

use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Command;
use std::time::Duration;

use windows_sys::Win32::System::Threading::{GetProcessId, GetThreadId, OpenProcess, OpenThread};

use super::super::super::{as_unelevated, is_elevated};
use super::super::start::{ADMINS_ONLY, Started, command_line, piped, ruled, start};
use super::super::{ended, sddl_of};

/// Says back the line it is told, then ends.
#[test]
#[ignore = "the tests of the helper's start run it as a process of their own"]
fn answers_its_input() {
    let (told, line) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        let _ = told.send(line);
    });
    let line = line.recv_timeout(Duration::from_secs(60));
    // Straight to the output: the test harness keeps what `println!` writes.
    let said = format!("\nheard {}\n", line.unwrap_or_default().trim_end());
    let _ = std::io::stdout().write_all(said.as_bytes());
}

fn its_args() -> [&'static str; 4] {
    let name = concat!(module_path!(), "::answers_its_input");
    let (_, name) = name.split_once("::").unwrap();
    [name, "--exact", "--ignored", "--nocapture"]
}

/// The helper hears the app and is heard, then ends.
fn talks(mut started: Started) {
    started.input.write_all(b"the app\n").unwrap();
    let heard = BufReader::new(started.said)
        .lines()
        .any(|line| line.unwrap() == "heard the app");
    assert!(heard);
    assert!(ended(&started.process, Duration::from_secs(20)));
}

/// The owner and the access rule of a process or a thread.
pub(in crate::win32) fn rule_of(h: &impl AsRawHandle) -> String {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION};
    let none: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut sd = std::ptr::null_mut();
    // SAFETY: a live handle; `sd` receives a descriptor, freed below.
    let e = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            none.cast(),
            none.cast(),
            none.cast(),
            none.cast(),
            &mut sd,
        )
    };
    assert_eq!(e, 0);
    // SAFETY: the descriptor just given, freed once, after its last use.
    unsafe {
        let text = sddl_of(sd).unwrap();
        LocalFree(sd);
        text
    }
}

/// Why a normal program of this account can't open the process or thread of `open` for `right`;
/// none when it can.
fn refused(open: impl Fn(u32) -> *mut std::ffi::c_void + Sync, right: u32) -> Option<i32> {
    as_unelevated(|| {
        let h = open(right);
        if h.is_null() {
            return std::io::Error::last_os_error().raw_os_error();
        }
        // SAFETY: a handle just opened, owned once.
        drop(unsafe { OwnedHandle::from_raw_handle(h) });
        None
    })
}

/// The rule is there from the start, on the process and its thread: only administrators and the
/// system have any right to them. Here, a thread of this account without an administrator's rights
/// asks for what it takes to end, suspend or change them, and is refused; that isn't a proof for
/// every program and Windows. The app talks to the helper all the same.
#[test]
fn the_rule_is_there_from_the_start_and_refuses_an_unelevated_thread() {
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows_sys::Win32::Storage::FileSystem::{WRITE_DAC, WRITE_OWNER};
    use windows_sys::Win32::System::Threading::{
        PROCESS_CREATE_THREAD, PROCESS_DUP_HANDLE, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
        PROCESS_TERMINATE, PROCESS_VM_OPERATION, PROCESS_VM_WRITE, THREAD_SET_CONTEXT,
        THREAD_SUSPEND_RESUME, THREAD_TERMINATE,
    };
    let elevated = is_elevated() == Some(true);
    // Only an administrator can make them the owner; the account itself stays it here otherwise,
    // and an owner may always change the rule.
    let rule = match elevated {
        true => ADMINS_ONLY,
        false => ADMINS_ONLY.strip_prefix("O:BA").unwrap(),
    };
    let exe = std::env::current_exe().unwrap();
    let (started, thread) = ruled(&exe, &its_args(), rule).unwrap();
    for h in [&started.process, &thread] {
        let is = rule_of(h);
        eprintln!("the rule: {is}");
        assert!(
            is.ends_with("D:P(A;;0x1fffff;;;BA)(A;;0x1fffff;;;SY)"),
            "{is}"
        );
        assert!(!elevated || is.starts_with("O:BA"), "{is}");
    }
    // SAFETY: live handles; both calls take plain values.
    let (pid, tid) = unsafe {
        (
            GetProcessId(started.process.as_raw_handle()),
            GetThreadId(thread.as_raw_handle()),
        )
    };
    let owners = if elevated {
        vec![WRITE_DAC, WRITE_OWNER]
    } else {
        not_checked("the rule's owner");
        Vec::new()
    };
    let rights = [
        PROCESS_TERMINATE,
        PROCESS_SUSPEND_RESUME,
        PROCESS_VM_WRITE,
        PROCESS_VM_OPERATION,
        PROCESS_CREATE_THREAD,
        PROCESS_DUP_HANDLE,
        PROCESS_SET_INFORMATION,
    ];
    let denied = Some(ERROR_ACCESS_DENIED as i32);
    for right in rights.iter().chain(&owners) {
        // SAFETY: plain values; the handle, if any, is owned by `refused`.
        let open = |right| unsafe { OpenProcess(right, 0, pid) };
        assert_eq!(refused(open, *right), denied, "process, {right:#x}");
    }
    let rights = [THREAD_TERMINATE, THREAD_SUSPEND_RESUME, THREAD_SET_CONTEXT];
    for right in rights.iter().chain(&owners) {
        // SAFETY: as above.
        let open = |right| unsafe { OpenThread(right, 0, tid) };
        assert_eq!(refused(open, *right), denied, "thread, {right:#x}");
    }
    talks(started);
}

/// What only an elevated run checks wasn't here: said past the test harness, which shows to no one
/// what a test that passed printed; and a failure in CI, which is to run elevated.
fn not_checked(what: &str) {
    let _ = std::io::stderr().write_all(format!("NOT CHECKED, not elevated: {what}\n").as_bytes());
    assert!(
        std::env::var_os("CI").is_none(),
        "not checked in CI: {what}"
    );
}

/// Who gets the rule: an elevated app's helper. One that isn't elevated starts its helper as ever,
/// with the rule Windows gives any process.
#[test]
fn only_an_elevated_app_sets_the_rule() {
    let exe = std::env::current_exe().unwrap();
    let mut command = Command::new(&exe);
    command.args(its_args());
    let any = piped(command).unwrap();
    let plain = start(&exe, &its_args(), false).unwrap();
    assert_eq!(rule_of(&plain.process), rule_of(&any.process));
    assert!(!rule_of(&plain.process).contains("D:P(A;;0x1fffff;;;BA)(A;;0x1fffff;;;SY)"));
    talks(any);
    talks(plain);
    if is_elevated() == Some(true) {
        let ruled = start(&exe, &its_args(), true).unwrap();
        let is = rule_of(&ruled.process);
        assert!(
            is.contains("D:P(A;;0x1fffff;;;BA)(A;;0x1fffff;;;SY)"),
            "{is}"
        );
        talks(ruled);
    } else {
        // Making the administrators the owner is refused: the rule was asked for.
        assert!(start(&exe, &its_args(), true).is_err());
        not_checked("an elevated app's start");
    }
}

/// The program reads its arguments as they were given.
#[test]
fn a_command_line_is_split_as_it_was_given() {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::UI::Shell::CommandLineToArgvW;
    let exe = r"C:\Program Files\Mister Cleaner\mistercleaner.exe";
    let args = [
        "--restore-point",
        "Mister Cleaner: Test",
        "",
        "a \"quoted\" one",
        r"ends in \",
        r"C:\a\\b",
        r#"\\" --restore-point "x"#,
        "é 日本 🧹",
        "\t",
    ];
    let line = command_line(exe.as_ref(), &args);
    let mut count = 0;
    // SAFETY: a NUL-terminated line; what is given back holds `count` NUL-terminated strings and
    // is freed once, after its last use.
    let split: Vec<String> = unsafe {
        let all = CommandLineToArgvW(line.as_ptr(), &mut count);
        assert!(!all.is_null());
        let split = (0..count as usize).map(|n| {
            let p = *all.add(n);
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            String::from_utf16(std::slice::from_raw_parts(p, len)).unwrap()
        });
        let split = split.collect();
        LocalFree(all.cast());
        split
    };
    assert_eq!(split[0], exe);
    assert_eq!(split[1..], args);
}
