//! A real freeze, panic, crash and unexplained exit, end to end: examples/crashy.rs does it, its
//! monitor (another process: crashy started with `--crash-monitor`) writes the minidump, reads
//! it with the example's own debug info, and the report names the function where it happened.
//! Adapted from Mister Download Manager's `crates/crash/tests/e2e.rs`.
#![cfg(windows)]

use std::io::BufRead;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A console program started with this has no console window, whatever started the tests; the
/// programs it starts (crashy's monitor) share its windowless console.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// crashy's program name.
const CRASHY: &str = "crashy.exe";

/// examples/crashy, which `cargo test -p mcl-crash` builds with the tests, from `test`, this
/// test's program. Cargo copies it to the profile's folder (target/debug/examples), which holds
/// the test's program too: in deps/ up to Cargo 1.99, in build/mcl-crash/<hash>/out/ from Cargo
/// 1.100. With a build folder of its own (Cargo's `build-dir`) that copy is in the target folder
/// only; crashy's own program is then beside the test's, in build/mcl-crash/<another hash>/out/
/// (the newest, if there are several).
fn find_crashy(test: &Path) -> Option<PathBuf> {
    let copied = test
        .ancestors()
        .map(|dir| dir.join("examples").join(CRASHY))
        .find(|p| p.is_file());
    copied.or_else(|| {
        let built = test.parent()?.parent()?.parent()?;
        std::fs::read_dir(built)
            .ok()?
            .flatten()
            .map(|d| d.path().join("out").join(CRASHY))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max()
            .map(|(_, p)| p)
    })
}

fn crashy() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    find_crashy(&test).unwrap_or_else(|| {
        panic!(
            "examples/crashy is built with the tests (cargo test -p mcl-crash); none found from {}",
            test.display()
        )
    })
}

/// crashy is found where each Cargo puts it, whichever Cargo runs this.
#[test]
fn crashy_is_found_in_each_layout() {
    let root = tempfile::tempdir().unwrap();
    let file = |rel: &str| {
        let p = root.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"").unwrap();
        p
    };
    let crashy = |dir: &str| root.path().join(dir).join(CRASHY);
    // Cargo 1.99 and before.
    let test = file("old/debug/deps/e2e-1a2b");
    file(&format!("old/debug/examples/{CRASHY}"));
    assert_eq!(find_crashy(&test), Some(crashy("old/debug/examples")));
    // Cargo 1.100: the copy in examples/ first.
    let test = file("new/debug/build/mcl-crash/1a2b/out/e2e-1a2b");
    file(&format!("new/debug/build/mcl-crash/3c4d/out/{CRASHY}"));
    file(&format!("new/debug/examples/{CRASHY}"));
    assert_eq!(find_crashy(&test), Some(crashy("new/debug/examples")));
    // A build folder of its own: the newest beside the test.
    let test = file("build/debug/build/mcl-crash/1a2b/out/e2e-1a2b");
    let old = file(&format!("build/debug/build/mcl-crash/5e6f/out/{CRASHY}"));
    let earlier = std::time::SystemTime::now() - Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(earlier)
        .unwrap();
    file(&format!("build/debug/build/mcl-crash/3c4d/out/{CRASHY}"));
    assert_eq!(
        find_crashy(&test),
        Some(crashy("build/debug/build/mcl-crash/3c4d/out"))
    );
    // None at all: said, not a wrong path.
    assert_eq!(find_crashy(&file("none/debug/deps/e2e-1a2b")), None);
}

/// What one run of crashy left in its data folder.
struct Run {
    /// The report's text.
    text: String,
    /// The files of the crashes folder, by name.
    files: Vec<String>,
    /// The dump, when there is one.
    #[cfg(feature = "native-symbols")]
    dump: Option<Vec<u8>>,
}

/// How a run of crashy is started.
#[derive(Default)]
struct How<'a> {
    /// Its monitor listens this long after it starts.
    late: Option<Duration>,
    env: &'a [(&'a str, String)],
    /// Text for its log and its panic's message.
    said: Option<String>,
}

/// Run crashy in `mode` and wait (up to 90 s: reading the dump's symbols takes a while in a
/// debug build) for its report, then for crashy's monitor to be done (it leaves once the report
/// is made): what it left is read only then, nothing is left running and the data folder can go.
fn run(mode: &str, how: How) -> Run {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path();
    /// The program, ended and reaped however the test leaves (a failed assert too).
    struct Running(std::process::Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut cmd = Command::new(crashy());
    cmd.arg(mode).arg(data);
    if let Some(said) = &how.said {
        cmd.arg(said);
    }
    if let Some(late) = how.late {
        cmd.env("CRASHY_MONITOR_LATE_MS", late.as_millis().to_string());
    }
    cmd.envs(how.env.iter().map(|(k, v)| (k, v)));
    cmd.stdout(Stdio::piped()).creation_flags(CREATE_NO_WINDOW);
    let mut child = Running(
        cmd.spawn()
            .expect("examples/crashy is built with the tests"),
    );
    // Its first line names its monitor.
    let mut line = String::new();
    let out = child.0.stdout.take().expect("crashy's output");
    std::io::BufReader::new(out)
        .read_line(&mut line)
        .expect("crashy says its monitor");
    let monitor: u32 = line
        .trim()
        .strip_prefix("monitor ")
        .and_then(|pid| pid.parse().ok())
        .filter(|&pid| pid != 0)
        .unwrap_or_else(|| panic!("crashy's monitor didn't start: {line:?}"));
    let crashes = data.join("crashes");
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if report_in(&crashes).is_some() {
            let run = left_in(&crashes, || wait_until_gone(monitor));
            print_logs(data);
            return run;
        }
        if Instant::now() > deadline {
            print_logs(data);
            panic!("no report for {mode} in {}", crashes.display());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// crashy's log and its monitor's, for a test that fails (the test harness shows what a test
/// prints only then): their standard error isn't kept, and the data folder goes with the test.
fn print_logs(data: &Path) {
    // What can't be read is said, never a failure of its own: it would hide the test's.
    let logs = match std::fs::read_dir(data.join("logs")) {
        Ok(logs) => logs,
        Err(e) => return println!("== no logs: {e}"),
    };
    for log in logs.flatten() {
        let said = match std::fs::read(log.path()) {
            Ok(said) => String::from_utf8_lossy(&said).into_owned(),
            Err(e) => format!("can't be read: {e}"),
        };
        println!("== {}\n{said}", log.file_name().display());
    }
}

/// The report in the crashes folder, once there is one.
fn report_in(crashes: &Path) -> Option<PathBuf> {
    std::fs::read_dir(crashes)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "txt"))
}

/// What the monitor left in the crashes folder, read once `done` says it is done. Its report
/// appears before that: the monitor writes it whole as `<name>.txt.part`, links it as
/// `<name>.txt`, and only then removes the `.part`. Read at the report's first sight, the folder
/// sometimes still had both (#126).
fn left_in(crashes: &Path, done: impl FnOnce()) -> Run {
    done();
    let report = report_in(crashes).expect("the report stays");
    let mut files: Vec<String> = std::fs::read_dir(crashes)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    Run {
        #[cfg(feature = "native-symbols")]
        dump: std::fs::read(report.with_extension("dmp")).ok(),
        text: std::fs::read_to_string(report).unwrap(),
        files,
    }
}

/// The crashes folder is read after the monitor is done with it, not while the report's `.part`
/// is still beside it; a `.part` the monitor leaves behind is seen.
#[test]
fn the_crashes_folder_is_read_once_the_monitor_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let part = dir.path().join("a-crash.txt.part");
    std::fs::write(&part, "the report").unwrap();
    std::fs::hard_link(&part, dir.path().join("a-crash.txt")).unwrap();
    let left = left_in(dir.path(), || {});
    assert_eq!(left.files, ["a-crash.txt", "a-crash.txt.part"]);
    let left = left_in(dir.path(), || std::fs::remove_file(&part).unwrap());
    assert_eq!(left.files, ["a-crash.txt"]);
    assert_eq!(left.text, "the report");
}

/// Wait until process `pid` has ended (up to a minute), asking Windows' own `tasklist`.
fn wait_until_gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        // Its table, without the header: one line for the process while it runs (its name,
        // then its pid), an "INFO: …" line once it is gone.
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .expect("tasklist runs");
        assert!(out.status.success(), "tasklist failed: {out:?}");
        let pid_text = pid.to_string();
        let listed = String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|l| l.split_whitespace().any(|w| w == pid_text));
        if !listed {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "crashy's monitor {pid} is still running a minute after its report"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn report(mode: &str) -> String {
    run(mode, How::default()).text
}

/// The report names the functions from the program's own debug info where that is read: x86-64
/// and ARM64 (analyze.rs). A 32-bit program's report has their addresses until the release's
/// symbols are used; it is still written, with its signature.
const NAMED: bool = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"));

/// Whether this is Windows 7, where a report can say less (docs/windows-7.md): threads have no names
/// there, and the function that waits for a lock can be missing from the list. Any newer Windows has
/// to say both.
fn windows_7() -> bool {
    let out = Command::new("cmd.exe")
        .args(["/d", "/c", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    // "Microsoft Windows [Version 6.1.7601]", the word before the number in Windows' language.
    assert!(said.contains('[') && said.contains('.'), "{said:?}");
    said.contains(" 6.1.")
}

/// The signature `want` where functions are named, else one of the same kind.
fn signed(r: &str, want: &str) -> bool {
    if NAMED {
        r.contains(want)
    } else {
        // "Signature: freeze …": the kind, wherever the addresses lead.
        r.contains(want.split(" in ").next().unwrap_or(want))
    }
}

/// A report with a dump has its `.dmp` beside its `.txt`, of the same name, and nothing else.
fn dump_beside(run: &Run, kind: &str) {
    assert_eq!(run.files.len(), 2, "{:?}", run.files);
    let dmp = &run.files[0];
    assert!(dmp.ends_with(&format!("-{kind}.dmp")), "{:?}", run.files);
    assert_eq!(run.files[1], dmp.replace(".dmp", ".txt"));
    assert!(run.text.contains(&format!("Dump: {dmp}")), "{}", run.text);
}

#[test]
fn a_freeze_reports_the_frozen_function() {
    let r = run("freeze", How::default());
    dump_beside(&r, "freeze");
    let t = &r.text;
    assert!(t.contains("The window stopped responding"), "{t}");
    // Windows 7's report may name the function that called the frozen one instead.
    let there = "Signature: freeze in crashy::windows::crashy_frozen_here";
    let caller = "Signature: freeze in crashy::windows::main";
    assert!(
        signed(t, there) && (!NAMED || t.contains("crashy_frozen_here"))
            || windows_7() && signed(t, caller),
        "{t}"
    );
    assert!(
        t.contains("When it stopped answering, the window was at: crashy's frozen lock."),
        "{t}"
    );
    // The log's last lines, the app's own.
    assert!(t.contains("crashy freeze starting"), "{t}");
}

#[test]
fn a_panic_reports_its_message_and_function() {
    let r = run("panic", How::default());
    dump_beside(&r, "panic");
    let t = &r.text;
    assert!(t.contains("crashy: a test panic"), "{t}");
    assert!(
        signed(t, "Signature: panic in crashy::windows::crashy_panics_here"),
        "{t}"
    );
}

#[test]
fn a_native_crash_reports_where_it_crashed() {
    let r = run("crash", How::default());
    dump_beside(&r, "crash");
    let t = &r.text;
    assert!(t.contains("Description: Mister Cleaner crashed"), "{t}");
    assert!(t.contains("EXCEPTION_ACCESS_VIOLATION_WRITE"), "{t}");
    assert!(
        signed(
            t,
            "Signature: crash in crashy::windows::crashy_crashes_here"
        ),
        "{t}"
    );
}

/// A report whose program had no symbols where it ran, as every tester's, is read with the .pdb kept
/// from its build: the crash gets its function, file and line. Another build's .pdb is refused.
#[cfg(feature = "native-symbols")]
#[test]
fn a_report_is_named_with_the_kept_pdb() {
    let r = run("crash", How::default());
    let temp = tempfile::tempdir().unwrap();
    // The report again, from the dump alone: places only.
    let dump = temp.path().join("x-crash.dmp");
    std::fs::write(&dump, r.dump.expect("a dump")).unwrap();
    let a = mcl_crash::analyze::analyze_with(&dump, &[], false).unwrap();
    let input = mcl_crash::report::Input {
        kind: Some(mcl_crash::protocol::Kind::Crash),
        analysis: Some(&a),
        ..Default::default()
    };
    let bare = mcl_crash::report::text(&input, &mcl_crash::logs::Homes::of_this_account());
    assert!(!bare.contains("crashy_crashes_here"), "{bare}");
    let report = temp.path().join("report.txt");
    std::fs::write(&report, &bare).unwrap();

    let read = |pdb: &Path| {
        Command::new(env!("CARGO_BIN_EXE_mcl-symbolicate"))
            .arg(&report)
            .arg(pdb)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap()
    };
    let out = read(&crashy().with_extension("pdb"));
    let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "{out:?}");
    let source = include_str!("../examples/crashy.rs");
    let line = 1 + source
        .lines()
        .position(|l| l.contains("write_volatile"))
        .unwrap();
    let crashed = said.split_once("-- Thread that crashed").unwrap().1;
    let crashed = crashed.split_once("\n\n").unwrap().0;
    assert!(
        crashed.contains("crashy::windows::crashy_crashes_here"),
        "{crashed}"
    );
    assert!(
        crashed.contains(&format!("examples/crashy.rs:{line}\n")),
        "{crashed}"
    );
    // All else stays as it was.
    let tail = |t: &str| t.split_once("-- Modules --").unwrap().1.to_owned();
    assert_eq!(tail(&said), tail(&bare));

    // This test's own .pdb: of a program that isn't in the report.
    let other = std::env::current_exe().unwrap().with_extension("pdb");
    let out = read(&other);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not of a program in this report"));
    assert!(out.stdout.is_empty());
}

/// A crash on another thread than the main one is reported too.
#[test]
fn a_native_crash_on_a_thread_reports_where_it_crashed() {
    let t = report("thread-crash");
    assert!(t.contains("Description: Mister Cleaner crashed"), "{t}");
    let thread = if windows_7() {
        "-- Thread that crashed: "
    } else {
        "-- Thread that crashed: crasher ("
    };
    assert!(t.contains(thread), "{t}");
    assert!(
        signed(
            &t,
            "Signature: crash in crashy::windows::crashy_crashes_here"
        ),
        "{t}"
    );
}

/// The monitor starts, and the crash is reported, when the app's own standard error is no open
/// handle: Windows 7 can leave it so in a windowed program started from a command prompt.
#[test]
fn a_crash_is_reported_without_a_usable_error_stream() {
    let r = run(
        "crash",
        How {
            env: &[("CRASHY_NO_ERROR_STREAM", "1".into())],
            ..How::default()
        },
    );
    dump_beside(&r, "crash");
    let t = &r.text;
    assert!(t.contains("EXCEPTION_ACCESS_VIOLATION_WRITE"), "{t}");
}

/// An app that goes without its clean mark, with no crash caught (ended from outside, or the
/// system stopped it), leaves a report of its own: no dump, its log's last lines.
#[test]
fn an_exit_without_the_clean_mark_is_reported() {
    let r = run("exit", How::default());
    assert_eq!(r.files.len(), 1, "{:?}", r.files);
    assert!(r.files[0].ends_with("-exit.txt"), "{:?}", r.files);
    let t = &r.text;
    assert!(
        t.contains("Description: Mister Cleaner closed unexpectedly"),
        "{t}"
    );
    assert!(t.contains("Signature: exit in unknown"), "{t}");
    assert!(t.contains("crashy leaves without its clean mark"), "{t}");
}

/// A crash in the app's first moments, before its monitor listens, has no one to write its dump. It
/// still leaves a report: the monitor's own, with the log's last lines (#176). The monitor listens only
/// once crashy's process has ended, so no clock decides which comes first.
#[test]
fn a_crash_before_the_monitor_listens_is_reported() {
    let r = run(
        "early-crash",
        How {
            env: &[("CRASHY_MONITOR_AFTER_APP", "1".into())],
            ..Default::default()
        },
    );
    assert_eq!(r.files.len(), 1, "{:?}", r.files);
    assert!(r.files[0].ends_with("-exit.txt"), "{:?}", r.files);
    let t = &r.text;
    assert!(
        t.contains("Description: Mister Cleaner closed unexpectedly"),
        "{t}"
    );
    assert!(
        t.contains("crashy crashes before its monitor is there"),
        "{t}"
    );
}

/// Every account's folder is hidden in a report: this account's home as `~`, another account's
/// name as `<user>`. crashy runs as an account whose home is a folder of its own (every variable
/// the report reads homes from points there), and its panic quotes a path in that home and one
/// in another account's.
#[test]
fn a_report_hides_every_accounts_folder() {
    // crashy knows no other account than the test's: every variable it reads homes from is set.
    // Its accounts' folders are never written, so they don't exist: beside the system's temporary
    // folder (in the real account's AppData), they would sit inside the real home, which would
    // hide them first; on another disk, writing the dump and the report there could be slow.
    // Only its temporary folder and its data folder are real, in the system's.
    let temp = tempfile::tempdir().unwrap();
    let drive = temp
        .path()
        .components()
        .next()
        .unwrap()
        .as_os_str()
        .to_owned();
    let users = Path::new(&drive)
        .join(std::path::MAIN_SEPARATOR_STR)
        .join(format!("mcl-test-no-such-folder-{}", std::process::id()))
        .join("Users");
    assert!(!users.exists(), "{} exists", users.display());
    let home = users.join("Ann Lee");
    let text = |p: &Path| p.display().to_string();
    let env = [
        ("USERPROFILE", text(&home)),
        ("HOME", text(&home)),
        ("TEMP", text(temp.path())),
        ("TMP", text(temp.path())),
        ("LOCALAPPDATA", text(&home.join("AppData").join("Local"))),
        ("APPDATA", text(&home.join("AppData").join("Roaming"))),
        ("PUBLIC", text(&users.join("Public"))),
    ];
    let said = format!(
        "reading {} and {}",
        text(&home.join("data").join("note.txt")),
        text(&users.join("Bob").join("cookies.db"))
    );
    let r = run(
        "panic",
        How {
            env: &env,
            said: Some(said),
            ..Default::default()
        },
    );
    let t = &r.text;
    assert!(
        t.contains(r"crashy: a test panic reading ~\data\note.txt and "),
        "{t}"
    );
    assert!(t.contains(r"\Users\<user>\cookies.db"), "{t}");
    for name in ["Ann Lee", "Bob"] {
        assert!(!t.contains(name), "{name} in {t}");
    }
}

/// A monitor that listens only after the window thread's first try (half a second) is still
/// connected to, from beside the window, and the panic is reported.
#[test]
fn a_panic_is_reported_when_the_monitor_is_slow_to_start() {
    let r = run(
        "panic",
        How {
            late: Some(Duration::from_millis(1500)),
            ..Default::default()
        },
    );
    let t = &r.text;
    assert!(t.contains("crashy: a test panic"), "{t}");
    assert!(
        signed(t, "Signature: panic in crashy::windows::crashy_panics_here"),
        "{t}"
    );
}

/// A temporary folder with a long path (a long account name, a redirected profile) takes
/// nothing away: the app and its monitor meet on 127.0.0.1 and no path of theirs is in it. (A
/// Unix domain socket in it had a path too long to open, and the session went without crash
/// reports.)
#[test]
fn a_panic_is_reported_with_a_long_temporary_folder() {
    let temp = tempfile::tempdir().unwrap();
    let long = temp.path().join("t".repeat(120)).join("u".repeat(60));
    std::fs::create_dir_all(&long).unwrap();
    assert!(long.as_os_str().len() > 108, "{}", long.display());
    let text = long.display().to_string();
    let env = [("TEMP", text.clone()), ("TMP", text)];
    let r = run(
        "panic",
        How {
            env: &env,
            ..Default::default()
        },
    );
    dump_beside(&r, "panic");
    assert!(r.text.contains("crashy: a test panic"), "{}", r.text);
}
