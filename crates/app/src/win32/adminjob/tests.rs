use std::cmp::Ordering;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use super::super::as_unelevated;
use super::super::changes::tests::start::rule_of;
use super::*;
use crate::adminjob::{Fingerprint, Number, Place, Starts, entries::known_by, fingerprint};
use crate::tools::fake::FakePc;
use crate::tools::startup::exact::{Contents, whole_computers};
use crate::tools::startup::{APPROVED, RUN};
use crate::tools::{Hive, Raw, Stored};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn entry() -> Fingerprint {
    fingerprint(Place::Run, &[65], Starts::File(b"a"), None)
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
    let answer = |words, elevated, ready| answer(words, elevated, ready, &FakePc::new());
    for words in [job.clone(), Vec::new(), vec!["--section".into()]] {
        assert_eq!(answer(words.clone(), Some(false), true), Code::NoRights);
        assert_eq!(answer(words.clone(), None, true), Code::NoRights);
        assert_eq!(answer(words, Some(true), false), Code::Failed);
    }
    assert_eq!(answer(Vec::new(), Some(true), true), Code::Refused);
    assert_eq!(answer(job, Some(true), true), Code::NotHere);
}

/// The counting job says how many are there, exactly as they were seen, and changes nothing.
#[test]
fn it_counts_the_entries_that_fit() {
    let pc = FakePc::new()
        .everyone(r"C:\Start")
        .text(Hive::Machine, RUN, "A", "a.exe")
        .text(Hive::Machine, RUN, "B", "b.exe");
    let there: Vec<Fingerprint> = whole_computers(&pc)
        .entries
        .iter()
        .map(|e| known_by(&pc, e).unwrap().unwrap())
        .collect();
    assert_eq!(there.len(), 2);
    let ends = |pc: &FakePc, entries: &[Fingerprint]| {
        let look = Asked {
            number: Number::of([7; 16]),
            job: Job::Look {
                entries: entries.to_vec(),
            },
        };
        answer(words(&look), Some(true), true, pc)
    };
    assert_eq!(ends(&pc, &there), Code::Done);
    assert_eq!(ends(&pc, &[there[0], entry()]), Code::SomeFit);
    assert_eq!(ends(&pc, &[entry()]), Code::NothingFits);
    // What wasn't read may hold the one that is missing.
    let half = pc.refuse(Hive::Machine32, RUN);
    assert_eq!(ends(&half, &[there[0], entry()]), Code::Unread);
    assert_eq!(ends(&half, &there), Code::Done);
}

/// A made-up registry, and a real folder as everyone's Startup folder.
struct RealFolder {
    pc: FakePc,
    dir: PathBuf,
}

impl Reader for RealFolder {
    fn has_32_bit_view(&self) -> bool {
        self.pc.has_32_bit_view()
    }
    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String> {
        self.pc.raw_values(hive, key)
    }
    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String> {
        self.pc.raw_value(hive, key, name)
    }
    fn everyones_folder(&self) -> Option<PathBuf> {
        Some(self.dir.clone())
    }
    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String> {
        ThisPc.raw_names(dir)
    }
    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf {
        ThisPc.at(dir, name)
    }
    fn raw_file(&self, path: &Path, cap: u64) -> Contents {
        ThisPc.raw_file(path, cap)
    }
    fn order(&self, a: &[u16], b: &[u16]) -> Ordering {
        ThisPc.order(a, b)
    }
}

/// A shortcut another program holds, or whose record can't be read, isn't gone; a deleted one is.
#[test]
fn a_shortcut_that_cant_be_read_isnt_gone() {
    let own = super::super::tests::scratch();
    let link = own.path().join("a.lnk");
    std::fs::write(&link, b"a").unwrap();
    std::fs::create_dir(own.path().join("Tools")).unwrap();
    let mut pc = RealFolder {
        pc: FakePc::new(),
        dir: own.path().to_path_buf(),
    };
    let entries: Vec<Fingerprint> = whole_computers(&pc)
        .entries
        .iter()
        .filter_map(|e| known_by(&pc, e).unwrap())
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(look(&pc, &entries), Code::Done);
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&link)
        .unwrap();
    assert_eq!(look(&pc, &entries), Code::Unread, "held");
    drop(held);
    assert_eq!(look(&pc, &entries), Code::Done);
    pc.pc = FakePc::new().refuse(Hive::Machine, &format!(r"{APPROVED}\StartupFolder"));
    assert_eq!(look(&pc, &entries), Code::Unread, "its record");
    pc.pc = FakePc::new();
    std::fs::remove_file(&link).unwrap();
    assert_eq!(look(&pc, &entries), Code::NothingFits, "deleted");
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

/// This process or thread, by the handle that stands for it.
struct Own(HANDLE);

impl AsRawHandle for Own {
    fn as_raw_handle(&self) -> HANDLE {
        self.0
    }
}

/// The owner and the rule of this process, or of this thread.
fn rule_here(process: bool) -> String {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread};
    // SAFETY: they return pseudo-handles.
    rule_of(&Own(unsafe {
        match process {
            true => GetCurrentProcess(),
            false => GetCurrentThread(),
        }
    }))
}

/// Whether a normal program of the account can open this process to end it.
fn others_can_end_it() -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, PROCESS_TERMINATE,
    };
    as_unelevated(|| {
        // SAFETY: plain numbers; it returns a handle or null.
        let h = unsafe { OpenProcess(PROCESS_TERMINATE, 0, GetCurrentProcessId()) };
        // SAFETY: a handle just opened, owned once.
        (!h.is_null())
            .then(|| unsafe { OwnedHandle::from_raw_handle(h) })
            .is_some()
    })
}

/// The rule is on the process, on its thread and on each later one, with its owner, and a normal
/// program of the account can no longer end the process. An account that isn't an administrator
/// can't give a thing to the administrators: there, the rule gives it to the account itself, and
/// nothing for it.
#[test]
fn the_rule_closes_the_process_and_its_threads() {
    let elevated = is_elevated() == Some(true);
    let said = alone("rule_in_a_process_of_its_own");
    let (owner, rights) = match elevated {
        true => ("O:BA".to_owned(), "(A;;0x1fffff;;;BA)(A;;0x1fffff;;;SY)"),
        false => {
            eprintln!("NOT CHECKED, not elevated: the administrators' rule");
            assert!(std::env::var_os("CI").is_none(), "not checked in CI");
            let user = super::super::user_sid().unwrap();
            (format!("O:{user}"), "(A;;0x1fffff;;;SY)")
        }
    };
    assert!(said.contains("before: true"), "{said}");
    assert!(said.contains("after: false"), "{said}");
    for what in ["process: ", "thread: ", "later: "] {
        let rule = said
            .lines()
            .find_map(|line| Some(line.split_once(what)?.1))
            .expect(what);
        assert!(rule.starts_with(&owner), "{what}{rule}");
        let (_, is) = rule.split_once("D:").expect("its rights");
        // "P": nothing is inherited, which a process or a thread never does.
        assert_eq!(is.trim_start_matches('P'), rights, "{what}{rule}");
    }
}

#[test]
#[ignore = "changes its own process: run by the_rule_closes_the_process_and_its_threads"]
fn rule_in_a_process_of_its_own() {
    println!("before: {}", others_can_end_it());
    let user = super::super::user_sid().unwrap();
    let rule = if is_elevated() == Some(true) {
        // Windows can be set so that what an administrator makes is the account's own.
        set_default(&Descriptor::of(&format!("O:{user}D:(A;;GA;;;{user})")).unwrap()).unwrap();
        ADMINS_ONLY.to_owned()
    } else {
        format!("O:{user}D:P(A;;GA;;;SY)")
    };
    only_for(&rule).unwrap();
    println!("process: {}", rule_here(true));
    println!("thread: {}", rule_here(false));
    let later = std::thread::spawn(|| rule_here(false));
    println!("later: {}", later.join().unwrap());
    println!("after: {}", others_can_end_it());
}

/// A job the helper would refuse asks nothing: no one says yes to a prompt for it.
#[test]
fn a_job_the_helper_would_refuse_asks_nothing() {
    let number = Number::of([7; 16]);
    let startup = |entries| Job::Startup { on: true, entries };
    let many =
        |n: u8| (0..n).map(|n| fingerprint(Place::Run, &[n.into()], Starts::File(b""), None));
    for job in [
        startup(Vec::new()),
        startup(vec![entry(), entry()]),
        startup(many(26).collect()),
        Job::StartupUndo { of: number },
    ] {
        let asked = Asked { number, job };
        let ended = run_with(Ok(PathBuf::from("a.exe")), &asked, |_, _| {
            panic!("a prompt")
        });
        assert_eq!(ended, Ended::NoJob, "{asked:?}");
    }
}
