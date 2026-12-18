//! The log as the app will start it: [`logs::init`], lines written by tracing's own formatter,
//! the default filter and `MCL_LOG`, and the home folder hidden. A process starts one log, so
//! each case runs this test program again as a child process of its own, with its own data
//! folder, home folder and environment.

use mcl_crash::logs;
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Set in a child process: the data folder its `child` test logs into.
const CHILD: &str = "MCL_TEST_LOG_CHILD";

/// The child's part (it does nothing in a normal run, where `CHILD` isn't set).
#[test]
fn child() {
    let Some(data) = std::env::var_os(CHILD) else {
        return;
    };
    assert!(logs::init(Path::new(&data), logs::APP));
    let home =
        std::path::PathBuf::from(std::env::var_os("USERPROFILE").expect("the parent set it"));
    let item = home.join("AppData").join("cookies.sqlite");
    tracing::info!(target: "mcl_app", "found {}", item.display());
    tracing::info!(target: "mcl_app", path = ?item, "and as a field");
    tracing::debug!(target: "mcl_app", "a debug line");
    tracing::info!(target: "eframe", "an info line from egui");
    tracing::warn!(target: "eframe", "a warning from egui");
    assert!(logs::flush(Duration::from_secs(5)));
    let recent = logs::recent();
    assert!(recent.iter().any(|l| l.contains("found ~")), "{recent:?}");
}

/// Run the child with `MCL_LOG` set to `filter` (or unset), and the log it wrote.
fn run_child(filter: Option<&str>) -> (String, String) {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let home = tmp.path().join("Ann Example");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "child", "--test-threads=1", "--nocapture"])
        .env(CHILD, &data)
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .env_remove(logs::FILTER_VAR);
    // A console program: no console window of its own.
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    if let Some(f) = filter {
        cmd.env(logs::FILTER_VAR, f);
    }
    let out = cmd.output().unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("test child ... ok"), "the child ran: {said}");
    let log = fs::read_to_string(data.join("logs").join("mcl.log")).unwrap();
    (log, home.display().to_string())
}

#[test]
fn the_default_filter_and_the_home_folder() {
    let (log, home) = run_child(None);
    // The home folder appears in no form: as written, nor as `Debug` writes it.
    assert!(!log.contains(&home), "{log}");
    assert!(
        !log.contains(&format!("{home:?}").trim_matches('"').to_owned()),
        "{log}"
    );
    let sep = std::path::MAIN_SEPARATOR;
    assert!(
        log.contains(&format!("found ~{sep}AppData{sep}cookies.sqlite")),
        "{log}"
    );
    let field = format!(
        "{:?}",
        Path::new("~").join("AppData").join("cookies.sqlite")
    );
    assert!(log.contains(&format!("path={field}")), "{log}");
    // MCL's own lines at info, everything else at warn, nothing at debug.
    assert!(log.contains("a warning from egui"), "{log}");
    assert!(!log.contains("an info line from egui"), "{log}");
    assert!(!log.contains("a debug line"), "{log}");
    // Plain text, with level, thread and target.
    assert!(!log.contains('\u{1b}'), "no colour codes: {log}");
    let line = log.lines().find(|l| l.contains("found ~")).unwrap();
    assert!(line.contains(" INFO child mcl_app: found ~"), "{line}");
    assert_eq!(log.lines().count(), 3, "{log}");
}

#[test]
fn mcl_log_overrides_the_filter() {
    let (log, _) = run_child(Some("debug"));
    assert!(log.contains("a debug line"), "{log}");
    assert!(log.contains("an info line from egui"), "{log}");
    // One that doesn't parse leaves the default.
    let (log, _) = run_child(Some("mcl_app=loud"));
    assert!(!log.contains("a debug line"), "{log}");
    assert!(log.contains("found ~"), "{log}");
}
