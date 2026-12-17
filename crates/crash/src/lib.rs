//! Mister Cleaner's crash and freeze reports, built as Mister Download Manager builds them (and as
//! Firefox, Chrome's Crashpad and Sentry do): the app never writes its own dump. A second Mister
//! Cleaner process, the monitor (`--crash-monitor`), waits beside it; when the app crashes,
//! panics or its window stops answering, it asks, and the monitor writes a minidump of every
//! thread from outside. The monitor then reads the dump into a report (`report.rs`).
//!
//! - `client`: the app's side (start the monitor, messages, dump requests).
//! - `monitor`: the monitor's side (the dump server, its events, and its watch on the app: an
//!   app gone without closing normally leaves a report).
//! - `loopback`: the two over 127.0.0.1 where Windows has no Unix domain sockets (Windows 7).
//! - `protocol`: what the app tells its monitor.
//! - `analyze`: a dump made readable (stacks with function, file and line).
//! - `report`: the report's text, the problem's signature and a freeze's verdict.
//! - `symbols`: where a release's symbols are kept, and its symbols zip unpacked there.
//! - `logs`: the log Mister Cleaner keeps in release builds too, and its last lines.
//!
//! The app's side of it (the panic hook, the freeze watchdog, starting the monitor, the report
//! window) is the app's, and comes with its wiring (#5, #15).

pub mod analyze;
pub mod client;
pub mod logs;
#[cfg(windows)]
pub mod loopback;
pub mod monitor;
pub mod protocol;
pub mod report;
pub mod symbols;

pub use crash_handler;

/// The argument that starts Mister Cleaner as the monitor: `--crash-monitor <socket> --data <dir>
/// --parent <pid>`.
pub const MONITOR_ARG: &str = "--crash-monitor";

/// The monitor's arguments, when this process was started as one.
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorArgs {
    pub socket: std::path::PathBuf,
    pub data: std::path::PathBuf,
    pub parent: u32,
}

impl MonitorArgs {
    pub fn parse(args: &[String]) -> Option<MonitorArgs> {
        let at = args.iter().position(|a| a == MONITOR_ARG)?;
        let value = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        Some(MonitorArgs {
            socket: args.get(at + 1)?.into(),
            data: value("--data")?.into(),
            parent: value("--parent")?.parse().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_arguments_round_trip() {
        let args: Vec<String> = [
            "--crash-monitor",
            r"C:\Temp\s.sock",
            "--data",
            r"D:\d",
            "--parent",
            "42",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            MonitorArgs::parse(&args),
            Some(MonitorArgs {
                socket: r"C:\Temp\s.sock".into(),
                data: r"D:\d".into(),
                parent: 42
            })
        );
        assert_eq!(MonitorArgs::parse(&["--data".into(), "x".into()]), None);
        // A parent that isn't a number is no monitor's.
        let mut bad = args.clone();
        bad[5] = "me".into();
        assert_eq!(MonitorArgs::parse(&bad), None);
    }
}
