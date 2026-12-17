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

/// Where reports go: a new issue on the project's bug form (`.github/ISSUE_TEMPLATE/bug.yml`).
pub const REPO: &str = "anefzaoui/mistercleaner";

/// GitHub turns away very long addresses: the form's address is kept under this, the report cut
/// at a line to fit (the whole one is the `.txt` to attach).
pub const URL_BUDGET: usize = 7000;

/// `s` for a URL's query: every byte but the unreserved ones (RFC 3986) as `%XX`.
fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A new issue on the bug form, filled from `report`: its title, version and system, what
/// happened (the description, the signature, the file), and as much of the report as fits in
/// [`URL_BUDGET`] as the log, cut at a line. True when it was cut: the person attaches the file.
pub fn new_issue_url(report: &Report) -> (String, bool) {
    let file = report.file_name();
    let or = |v: &str, other: String| if v.is_empty() { other } else { v.to_owned() };
    let version = or(&report.version, mcl_version::Version::current().display());
    let system = or(&report.system, "Windows".to_owned());
    let what = |cut: bool| {
        let mut w = format!(
            "{}.\n\nSignature: {}\nReport: {file}\n",
            or(&report.description, "Mister Cleaner crashed".to_owned()),
            report.signature
        );
        if cut {
            w.push_str(&format!(
                "\nThe report below is cut to fit in the link: the whole of {file} is attached.\n"
            ));
        }
        w
    };
    let head = |cut: bool| {
        format!(
            "https://github.com/{REPO}/issues/new?template=bug.yml&title={}&version={}&system={}&what={}&expected={}&log=",
            enc(&format!("Crash report: {}", report.signature)),
            enc(&version),
            enc(&system),
            enc(&what(cut)),
            enc("Mister Cleaner keeps working."),
        )
    };
    let fenced = |body: &str| format!("```\n{body}\n```\n");
    let whole = head(false) + &enc(&fenced(report.text.trim_end()));
    if whole.len() <= URL_BUDGET {
        return (whole, false);
    }
    let head = head(true);
    let room = URL_BUDGET.saturating_sub(head.len() + enc(&fenced("")).len());
    let mut kept = String::new();
    let mut used = 0;
    for line in report.text.lines() {
        let l = enc(&format!("{line}\n"));
        if used + l.len() > room {
            break;
        }
        used += l.len();
        kept.push_str(line);
        kept.push('\n');
    }
    (head + &enc(&fenced(kept.trim_end())), true)
}

/// The report window's state.
#[derive(Debug)]
pub struct Offer {
    pub report: Report,
    /// Other reports not offered before, left in the folder.
    pub more: usize,
    /// The issue's address, and whether the report had to be cut for it.
    url: String,
    pub cut: bool,
    /// The report was copied (the button says so).
    pub copied: bool,
    /// Report on GitHub was clicked (the window then says to attach the file when it was cut).
    pub reported: bool,
}

/// What the person does in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Report,
    Copy,
    OpenFolder,
    Close,
}

/// What the app does for it (`App` runs it: the browser, the clipboard, Explorer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Open the new issue in the browser.
    OpenUrl(String),
    /// Put the report on the clipboard.
    Copy(String),
    /// Open the crashes folder.
    OpenFolder(PathBuf),
    /// Close the window.
    Close,
}

impl Offer {
    pub fn new(report: Report, more: usize) -> Offer {
        let (url, cut) = new_issue_url(&report);
        Offer {
            report,
            more,
            url,
            cut,
            copied: false,
            reported: false,
        }
    }

    /// The folder the report is in.
    pub fn folder(&self) -> PathBuf {
        self.report
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    pub fn act(&mut self, a: Action) -> Effect {
        match a {
            Action::Report => {
                self.reported = true;
                Effect::OpenUrl(self.url.clone())
            }
            Action::Copy => {
                self.copied = true;
                Effect::Copy(self.report.text.clone())
            }
            Action::OpenFolder => Effect::OpenFolder(self.folder()),
            Action::Close => Effect::Close,
        }
    }
}
