//! The crash report window. On the start after a crash, a freeze or an exit nothing explained,
//! the app offers the report the monitor saved (crash.rs): what happened, the report itself to
//! read, select and copy, and Report on GitHub, which opens a new issue filled in with it in the
//! browser. Nothing is ever sent by itself: the person reads it, and sends it or not.
//!
//! Each report is offered once (`offered.txt` in the crashes folder lists those already shown);
//! the others stay in the folder, which the window opens. Those shown at an earlier start are removed
//! once they are old or many ([`at_start`], #271).

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

/// The list of reports already offered, in the crashes folder.
const OFFERED: &str = "offered.txt";

/// A report bigger than this is read cut (no report of ours comes near it).
const MAX_TEXT: u64 = 1024 * 1024;

/// The list of reports offered is read this far at most (a few hundred names).
const MAX_OFFERED: u64 = 64 * 1024;

/// A field read from a report (its description, signature, version, system, time) is kept to
/// this many bytes, cut at a character: the window draws it on one line and the issue's address
/// carries it, which a file of any length mustn't break.
const MAX_FIELD: usize = 160;

/// `s` cut to at most `max` bytes, at a character.
fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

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
    /// "0.1.0 (commit), 64-bit program (x86_64)", from the report's system details.
    pub version: String,
    /// "Windows 11 Pro 64-bit (24H2, build 26100)".
    pub system: String,
}

impl Report {
    /// A report's text read for its fields (report.rs writes them as `Name: value` lines).
    pub fn parse(path: PathBuf, text: String) -> Report {
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| clip(v.trim(), MAX_FIELD).to_owned())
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

    /// The report's file name (`2026-12-17_10-00-00-crash.txt`), kept to [`MAX_FIELD`] bytes.
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| clip(&n.to_string_lossy(), MAX_FIELD).to_owned())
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

/// The names already offered (the list read to [`MAX_OFFERED`]).
pub(crate) fn offered(crashes: &Path) -> Vec<String> {
    read(&crashes.join(OFFERED), MAX_OFFERED)
        .map(|s| s.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Read a file as text, cut at `max` bytes.
fn read(path: &Path, max: u64) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(max)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whether a report waits that wasn't offered yet, for a copy that can't mark it as offered.
pub fn waits(crashes: &Path) -> bool {
    let seen = offered(crashes);
    reports_in(crashes).iter().any(|n| !seen.contains(n))
}

/// The newest report not offered yet that can be read, and how many more wait besides it. That one
/// alone is marked offered now, so each is shown once, and only what was shown may ever be removed;
/// the next starts offer the others. (The list keeps only reports still there.)
pub fn take_offer(crashes: &Path) -> Option<(Report, usize)> {
    let all = reports_in(crashes);
    let seen = offered(crashes);
    let new: Vec<&String> = all.iter().filter(|n| !seen.contains(n)).collect();
    let (first, path, text) = new.iter().find_map(|name| {
        let path = crashes.join(name.as_str());
        let text = read(&path, MAX_TEXT)?;
        Some((*name, path, text))
    })?;
    let list: Vec<&str> = all
        .iter()
        .filter(|n| *n == first || seen.contains(n))
        .map(String::as_str)
        .collect();
    let list = list.join("\r\n");
    if let Err(e) = mcl_ipc::private_write(&crashes.join(OFFERED), list.as_bytes()) {
        tracing::warn!("crash report: the list of reports shown can't be written ({e})");
    }
    tracing::info!("crash report offered: {first}");
    Some((Report::parse(path, text), new.len() - 1))
}

/// What a start does with the reports in `crashes`: [`take_offer`], and those over mcl-crash's limits
/// go, on a thread of its own (given back for the tests). Only one that an earlier start offered goes,
/// so what this start shows stays while it runs.
pub fn at_start(crashes: PathBuf) -> (Option<(Report, usize)>, Option<JoinHandle<()>>) {
    let seen = offered(&crashes);
    let offer = take_offer(&crashes);
    let tidy = move || match mcl_crash::tidy::tidy(&crashes, &seen, crate::win32::DUMP_FILE) {
        Ok(gone) if gone.reports > 0 => {
            tracing::info!("crash reports: {} old ones removed", gone.reports);
        }
        Ok(_) => {}
        Err(e) => tracing::warn!("crash reports: old ones weren't looked for: {e}"),
    };
    let started = std::thread::Builder::new()
        .name("crash reports tidy".into())
        .spawn(tidy)
        .inspect_err(|e| tracing::warn!("crash reports: no thread to remove old ones ({e})"));
    (offer, started.ok())
}

/// How long a report stays, as the window says it, in two lines.
fn how_long() -> [String; 2] {
    use mcl_crash::tidy::{DAYS, MOST, ROOM};
    [
        format!(
            "Mister Cleaner removes this report when it is {DAYS} days old, or when {MOST} newer ones"
        ),
        format!(
            "or {} of them are kept. Options > Privacy deletes it sooner.",
            crate::pages::custom::size_text(ROOM)
        ),
    ]
}

/// Where reports go: a new issue on the project's bug form (`.github/ISSUE_TEMPLATE/bug.yml`).
pub const REPO: &str = "anefzaoui/mistercleaner";

/// The form's address is kept under this, the report cut at a line to fit (the whole one is the
/// `.txt` to attach). The desktop's shell opens it (win32.rs, `open_as_desktop`), and Windows'
/// shell and URL functions are documented for addresses of up to 2083 characters
/// (`INTERNET_MAX_URL_LENGTH`, Windows 7 too); GitHub takes longer ones, but a longer address
/// may not reach the browser whole.
pub const URL_BUDGET: usize = 2000;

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
/// Each field goes in to [`URL_FIELD`] bytes; if they are so long (or so far from plain ASCII)
/// that no room is left for the log, they go in shorter still, so the address always fits.
pub fn new_issue_url(report: &Report) -> (String, bool) {
    issue_url(report, URL_FIELD)
        .or_else(|| issue_url(report, URL_FIELD_SHORT))
        .unwrap_or_else(|| {
            let bare = format!("https://github.com/{REPO}/issues/new?template=bug.yml");
            (bare, true)
        })
}

/// A field's most bytes in the issue's address, and the fallback when even that leaves no room.
const URL_FIELD: usize = 100;
const URL_FIELD_SHORT: usize = 24;

/// [`new_issue_url`] with each field cut to `cap` bytes; None when they leave the log no room.
fn issue_url(report: &Report, cap: usize) -> Option<(String, bool)> {
    let file = report.file_name();
    let file = clip(&file, cap);
    let or = |v: &str, other: String| {
        let v = clip(v, cap);
        if v.is_empty() { other } else { v.to_owned() }
    };
    let version = or(&report.version, mcl_version::Version::current().display());
    let system = or(&report.system, "Windows".to_owned());
    let description = or(&report.description, "Mister Cleaner crashed".to_owned());
    let signature = clip(&report.signature, cap);
    let what = |cut: bool| {
        let mut w = format!("{description}.\n\nSignature: {signature}\nReport: {file}\n");
        if cut {
            w.push_str(
                "\nThe report below is cut to fit in the link: the whole one is attached, or pasted at the end.\n",
            );
        }
        w
    };
    let head = |cut: bool| {
        format!(
            "https://github.com/{REPO}/issues/new?template=bug.yml&title={}&version={}&system={}&what={}&expected={}&log=",
            enc(&format!("Crash report: {signature}")),
            enc(&version),
            enc(&system),
            enc(&what(cut)),
            enc("Mister Cleaner keeps working."),
        )
    };
    let fenced = |body: &str| format!("```\n{body}\n```\n");
    let whole = head(false) + &enc(&fenced(report.text.trim_end()));
    if whole.len() <= URL_BUDGET {
        return Some((whole, false));
    }
    let head = head(true);
    // Room for a few lines at least, or the fields are too long.
    let room = URL_BUDGET.checked_sub(head.len() + enc(&fenced("")).len())?;
    if room < URL_BUDGET / 4 {
        return None;
    }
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
    Some((head + &enc(&fenced(kept.trim_end())), true))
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
    /// The browser or the folder is being opened (by the desktop's shell, on a thread of the
    /// app's): what, and the answer to come (true: opened).
    opening: Option<(Opened, std::sync::mpsc::Receiver<bool>)>,
    /// What couldn't be opened from here: the window says so, and for the link Report on
    /// GitHub becomes Copy link.
    pub unopened: Option<Opened>,
    /// The issue's address was copied (Copy link).
    pub link_copied: bool,
    /// The report is where only administrators can open it (a copy started as one): the desktop
    /// can't open the folder, nor the browser attach the file. The window says where it is.
    pub closed: bool,
    /// The folder's path was copied (Copy path).
    pub path_copied: bool,
}

/// What the window asks the desktop to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    /// The new issue, in the browser.
    Link,
    /// The crashes folder.
    Folder,
}

/// What the person does in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Report,
    Copy,
    OpenFolder,
    CopyPath,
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
            opening: None,
            unopened: None,
            link_copied: false,
            closed: mcl_ipc::in_elevated_place(),
            path_copied: false,
        }
    }

    /// The desktop is opening `what`; `answer` brings whether it did.
    pub fn opening(&mut self, what: Opened, answer: std::sync::mpsc::Receiver<bool>) {
        self.opening = Some((what, answer));
    }

    /// Look for the desktop's answer (each frame): what it couldn't open is said in the window.
    /// No answer at all (the thread ended without one) is a failure too.
    pub fn poll(&mut self) {
        let Some((what, answer)) = &self.opening else {
            return;
        };
        let opened = match answer.try_recv() {
            Ok(opened) => opened,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        };
        if opened {
            if self.unopened == Some(*what) {
                self.unopened = None;
            }
        } else {
            self.unopened = Some(*what);
        }
        self.opening = None;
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
            // The browser couldn't be opened from here: the link is copied instead, to paste.
            Action::Report if self.unopened == Some(Opened::Link) => {
                self.link_copied = true;
                Effect::Copy(self.url.clone())
            }
            Action::Report => {
                self.reported = true;
                Effect::OpenUrl(self.url.clone())
            }
            Action::Copy => {
                self.copied = true;
                Effect::Copy(self.report.text.clone())
            }
            Action::OpenFolder => Effect::OpenFolder(self.folder()),
            Action::CopyPath => {
                self.path_copied = true;
                Effect::Copy(self.folder().display().to_string())
            }
            Action::Close => Effect::Close,
        }
    }
}

/// The made-up report `MCL_CRASH_TEST=report` shows (crash.rs): the window as a real report
/// fills it, with nothing crashed. Its file is in `crashes` by name only; nothing is written.
/// `closed` (`report-admin`): as in a copy started as administrator, with a folder as long as a real
/// one.
pub fn example(crashes: &Path, closed: bool) -> Offer {
    let crashes = match closed {
        true => Path::new(EXAMPLE_CLOSED),
        false => crashes,
    };
    let text = EXAMPLE.replace("{version}", &mcl_version::Version::current().display());
    let report = Report::parse(crashes.join("example-panic.txt"), text);
    Offer {
        closed: closed || mcl_ipc::in_elevated_place(),
        ..Offer::new(report, 2)
    }
}

const EXAMPLE_CLOSED: &str = "C:\\ProgramData\\Mister Cleaner-0123456789abcdef\\\
    S-1-5-21-1111111111-2222222222-3333333333-1001\\crashes";

/// [`example`]'s text, in the monitor's own form (report.rs).
const EXAMPLE: &str = "---- Mister Cleaner crash report ----
// This one is on us.

Time: 2026-12-17T09:41:07Z
Description: Mister Cleaner hit an internal error and closed
Signature: panic in mcl_app::crash::test_tick
Dump: example-panic.dmp
Drawing with: OpenGL (glow)

crash test: a panic on purpose (an example report: nothing crashed)
  at crates\\app\\src\\crash.rs:412:23
  thread: main

-- Thread that crashed: main (7716) --
  0: mcl_app::crash::test_tick
       at crates/app/src/crash.rs:412
  1: mcl_app::instance::Shell::logic
       at crates/app/src/instance.rs:333
  2: eframe::native::epi_integration::EpiIntegration::update
       at git/checkouts/egui/crates/eframe/src/native/epi_integration.rs:291
  3: eframe::native::glow_integration::GlowWinitRunning::run_ui_and_paint
       at git/checkouts/egui/crates/eframe/src/native/glow_integration.rs:548
  4: winit::platform_impl::windows::event_loop::thread_event_target_callback
       at git/checkouts/winit/src/platform_impl/windows/event_loop.rs:2240
  5: user32.dll + 0x10f61
  6: user32.dll + 0x10a5b
  7: mcl_app::app
       at crates/app/src/lib.rs:230
  8: mistercleaner::main
       at crates/app/src/main.rs:7

-- What Mister Cleaner was doing (its log) --
2026-12-17T09:41:04.112Z  INFO main mcl_app::startup: Mister Cleaner {version} (64-bit) starting on Windows 11 Pro 64-bit (24H2, build 26100), elevated, process 7716
2026-12-17T09:41:04.120Z  INFO main mcl_app::startup: data folder (this copy's): ~\\AppData\\Roaming\\MisterCleaner
2026-12-17T09:41:04.391Z  INFO main mcl_app::crash: crash reports on: monitor 8120
2026-12-17T09:41:07.402Z  WARN main mcl_app::crash: crash test: Panic, on purpose
2026-12-17T09:41:07.405Z ERROR main mcl_app::crash: panic: crash test: a panic on purpose at crates\\app\\src\\crash.rs:412:23 (main)

-- System details --
Mister Cleaner: {version} (not recorded), 64-bit program (x86_64)
Installed with: Built from source (debug)
System: Windows 11 Pro 64-bit (24H2, build 26100)
Language: English
Theme: light
Program: ~\\MisterCleaner\\mistercleaner.exe
Running for: 3 s
Section open: health
Running: none
Items found: 0
Windows open: main
Display scale: 1

-- Thread crash monitor connector (8124) --
  0: ntdll.dll + 0xa0d94
  1: KERNELBASE.dll + 0x6a8b5

-- Modules --
0x7ff6a1c40000  mistercleaner.exe                {version}            0A1B2C3D4E5F60718293A4B5C6D7E8F91
0x7ffd3e2f0000  ntdll.dll                        10.0.26100.2454  3C9C1C1E4E0C1F4A9C5B8E2A1D7F6E5B1
";

// ---- The window, drawn over the main one in Mister Cleaner's own colours and fonts. ----

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;

/// The window's size, centred over the main window.
const SIZE: (f32, f32) = (680.0, 520.0);
/// Margins and the title band's height.
const PAD: f32 = 16.0;
const TITLE_H: f32 = 40.0;
/// The buttons' size and the gap between them.
const BUTTON: (f32, f32) = (132.0, 30.0);
const GAP: f32 = 8.0;
/// The title's font.
const HEADING: Style = Style {
    face: "Tahoma",
    px: 14,
    bold: true,
    underline: false,
};

/// Draw the report window over `full` (the main window's client area), the main window dimmed
/// and out of reach behind it. What the person asked for, if anything, comes back for the app to
/// do.
pub fn show(ui: &mut Ui, full: Rect, offer: &mut Offer) -> Option<Effect> {
    let id = egui::Id::unique("crash-report");
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(full.min)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(full);
            // The main window, dimmed, takes no clicks while the report is open.
            ui.allocate_rect(full, Sense::click_and_drag());
            ui.painter()
                .rect_filled(full, 0.0, Color32::from_black_alpha(120));
            let size = vec2(SIZE.0, SIZE.1);
            let ppp = ui.ctx().pixels_per_point();
            let c = full.center() - size / 2.0;
            let o = pos2((c.x * ppp).round() / ppp, (c.y * ppp).round() / ppp);
            body(ui, Rect::from_min_size(o, size), offer)
        })
        .inner
}

/// The window itself at `r`: the title band, what happened and what the person can do, the
/// report, the notes, the buttons.
fn body(ui: &mut Ui, r: Rect, offer: &mut Offer) -> Option<Effect> {
    let t = theme::get();
    let bg = t.content_bg;
    let at = |x: f32, y: f32| r.min + vec2(x, y);
    crate::widgets::fill_px(ui, r, t.border);
    crate::widgets::fill_px(ui, r.shrink(1.0), bg);
    // The title band: what happened, and when.
    let band = Rect::from_min_size(r.min, vec2(r.width(), TITLE_H));
    crate::widgets::fill_px(ui, band, t.header_bg);
    let title = if offer.report.description.is_empty() {
        "Mister Cleaner closed unexpectedly"
    } else {
        offer.report.description.as_str()
    };
    text::draw(
        ui,
        at(PAD, 12.0),
        title,
        HEADING,
        t.header_title,
        t.header_bg,
    );
    text::draw_right(
        ui,
        r.max.x - PAD,
        r.min.y + 14.0,
        &offer.report.when(),
        UI,
        t.header_sub,
        t.header_bg,
    );
    let lines = [
        "A report of what went wrong was saved on this computer. Nothing has been sent.",
        "To help fix it, click Report on GitHub: your browser opens a new issue with the report filled in.",
        "You can read and change it there before you submit it.",
    ];
    for (i, l) in lines.iter().enumerate() {
        text::draw(ui, at(PAD, 54.0 + 18.0 * i as f32), l, UI, t.text, bg);
    }
    let label = text::draw(ui, at(PAD, 114.0), "Signature:", UI_BOLD, t.text, bg);
    text::draw(
        ui,
        pos2(label.max.x + 6.0, r.min.y + 114.0),
        &offer.report.signature,
        UI,
        t.text,
        bg,
    );
    // What else the person needs to know, under the report.
    let mut notes = Vec::new();
    match offer.unopened {
        Some(Opened::Link) => notes.push(
            "Your browser couldn't be opened from here: copy the link and paste it into your browser."
                .to_owned(),
        ),
        Some(Opened::Folder) => notes.push(format!(
            "The folder couldn't be opened from here. It is {}",
            offer.folder().display()
        )),
        None => {}
    }
    if offer.closed {
        notes.push("It is in a folder only administrators can open:".to_owned());
        // A line of its own: beside the words, its end wouldn't fit.
        notes.push(offer.folder().display().to_string());
    }
    let cut_note = notes.len();
    if offer.cut && offer.closed {
        notes.push(
            "Too long for a link: only its start is filled in. Please copy the report and paste it \
             into the issue."
                .to_owned(),
        );
    } else if offer.cut {
        notes.push(format!(
            "Too long for a link: only its start is filled in. Please attach {} to the issue.",
            offer.report.file_name()
        ));
    }
    match offer.more {
        0 => {}
        1 => notes.push("1 more report from before is in the folder.".to_owned()),
        n => notes.push(format!("{n} more reports from before are in the folder.")),
    }
    notes.extend(how_long());
    // The report, to read, select and copy, taking the room the notes leave.
    let bottom = r.max.y - PAD - BUTTON.1;
    let notes_top = bottom - 12.0 - 18.0 * notes.len() as f32;
    let report = Rect::from_min_max(at(PAD, 136.0), pos2(r.max.x - PAD, notes_top - 8.0));
    report_box(ui, report, &offer.report.text);
    // A long note (a folder's path) ends at the window's margin.
    let mut notes_ui = ui.new_child(egui::UiBuilder::new().max_rect(r));
    notes_ui.set_clip_rect(Rect::from_min_max(
        pos2(r.min.x + PAD, notes_top),
        pos2(r.max.x - PAD, bottom),
    ));
    for (i, n) in notes.iter().enumerate() {
        let said = (i == cut_note && offer.cut && offer.reported) || i < cut_note;
        let fg = if said { t.text } else { t.text_dim };
        text::draw(
            &notes_ui,
            pos2(r.min.x + PAD, notes_top + 18.0 * i as f32),
            n,
            UI,
            fg,
            bg,
        );
    }
    // The buttons: the folder and a copy on the left, Close and Report on GitHub on the right.
    let button_at = |x: f32| Rect::from_min_size(pos2(x, bottom), vec2(BUTTON.0, BUTTON.1));
    let right = r.max.x - PAD - BUTTON.0;
    let copy = if offer.copied {
        "Copied"
    } else {
        "Copy report"
    };
    let mut action = None;
    let (folder, does) = match (offer.closed, offer.path_copied) {
        (false, _) => ("Open folder", Action::OpenFolder),
        (true, false) => ("Copy path", Action::CopyPath),
        (true, true) => ("Path copied", Action::CopyPath),
    };
    if button(ui, button_at(r.min.x + PAD), folder, false) {
        action = Some(does);
    }
    if button(ui, button_at(r.min.x + PAD + BUTTON.0 + GAP), copy, false) {
        action = Some(Action::Copy);
    }
    if button(ui, button_at(right - BUTTON.0 - GAP), "Close", false)
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        action = Some(Action::Close);
    }
    let report_label = match (offer.unopened == Some(Opened::Link), offer.link_copied) {
        (false, _) => "Report on GitHub",
        (true, false) => "Copy link",
        (true, true) => "Link copied",
    };
    if button(ui, button_at(right), report_label, true) {
        action = Some(Action::Report);
    }
    action.map(|a| offer.act(a))
}

/// The report's text in a bordered box, scrolled, selectable (Ctrl+C copies the selection), in
/// the theme's colours.
fn report_box(ui: &mut Ui, r: Rect, text: &str) {
    let t = theme::get();
    crate::widgets::fill_px(ui, r, t.border);
    crate::widgets::fill_px(ui, r.shrink(1.0), t.content_bg);
    let inner = r.shrink2(vec2(6.0, 4.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(inner);
    let v = child.visuals_mut();
    v.override_text_color = Some(t.text);
    v.selection.bg_fill = t.select;
    v.selection.stroke = egui::Stroke::new(1.0, t.select_text);
    // The scroll bar: the theme's track and thumb.
    v.extreme_bg_color = t.track;
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        w.bg_fill = t.thumb;
        w.fg_stroke.color = t.thumb;
    }
    egui::ScrollArea::vertical()
        .id_salt("crash-report-text")
        .auto_shrink([false, false])
        .max_height(inner.height())
        .show(&mut child, |ui| {
            let mut text = text;
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .font(egui::FontId::monospace(11.0))
                    .frame(egui::Frame::NONE)
                    .text_color(t.text)
                    .background_color(t.content_bg)
                    .desired_width(f32::INFINITY),
            );
        });
}

/// A button of the window's own: `primary` in the action colour, else a plain one. True when
/// clicked.
fn button(ui: &mut Ui, r: Rect, label: &str, primary: bool) -> bool {
    let t = theme::get();
    let resp = ui.interact(
        r,
        ui.scope_id().with(("crash-button", label)),
        Sense::click(),
    );
    let hover = resp.hovered();
    let (bg, fg, border, style) = match (primary, hover) {
        (true, false) => (t.action, t.action_text, t.action, UI_BOLD),
        (true, true) => (t.action_hover, t.action_text, t.action_hover, UI_BOLD),
        (false, false) => (t.button_bg, t.text, t.button_border, UI),
        (false, true) => (t.button_hover_bg, t.text, t.button_hover_border, UI),
    };
    crate::widgets::fill_px(ui, r, border);
    crate::widgets::fill_px(ui, r.shrink(1.0), bg);
    text::draw_centered(ui, r.center().x, r.min.y + 8.0, label, style, fg, bg);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A URL's query value decoded back.
    fn dec(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    /// The value of `name` in `url`'s query, decoded.
    fn field(url: &str, name: &str) -> String {
        let query = url.split_once('?').unwrap().1;
        let raw = query
            .split('&')
            .find_map(|kv| kv.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("no {name} in {url}"));
        dec(raw)
    }

    fn report(name: &str, body_lines: usize) -> Report {
        let mut text = String::from(
            "---- Mister Cleaner crash report ----\n// Sorry about that.\n\nTime: 2026-12-17T09:41:07Z\nDescription: The window stopped responding\nSignature: freeze in mcl_app::pages::show\n\n",
        );
        for i in 0..body_lines {
            text.push_str(&format!("  {i}: some::function & more = 100% <here>\n"));
        }
        text.push_str(
            "-- System details --\nMister Cleaner: 0.1.0 (abc123), 32-bit program (x86)\nSystem: Windows 7 Professional 64-bit (build 7601)\n",
        );
        Report::parse(PathBuf::from(r"E:\data\crashes").join(name), text)
    }

    #[test]
    fn a_report_is_read_for_its_fields() {
        let r = report("2026-12-17_09-41-07-freeze.txt", 3);
        assert_eq!(r.description, "The window stopped responding");
        assert_eq!(r.signature, "freeze in mcl_app::pages::show");
        assert_eq!(r.version, "0.1.0 (abc123), 32-bit program (x86)");
        assert_eq!(r.system, "Windows 7 Professional 64-bit (build 7601)");
        assert_eq!(r.when(), "2026-12-17 09:41 UTC");
        assert_eq!(r.file_name(), "2026-12-17_09-41-07-freeze.txt");
        // A report without those lines still opens, with nothing filled in.
        let bare = Report::parse("x.txt".into(), "nothing here".into());
        assert_eq!(bare.signature, "");
        assert_eq!(bare.when(), "");
    }

    /// A short report goes in whole, every field of the bug form filled and readable back.
    #[test]
    fn a_short_report_goes_whole_into_the_issue() {
        let r = report("2026-12-17_09-41-07-freeze.txt", 5);
        let (url, cut) = new_issue_url(&r);
        assert!(!cut);
        assert!(url.len() <= URL_BUDGET);
        assert!(url.starts_with(&format!(
            "https://github.com/{REPO}/issues/new?template=bug.yml&"
        )));
        assert_eq!(
            field(&url, "title"),
            "Crash report: freeze in mcl_app::pages::show"
        );
        assert_eq!(
            field(&url, "version"),
            "0.1.0 (abc123), 32-bit program (x86)"
        );
        assert!(field(&url, "system").starts_with("Windows 7"));
        let what = field(&url, "what");
        assert!(what.contains("The window stopped responding"), "{what}");
        assert!(what.contains("2026-12-17_09-41-07-freeze.txt"), "{what}");
        assert!(!what.contains("attached"), "{what}");
        let log = field(&url, "log");
        assert_eq!(log, format!("```\n{}\n```\n", r.text.trim_end()));
        // Characters that mean something in a query are encoded: none is left bare.
        let query = url.split_once('?').unwrap().1;
        for kv in query.split('&') {
            let (_, v) = kv.split_once('=').unwrap();
            assert!(
                v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)),
                "{v}"
            );
        }
    }

    /// A long report is cut at a line to keep the address within GitHub's limit, and the issue
    /// says the whole file is attached; the window then asks for it.
    #[test]
    fn a_long_report_is_cut_to_fit_the_address() {
        let r = report("2026-12-17_09-41-07-freeze.txt", 3000);
        let (url, cut) = new_issue_url(&r);
        assert!(cut);
        assert!(url.len() <= URL_BUDGET, "{}", url.len());
        // Most of the room is used: the cut isn't far too early.
        assert!(url.len() > URL_BUDGET - 200, "{}", url.len());
        let log = field(&url, "log");
        assert!(log.starts_with("```\n---- Mister Cleaner crash report ----\n"));
        assert!(log.ends_with("\n```\n"));
        // Whole lines only, each one of the report's.
        let body = log.trim_start_matches("```\n").trim_end_matches("\n```\n");
        for line in body.lines() {
            assert!(r.text.lines().any(|l| l == line), "{line:?}");
        }
        assert!(field(&url, "what").contains("the whole one is attached"));
        let mut offer = Offer::new(r, 0);
        assert!(offer.cut);
        assert_eq!(offer.act(Action::Report), Effect::OpenUrl(url));
    }

    /// Each button does its one thing, and the window remembers a copy and a report.
    #[test]
    fn the_window_does_what_its_buttons_say() {
        let r = report("2026-12-17_09-41-07-freeze.txt", 3);
        let text = r.text.clone();
        let mut offer = Offer::new(r, 2);
        assert!(!offer.copied && !offer.reported && !offer.cut);
        assert_eq!(offer.act(Action::Copy), Effect::Copy(text));
        assert!(offer.copied);
        match offer.act(Action::Report) {
            Effect::OpenUrl(url) => assert!(url.starts_with("https://github.com/")),
            other => panic!("{other:?}"),
        }
        assert!(offer.reported);
        assert_eq!(
            offer.act(Action::OpenFolder),
            Effect::OpenFolder(PathBuf::from(r"E:\data\crashes"))
        );
        assert!(!offer.path_copied);
        assert_eq!(
            offer.act(Action::CopyPath),
            Effect::Copy(r"E:\data\crashes".into())
        );
        assert!(offer.path_copied);
        assert_eq!(offer.act(Action::Close), Effect::Close);
        assert_eq!(offer.more, 2);
    }

    /// What the desktop couldn't open is said in the window; for the link, Report on GitHub
    /// then copies it instead. An answer that never comes (its thread gone) counts as not
    /// opened; a later success clears it.
    #[test]
    fn what_couldnt_be_opened_is_said_and_the_link_offered_to_copy() {
        let mut offer = Offer::new(report("2026-12-17_09-41-07-freeze.txt", 3), 0);
        let Effect::OpenUrl(url) = offer.act(Action::Report) else {
            panic!("not the browser");
        };
        let (tx, rx) = std::sync::mpsc::channel();
        offer.opening(Opened::Link, rx);
        offer.poll();
        assert_eq!(offer.unopened, None, "no answer yet");
        tx.send(false).unwrap();
        offer.poll();
        assert_eq!(offer.unopened, Some(Opened::Link));
        assert!(!offer.link_copied);
        assert_eq!(offer.act(Action::Report), Effect::Copy(url));
        assert!(offer.link_copied);
        // The folder: its thread ended without a word.
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        offer.opening(Opened::Folder, rx);
        drop(tx);
        offer.poll();
        assert_eq!(offer.unopened, Some(Opened::Folder));
        let (tx, rx) = std::sync::mpsc::channel();
        offer.opening(Opened::Folder, rx);
        tx.send(true).unwrap();
        offer.poll();
        assert_eq!(offer.unopened, None);
        // With the browser opening again, Report on GitHub opens it.
        assert!(matches!(offer.act(Action::Report), Effect::OpenUrl(_)));
    }

    /// A report's fields are kept short whatever the file holds (a line of 100 kB, characters
    /// of several bytes), and the address stays within its budget even then.
    #[test]
    fn huge_fields_stay_within_the_address() {
        let long = "é€x".repeat(20_000);
        let text = format!(
            "Time: {long}\nDescription: {long}\nSignature: freeze in {long}\nMister Cleaner: {long}\nSystem: {long}\n"
        );
        let name = format!("2026-{}.txt", "9".repeat(250));
        let r = Report::parse(PathBuf::from(r"E:\data\crashes").join(name), text);
        for f in [&r.description, &r.signature, &r.version, &r.system, &r.time] {
            assert!(!f.is_empty() && f.len() <= MAX_FIELD, "{}", f.len());
        }
        assert!(r.file_name().len() <= MAX_FIELD);
        let (url, cut) = new_issue_url(&r);
        assert!(cut);
        assert!(url.len() <= URL_BUDGET, "{}", url.len());
    }

    /// A list of offered reports of any size is read only so far.
    #[test]
    fn the_offered_list_is_read_only_so_far() {
        let tmp = tempfile::tempdir().unwrap();
        let line = "2026-12-17_09-41-07-panic.txt\r\n";
        std::fs::write(tmp.path().join(OFFERED), line.repeat(100_000)).unwrap();
        let read: usize = offered(tmp.path()).iter().map(|l| l.len() + 2).sum();
        assert!(read <= MAX_OFFERED as usize + line.len(), "{read}");
    }

    /// The newest report not offered before is offered, with how many more wait (the next starts
    /// offer those); each is offered once; half-written files and other files aren't reports.
    #[test]
    fn each_report_is_offered_once_newest_first() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(
            take_offer(dir).is_none(),
            "an empty folder offered something"
        );
        let write = |name: &str, desc: &str| {
            std::fs::write(
                dir.join(name),
                format!("Time: x\nDescription: {desc}\nSignature: s\n"),
            )
            .unwrap()
        };
        write("2026-12-16_08-00-00-crash.txt", "older");
        write("2026-12-17_09-41-07-panic.txt", "newest");
        write("2026-12-17_09-50-00-freeze.txt.part", "half written");
        write("notes.txt", "not a report");
        std::fs::write(dir.join("2026-12-17_09-41-07-panic.dmp"), b"MDMP").unwrap();
        assert!(waits(dir));
        let (r, more) = take_offer(dir).expect("a report");
        assert_eq!(r.description, "newest");
        // The older one is said to be in the folder, which isn't being shown: the next start does.
        assert_eq!(more, 1);
        assert_eq!(offered(dir), ["2026-12-17_09-41-07-panic.txt"]);
        let (r, more) = take_offer(dir).expect("the older report");
        assert_eq!((r.description.as_str(), more), ("older", 0));
        assert!(take_offer(dir).is_none(), "a report offered twice");
        assert!(!waits(dir));
        // A new one after that is offered; the list keeps only reports still there.
        std::fs::remove_file(dir.join("2026-12-16_08-00-00-crash.txt")).unwrap();
        write("2026-12-18_10-00-00-exit.txt", "next day");
        let (r, more) = take_offer(dir).expect("the new one");
        assert_eq!((r.description.as_str(), more), ("next day", 0));
        let list = std::fs::read_to_string(dir.join(OFFERED)).unwrap();
        assert!(!list.contains("2026-12-16"), "{list}");
    }

    /// A newest report that can't be read isn't marked as shown, and doesn't hide the older one.
    #[cfg(windows)]
    #[test]
    fn a_report_that_cant_be_read_isnt_taken_for_shown() {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let newest = dir.join("2026-12-17_09-41-07-panic.txt");
        std::fs::write(&newest, "Description: newest\n").unwrap();
        let older = dir.join("2026-12-16_08-00-00-crash.txt");
        std::fs::write(older, "Description: older\n").unwrap();
        let mut alone = std::fs::OpenOptions::new();
        let held = alone.read(true).share_mode(0).open(&newest).unwrap();
        let (r, _) = take_offer(dir).expect("the older report");
        assert_eq!(r.description, "older");
        drop(held);
        assert_eq!(take_offer(dir).expect("the newest").0.description, "newest");
    }

    /// Reports over the limit stay until a start has offered them, and while that one runs; they go at
    /// the next one.
    #[test]
    fn a_start_keeps_what_it_offers() {
        use mcl_crash::tidy::MOST;
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for n in 0..MOST + 2 {
            let text = "---- Mister Cleaner crash report ----\nDescription: x\n";
            std::fs::write(dir.join(format!("2026-12-17_09-41-{n:02}-crash.txt")), text).unwrap();
        }
        let start = || {
            let (offer, tidy) = at_start(dir.to_owned());
            tidy.expect("a thread").join().unwrap();
            (offer.map(|(_, more)| more), reports_in(dir).len())
        };
        for more in (1..MOST + 2).rev() {
            assert_eq!(start(), (Some(more), MOST + 2));
        }
        // The last one is shown now; the one before it was, and is over the limit.
        assert_eq!(start(), (Some(0), MOST + 1));
        assert_eq!(start(), (None, MOST));
    }

    /// The made-up report reads as a real one: every field the window shows is filled.
    #[test]
    fn the_example_report_fills_the_window() {
        let offer = example(Path::new(r"E:\data\crashes"), false);
        assert!(!offer.closed && example(Path::new(""), true).closed);
        let r = &offer.report;
        assert!(!r.description.is_empty() && !r.signature.is_empty());
        assert_eq!(r.when(), "2026-12-17 09:41 UTC");
        assert!(
            r.version
                .starts_with(&mcl_version::Version::current().display())
        );
        assert!(!r.text.contains("{version}"));
        assert_eq!(offer.more, 2);
    }
}
