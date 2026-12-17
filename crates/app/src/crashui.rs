//! The crash report window. On the start after a crash, a freeze or an exit nothing explained,
//! the app offers the report the monitor saved (crash.rs): what happened, the report itself to
//! read, select and copy, and Report on GitHub, which opens a new issue filled in with it in the
//! browser. Nothing is ever sent by itself: the person reads it, and sends it or not.
//!
//! Each report is offered once (`offered.txt` in the crashes folder lists those already shown);
//! the others stay in the folder, which the window opens.

use std::path::{Path, PathBuf};

/// The list of reports already offered, in the crashes folder.
const OFFERED: &str = "offered.txt";

/// A report bigger than this is read cut (no report of ours comes near it).
const MAX_TEXT: u64 = 1024 * 1024;

/// A saved report, and what its first lines say.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// The `.txt` (its folder holds the `.dmp` of the same name, when there is one).
    pub path: PathBuf,
    pub text: String,
    /// "Mister Cleaner crashed", "The window stopped responding"...
    pub description: String,
    /// The problem's stable name ("crash in mcl_app::...").
    pub signature: String,
    /// When it happened (RFC 3339, UTC).
    pub time: String,
    /// "0.1.0 (commit)", from the report's system details.
    pub version: String,
    /// "Windows 11 Pro 64-bit (24H2, build 26100) (x86_64)".
    pub system: String,
}

impl Report {
    /// A report's text read for its fields (report.rs writes them as `Name: value` lines).
    pub fn parse(path: PathBuf, text: String) -> Report {
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_owned())
                .unwrap_or_default()
        };
        Report {
            description: field("Description:"),
            signature: field("Signature:"),
            time: field("Time:"),
            version: field("Mister Cleaner:"),
            system: field("System:"),
            path,
            text,
        }
    }

    /// The report's file name (`2026-12-17_10-00-00-crash.txt`).
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// When, as people read it: "2026-12-17 10:00 UTC".
    pub fn when(&self) -> String {
        let t = self.time.trim_end_matches('Z');
        match t.split_once('T') {
            Some((day, clock)) => format!("{day} {} UTC", clock.get(..5).unwrap_or(clock)),
            None => self.time.clone(),
        }
    }
}

/// The reports in `crashes`: the monitor's `.txt` files, newest first by name (they are named
/// by when they happened).
fn reports_in(crashes: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(crashes) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .filter(|n| n.ends_with(".txt") && n != OFFERED)
        // A report's name starts with its date; anything else is no report of the monitor's.
        .filter(|n| n.as_bytes().first().is_some_and(u8::is_ascii_digit))
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    names
}

/// The names already offered.
fn offered(crashes: &Path) -> Vec<String> {
    std::fs::read_to_string(crashes.join(OFFERED))
        .map(|s| s.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Read a report, cut at [`MAX_TEXT`].
fn read(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_TEXT)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The newest report not offered yet, and how many more wait besides it; every report there
/// is marked offered now, so each is offered once (the list keeps only reports still there).
pub fn take_offer(crashes: &Path) -> Option<(Report, usize)> {
    let all = reports_in(crashes);
    let seen = offered(crashes);
    let new: Vec<&String> = all.iter().filter(|n| !seen.contains(n)).collect();
    let first = new.first()?;
    let path = crashes.join(first.as_str());
    let text = read(&path)?;
    let list = all.join("\r\n");
    if let Err(e) = mcl_ipc::private_write(&crashes.join(OFFERED), list.as_bytes()) {
        tracing::warn!("crash report: the list of reports shown can't be written ({e})");
    }
    tracing::info!("crash report offered: {first}");
    Some((Report::parse(path, text), new.len() - 1))
}
