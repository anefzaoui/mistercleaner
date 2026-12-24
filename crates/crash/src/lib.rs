//! Mister Cleaner's crash and freeze reports, built as Mister Download Manager builds them (and as
//! Firefox, Chrome's Crashpad and Sentry do): the app never writes its own dump. A second Mister
//! Cleaner process, the monitor (`--crash-monitor`), waits beside it; when the app crashes,
//! panics or its window stops answering, it asks, and the monitor writes a minidump of every
//! thread from outside. The monitor then reads the dump into a report (`report.rs`).
//!
//! - `client`: the app's side (start the monitor, messages, dump requests).
//! - `monitor`: the monitor's side (the dump server, its events, and its watch on the app: an
//!   app gone without closing normally leaves a report).
//! - `loopback`: the two over 127.0.0.1, each proving itself with a key only they hold.
//! - `protocol`: what the app tells its monitor.
//! - `analyze`: a dump made readable (stacks with function, file and line).
//! - `dumpfile`: a dump's file, never under its `.dmp` name before it is whole.
//! - `report`: the report's text, the problem's signature and a freeze's verdict.
//! - `tidy`: the reports kept, and which of them go.
//! - `symbols`: where a release's symbols are kept, and its symbols zip unpacked there.
//! - `logs`: the log Mister Cleaner keeps in release builds too, and its last lines.
//!
//! The app's side of it (the panic hook, the freeze watchdog, starting the monitor, the report
//! window) is the app's, and comes with its wiring (#5, #15).

pub mod analyze;
// The app, its monitor and their connection are Windows': the dump is written with Windows'
// calls (minidump-writer), of a crash crash-handler catches as Windows reports it. Reading dumps
// and reports (mcl-symbolicate) works anywhere.
#[cfg(windows)]
pub mod client;
pub mod dumpfile;
#[cfg(feature = "native-symbols")]
pub mod kept;
pub mod logs;
#[cfg(windows)]
pub mod loopback;
#[cfg(windows)]
pub mod monitor;
mod place;
pub mod protocol;
pub mod report;
pub mod symbols;
#[cfg(windows)]
pub mod tidy;

pub use crash_handler;

/// The argument that starts Mister Cleaner as the monitor: `--crash-monitor --data <dir>
/// --parent <pid>`. (The key and the port go over the monitor's standard input and output, never
/// its command line.)
pub const MONITOR_ARG: &str = "--crash-monitor";

/// The monitor's arguments, when this process was started as one.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorArgs {
    pub data: std::path::PathBuf,
    pub parent: u32,
}

impl MonitorArgs {
    pub fn parse(args: &[String]) -> Option<MonitorArgs> {
        args.iter().position(|a| a == MONITOR_ARG)?;
        let value = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        Some(MonitorArgs {
            data: value("--data")?.into(),
            parent: value("--parent")?.parse().ok()?,
        })
    }
}

/// A process for the dump tests to dump: the test program itself, started on its idle test
/// (`tests::idle_child`), with no window and no console. A dump of the tests' own process
/// instead stops every other thread while it is written, and a test thread that held the heap's
/// lock then deadlocks the whole run.
#[cfg(all(test, windows))]
pub(crate) mod test_child {
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::io::{AsHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    /// The child, ended when dropped.
    pub(crate) struct Idle(Child);

    /// What the child writes once it runs.
    const READY: &str = "idle child runs";

    impl Idle {
        /// The child, once it says it runs. Before that it stands for no app: Windows makes a
        /// process first and sets it up later, on the process's own thread, and until its list of
        /// modules is there no dump of it can be written, however often it is tried (on a busy
        /// computer that lasted longer than ten tries, #100). An app that asks for its dump runs.
        pub(crate) fn start() -> Idle {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tests::idle_child", "--ignored", "-q"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .expect("the idle child");
            // Held from here on: a child that never says it runs is ended too.
            let mut idle = Idle(child);
            let mut out = BufReader::new(idle.0.stdout.take().expect("piped"));
            let (told, ready) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut line = String::new();
                while line.trim_end() != READY {
                    line.clear();
                    if !matches!(out.read_line(&mut line), Ok(n) if n > 0) {
                        return;
                    }
                }
                let _ = told.send(out);
            });
            let out = ready
                .recv_timeout(Duration::from_secs(60))
                .expect("the idle child never said it runs");
            // Its output stays open, so that it can still write to it.
            idle.0.stdout = Some(out.into_inner());
            idle
        }

        pub(crate) fn id(&self) -> u32 {
            self.0.id()
        }

        /// Its process, held as the monitor holds the app's.
        pub(crate) fn held(&self) -> Option<OwnedHandle> {
            self.0.as_handle().try_clone_to_owned().ok()
        }
    }

    impl Drop for Idle {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// The child's side: say it runs, then wait until its standard input closes, a minute at most.
    pub(crate) fn idle() {
        // Straight to the output: the test harness keeps what `println!` writes.
        let mut out = std::io::stdout();
        let _ = out.write_all(format!("{READY}\n").as_bytes());
        let _ = out.flush();
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 16];
            let mut input = std::io::stdin();
            while matches!(std::io::Read::read(&mut input, &mut buf), Ok(n) if n > 0) {}
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(Duration::from_secs(60));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dump tests' child process (`test_child`); never run on its own.
    #[cfg(windows)]
    #[test]
    #[ignore = "the dump tests start it as a process of their own"]
    fn idle_child() {
        test_child::idle();
    }

    #[test]
    fn monitor_arguments_round_trip() {
        let args: Vec<String> = ["--crash-monitor", "--data", r"D:\d", "--parent", "42"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            MonitorArgs::parse(&args),
            Some(MonitorArgs {
                data: r"D:\d".into(),
                parent: 42
            })
        );
        assert_eq!(MonitorArgs::parse(&["--data".into(), "x".into()]), None);
        // A parent that isn't a number is no monitor's.
        let mut bad = args.clone();
        bad[4] = "me".into();
        assert_eq!(MonitorArgs::parse(&bad), None);
    }
}
