use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use super::super::as_unelevated;
use super::*;
use crate::adminjob::{Fingerprint, Number, Starts, fingerprint};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn entry() -> Fingerprint {
    fingerprint(0, &[65], Starts::File(b"a"), None)
}

fn asked() -> Asked {
    Asked {
        number: Number::of([7; 16]),
        job: Job::Startup {
            on: false,
            entries: vec![entry()],
        },
    }
}

fn words(asked: &Asked) -> Vec<OsString> {
    asked.words().into_iter().map(OsString::from).collect()
}

/// It does nothing without administrator rights, nor while others can still change it, whatever is asked.
#[test]
fn it_answers_only_as_administrator_and_ready() {
    let job = words(&asked());
    for words in [job.clone(), Vec::new(), vec!["--section".into()]] {
        assert_eq!(answer(words.clone(), Some(false), true), Code::NoRights);
        assert_eq!(answer(words.clone(), None, true), Code::NoRights);
        assert_eq!(answer(words, Some(true), false), Code::Failed);
    }
    assert_eq!(answer(Vec::new(), Some(true), true), Code::Refused);
    assert_eq!(answer(job, Some(true), true), Code::NotHere);
}

/// What the app is told for each way a start can end.
#[test]
fn each_end_has_its_name() {
    let program = || Ok(PathBuf::from("mistercleaner.exe"));
    let ended = |result| run_with(program(), &asked(), |_, _| result);
    assert_eq!(
        ended(Ok(Some(Code::NothingFits as u32))),
        Ended::Said(Code::NothingFits)
    );
    assert_eq!(ended(Err(ERROR_CANCELLED)), Ended::No);
    assert_eq!(ended(Err(5)), Ended::NotStarted(5));
    assert_eq!(ended(Ok(None)), Ended::Unknown);
    // Ended by another program, or by Windows.
    for code in [0, 1, 101, 0xc000_0005] {
        assert_eq!(ended(Ok(Some(code))), Ended::Unknown, "{code:#x}");
    }
}

/// The helper gets its switch first and then the job, which it reads as it was asked.
#[test]
fn the_helper_is_started_with_its_job() {
    let mut line = None;
    run_with(Ok(PathBuf::from("a.exe")), &asked(), |exe, words| {
        line = Some((exe.to_path_buf(), words.to_vec()));
        Ok(None)
    });
    let (exe, words) = line.expect("started");
    assert_eq!(exe, Path::new("a.exe"));
    assert_eq!(words[0], SWITCH);
    // Nothing in it that a command line would need quotes for.
    let plain = |w: &String| w.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    assert!(words.iter().all(plain), "{words:?}");
    assert_eq!(read(words[1..].iter().map(OsString::from)), Ok(asked()));
}

/// A program whose file isn't held, or was swapped: nothing starts, so no prompt names it.
#[test]
fn a_program_that_isnt_held_asks_nothing() {
    let ended = run_with(Err("swapped".to_owned()), &asked(), |_, _| {
        panic!("a prompt")
    });
    assert_eq!(ended, Ended::NotOurs("swapped".to_owned()));
}

/// The test `name` of this file alone, in a process of its own: what it says.
fn alone(name: &str) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--ignored", "--nocapture", "--test-threads=1"])
        .arg(format!("win32::adminjob::tests::{name}"))
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
    said
}

/// Whether a normal program of the account can open this process, and its thread `id`, to end them.
fn open_to_all(id: u32) -> (bool, bool) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, OpenThread, PROCESS_TERMINATE, THREAD_TERMINATE,
    };
    let opened = |h: HANDLE| {
        // SAFETY: a handle just opened, owned once.
        (!h.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(h) })
    };
    as_unelevated(|| {
        // SAFETY: plain numbers; each returns a handle or null.
        let (process, thread) = unsafe {
            (
                OpenProcess(PROCESS_TERMINATE, 0, GetCurrentProcessId()),
                OpenThread(THREAD_TERMINATE, 0, id),
            )
        };
        (opened(process).is_some(), opened(thread).is_some())
    })
}

fn this_thread() -> u32 {
    // SAFETY: returns the thread's number.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

/// The rule closes the process, its thread and each later thread to the account's programs. Here
/// with the account as the owner and nothing for it: an account that isn't an administrator can't
/// give a thing to the administrators (the next test has that one, when it is run as one).
#[test]
fn the_rule_closes_the_process_and_its_threads() {
    let said = alone("rule_in_a_process_of_its_own");
    assert!(said.contains("before: (true, true)"), "{said}");
    assert!(said.contains("this one: (false, false)"), "{said}");
    assert!(said.contains("a later one: (false, false)"), "{said}");
}

#[test]
#[ignore = "changes its own process: run by the_rule_closes_the_process_and_its_threads"]
fn rule_in_a_process_of_its_own() {
    println!("before: {:?}", open_to_all(this_thread()));
    let user = super::super::user_sid().unwrap();
    only_for(&format!("O:{user}D:P(A;;GA;;;SY)")).unwrap();
    println!("this one: {:?}", open_to_all(this_thread()));
    let later = std::thread::spawn(|| open_to_all(this_thread()));
    println!("a later one: {:?}", later.join().unwrap());
}

/// As an administrator, the helper closes itself to the account's normal programs.
#[test]
#[ignore = "changes its own process: run by the_administrators_rule_closes_it_too"]
fn administrators_rule_in_a_process_of_its_own() {
    only_for(ADMINS_ONLY).unwrap();
    println!("closed: {:?}", open_to_all(this_thread()));
}

/// The rule the helper gives itself. Only an administrator can: CI's runs are one.
#[test]
fn the_administrators_rule_closes_it_too() {
    if is_elevated() != Some(true) {
        eprintln!("NOT CHECKED, not elevated: the rule the helper gives itself");
        assert!(std::env::var_os("CI").is_none(), "not checked in CI");
        return;
    }
    let said = alone("administrators_rule_in_a_process_of_its_own");
    assert!(said.contains("closed: (false, false)"), "{said}");
}
