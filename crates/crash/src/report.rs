//! The text of a report, in the manner of Minecraft's: what happened, the stack of the thread that
//! crashed or froze, what Mister Cleaner was doing, the system, then every other thread and the
//! modules. English on purpose: it is read by whoever fixes the bug, whatever language Mister
//! Cleaner speaks.
//!
//! Nothing personal on purpose: every account's folder is hidden as the log hides it
//! ([`crate::logs::Homes`]: this account's home folder shows as `~`, another account's name as
//! `<user>`), and Mister Cleaner's state is ids and counts only (no addresses, file names or what
//! a scan found). A panic's message and the log can hold other text; the report window shows all
//! of it before anything is sent.
//!
//! Adapted from Mister Download Manager's `crates/crash/src/report.rs`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::analyze::{Analysis, Frame, Thread};
use crate::logs::Homes;
use crate::place;
use crate::protocol::{Kind, Notes};

/// Frames of a thread shown in full; other threads show this many.
const OTHER_THREAD_FRAMES: usize = 12;

/// Everything a report is made from.
#[derive(Clone, Debug, Default)]
pub struct Input<'a> {
    pub kind: Option<Kind>,
    /// When it happened (RFC 3339, UTC).
    pub time: String,
    pub notes: Notes,
    pub analysis: Option<&'a Analysis>,
    pub log_tail: Vec<String>,
    /// The dump's file name, when there is one.
    pub dump: Option<String>,
}

/// A report's first line, by which its file is known as one of ours.
pub(crate) const FIRST_LINE: &str = "---- Mister Cleaner crash report ----";

/// One line that changes with each report (Minecraft's has its jokes; ours stay kind).
const SORRY: &[&str] = &[
    "Sorry about that.",
    "That wasn't supposed to happen.",
    "Even a cleaner leaves a mess sometimes.",
    "This one is on us.",
    "Thank you for sending this; it helps.",
];

/// The report's text; `homes`: the account folders to hide in it.
pub fn text(input: &Input, homes: &Homes) -> String {
    let kind = input.kind.unwrap_or(Kind::Crash);
    let mut s = String::new();
    let _ = writeln!(s, "{FIRST_LINE}");
    let n = input.time.bytes().map(usize::from).sum::<usize>();
    let _ = writeln!(s, "// {}", SORRY[n % SORRY.len()]);
    let _ = writeln!(s);
    let _ = writeln!(s, "Time: {}", input.time);
    let _ = writeln!(s, "Description: {}", description(kind, &input.notes));
    let _ = writeln!(s, "Signature: {}", signature(kind, input));
    if let Some(d) = &input.dump {
        let _ = writeln!(s, "Dump: {d}");
    } else if let Some(why) = &input.notes.no_dump {
        let _ = writeln!(s, "No snapshot: {why}");
        if let Some(details) = &input.notes.no_dump_details {
            let _ = writeln!(s, "Details: {details}");
        }
    }
    // What draws, at the top: a freeze or a crash inside a graphics driver is read from it, and
    // the end of a long report is what a size limit cuts.
    if let Some(r) = input.notes.session.as_ref().map(|ss| &ss.renderer)
        && !r.is_empty()
    {
        let _ = writeln!(s, "Drawing with: {r}");
    }
    let _ = writeln!(s);

    // What went wrong.
    match kind {
        Kind::Panic => {
            if let Some(p) = &input.notes.panic {
                let _ = writeln!(s, "{}", p.message);
                let _ = writeln!(s, "  at {}", p.location);
                let _ = writeln!(s, "  thread: {}", p.thread);
            }
        }
        Kind::Freeze => {
            match &input.notes.freeze {
                Some(f) if f.seconds > 0 && over_before_snapshot(kind, input) => {
                    let ran = f
                        .busy
                        .map(|b| {
                            format!(
                                " Its thread ran {:.1} of {:.1} s while it did not answer.",
                                b.cpu_ms as f64 / 1000.0,
                                b.wall_ms as f64 / 1000.0
                            )
                        })
                        .unwrap_or_default();
                    let back = if key_thread(kind, input)
                        .is_some_and(|t| in_sleep_after_a_frame(&t.frames))
                    {
                        "done with that frame"
                    } else {
                        "back to waiting for events"
                    };
                    let _ = writeln!(
                        s,
                        "The window did not answer for {} s, but it was {back} when this snapshot was taken, so the stacks below don't show what held it.{ran}",
                        f.seconds
                    );
                }
                Some(f) if f.seconds > 0 => {
                    let top = key_thread(kind, input).and_then(|t| t.frames.first());
                    let secs = |ms: u64| format!("{:.1}", ms as f64 / 1000.0);
                    let why = match (stuck(f, top, main_module(input)), f.busy) {
                        (Some(Stuck::Running), Some(b)) => format!(
                            ". Its thread ran all along ({} of {} s): an endless or very long loop.",
                            secs(b.cpu_ms),
                            secs(b.wall_ms)
                        ),
                        (Some(Stuck::Waiting), Some(b)) => format!(
                            ". Its thread was waiting (it ran {} of {} s): a deadlock, or a wait on the disk or the network.",
                            secs(b.cpu_ms),
                            secs(b.wall_ms)
                        ),
                        (Some(Stuck::Starved), Some(b)) => format!(
                            ". Its thread ran only {} of {} s, and not in a wait: the computer was too busy to run Mister Cleaner, or slow to load it from disk{}. Most likely not a bug in Mister Cleaner.",
                            secs(b.cpu_ms),
                            secs(b.wall_ms),
                            b.faults
                                .map(|n| format!(" ({n} page faults meanwhile)"))
                                .unwrap_or_default()
                        ),
                        (_, Some(b)) => format!(
                            ". Its thread ran {} of {} s.",
                            secs(b.cpu_ms),
                            secs(b.wall_ms)
                        ),
                        (_, None) => " (a deadlock or an endless loop).".to_owned(),
                    };
                    let _ = writeln!(
                        s,
                        "The window did not answer for {} s: one frame never finished{why}",
                        f.seconds
                    );
                }
                _ => {
                    let _ = writeln!(
                        s,
                        "A dump asked for while Mister Cleaner was running (a freeze or a panic): the window thread first."
                    );
                }
            }
            // Where the frame was when the watchdog saw the freeze: what held it, when the
            // snapshot came too late to show it.
            if let Some(f) = input.notes.freeze.as_ref().filter(|f| !f.step.is_empty()) {
                let _ = writeln!(
                    s,
                    "When it stopped answering, the window was at: {}.",
                    f.step
                );
            }
            if input.notes.recovered {
                let _ = writeln!(s, "It answered again later.");
            }
        }
        Kind::Crash if input.notes.exception_lost.is_some() => {
            let stacks = if input.analysis.is_some() {
                " The stacks below could."
            } else {
                ""
            };
            let _ = writeln!(
                s,
                "What kind of crash it was isn't known: its own record couldn't be read.{stacks}"
            );
        }
        // The snapshot read alone, without the monitor's word for it.
        Kind::Crash if record_lost(input) => {
            let _ = writeln!(
                s,
                "This snapshot has no record of the crash itself: neither what kind it was nor which thread it was in."
            );
        }
        Kind::Crash => {
            if let Some(a) = input.analysis {
                let _ = writeln!(
                    s,
                    "{} at {:#x}",
                    a.reason.as_deref().unwrap_or("Crash"),
                    a.address.unwrap_or(0)
                );
            }
        }
        Kind::Exit => {
            let _ = writeln!(
                s,
                "Mister Cleaner ended without closing normally, and no crash was caught (it may have been ended from outside, or the system stopped it)."
            );
        }
    }
    // A crash can come during a freeze, whose report this then stays.
    if kind != Kind::Crash && input.notes.exception_lost.is_some() {
        let _ = writeln!(
            s,
            "The record sent with this report couldn't be read: if Mister Cleaner also crashed, how isn't known."
        );
    }
    let _ = writeln!(s);

    // The thread that matters.
    let key = key_thread(kind, input);
    if let Some(t) = key {
        let what = if kind == Kind::Freeze {
            "Window thread (frozen)"
        } else {
            "Thread that crashed"
        };
        let _ = writeln!(s, "-- {what}: {} --", thread_title(t));
        // A panic's from where it began (the panic hook and the dump request above it are ours).
        let from = if kind == Kind::Panic {
            panic_entry(&t.frames)
        } else {
            0
        };
        write_frames(&mut s, &t.frames[from..], usize::MAX);
        let _ = writeln!(s);
    } else if let Some(p) = &input.notes.panic
        && !p.backtrace.trim().is_empty()
    {
        let _ = writeln!(s, "-- Rust backtrace --");
        let _ = writeln!(s, "{}", p.backtrace.trim_end());
        let _ = writeln!(s);
    }

    // What Mister Cleaner was doing.
    if !input.log_tail.is_empty() {
        let _ = writeln!(s, "-- What Mister Cleaner was doing (its log) --");
        for l in &input.log_tail {
            let _ = writeln!(s, "{l}");
        }
        let _ = writeln!(s);
    }

    // The system.
    let _ = writeln!(s, "-- System details --");
    if let Some(ss) = &input.notes.session {
        // Which of the programs it was. Windows' own kind is the system's: the 32-bit program runs
        // on a 64-bit Windows too.
        let program = match ss.arch.as_str() {
            "" => String::new(),
            a @ "x86" => format!(", 32-bit program ({a})"),
            a => format!(", 64-bit program ({a})"),
        };
        let _ = writeln!(s, "Mister Cleaner: {} ({}){program}", ss.version, ss.commit);
        let _ = writeln!(s, "Installed with: {}", ss.install);
        let _ = writeln!(s, "System: {}", ss.os_version);
        let _ = writeln!(s, "Language: {}", ss.language);
        if let Some(dark) = ss.dark {
            let _ = writeln!(s, "Theme: {}", if dark { "dark" } else { "light" });
        }
        let _ = writeln!(s, "Program: {}", ss.exe);
        if let Ok(now) = chrono::DateTime::parse_from_rfc3339(&input.time)
            && ss.started > 0
        {
            let up = now.timestamp() - ss.started;
            if up >= 0 {
                let _ = writeln!(s, "Running for: {}", duration(up as u64));
            }
        }
    }
    if let Some(a) = input.analysis {
        let _ = writeln!(
            s,
            "CPU: {} {} ({} cores)",
            a.cpu,
            a.cpu_info.as_deref().unwrap_or(""),
            a.cpu_count
        );
        let _ = writeln!(
            s,
            "OS (dump): {} {}",
            a.os,
            a.os_version.as_deref().unwrap_or("")
        );
    }
    if let Some(st) = &input.notes.state {
        let or_none = |v: &str| if v.is_empty() { "none" } else { v }.to_owned();
        let _ = writeln!(s, "Section open: {}", or_none(&st.section));
        let _ = writeln!(s, "Running: {}", or_none(&st.task));
        let _ = writeln!(s, "Items found: {}", st.found);
        let _ = writeln!(s, "Windows open: {}", st.windows.join(", "));
        let _ = writeln!(s, "Display scale: {}", st.scale);
    }
    if let Some(a) = input.analysis
        && !a.missing_symbols.is_empty()
    {
        let _ = writeln!(s, "No symbols for: {}", a.missing_symbols.join(", "));
    }
    let _ = writeln!(s);

    // Every other thread (threads waiting in the same place, as a pool's idle workers do, once
    // with all their names), then the modules.
    if let Some(a) = input.analysis {
        let mut groups: Vec<(Vec<&Thread>, String)> = Vec::new();
        for t in &a.threads {
            if key.is_some_and(|k| k.id == t.id) {
                continue;
            }
            let shape: String = t
                .frames
                .iter()
                .take(OTHER_THREAD_FRAMES)
                .map(|f| f.function.as_deref().unwrap_or("?"))
                .collect::<Vec<_>>()
                .join("|");
            match groups.iter_mut().find(|g| g.1 == shape) {
                Some(g) => g.0.push(t),
                None => groups.push((vec![t], shape)),
            }
        }
        for (threads, _) in &groups {
            let names: Vec<String> = threads.iter().map(|t| thread_title(t)).collect();
            if names.len() == 1 {
                let _ = writeln!(s, "-- Thread {} --", names[0]);
            } else {
                let _ = writeln!(s, "-- {} threads: {} --", names.len(), names.join(", "));
            }
            write_frames(&mut s, &threads[0].frames, OTHER_THREAD_FRAMES);
            let _ = writeln!(s);
        }
        let _ = writeln!(s, "-- Modules --");
        for m in &a.modules {
            let _ = writeln!(
                s,
                "{:#014x}  {:<32} {:<16} {}",
                m.base,
                m.name,
                m.version.as_deref().unwrap_or(""),
                m.debug_id.as_deref().unwrap_or("")
            );
        }
    }
    homes.scrub(&s)
}

/// A report made and saved.
#[derive(Clone, Debug)]
pub struct Made {
    pub kind: Kind,
    pub text: String,
    pub signature: String,
    /// The `.txt` beside the dump (or alone, with no dump).
    pub path: std::path::PathBuf,
    pub dump: Option<std::path::PathBuf>,
    pub analysis: Option<Analysis>,
    pub notes: Notes,
}

impl Made {
    /// A freeze's window thread, as its dump has it (the app reads where it was stuck).
    pub fn frozen_window_thread(&self) -> Option<&Thread> {
        if self.kind != Kind::Freeze {
            return None;
        }
        window_thread(self.analysis.as_ref()?, self.notes.freeze.as_ref()?)
    }

    /// A crash's crashed thread, as its dump has it (the app reads where it crashed).
    pub fn crashed_thread(&self) -> Option<&Thread> {
        if self.kind != Kind::Crash {
            return None;
        }
        let a = self.analysis.as_ref()?;
        a.thread(a.requesting.or(self.notes.exception_lost)?)
    }
}

/// The folder reports are kept in.
pub fn crashes_dir(data: &Path) -> std::path::PathBuf {
    data.join("crashes")
}

/// A new report's file stem: when, and what (`2026-11-01_04-12-09-freeze`).
pub fn stem(kind: Kind) -> String {
    format!(
        "{}-{}",
        chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"),
        kind.word()
    )
}

/// How many files of the same name (`<name>-2`, `<name>-3`…) a new one may step over.
pub(crate) const SAME_NAME: u32 = 100;

/// `<name>.<ext>`, or `<name>-<n>.<ext>` past the first.
pub(crate) fn numbered(name: &str, n: u32, ext: &str) -> String {
    if n <= 1 {
        format!("{name}.{ext}")
    } else {
        format!("{name}-{n}.{ext}")
    }
}

/// A new file in `dir` (a folder [`place::made`] gave), opened with `options`: `<name>.<ext>`, or
/// `<name>-2.<ext>`... when that is taken. The monitor may run elevated: so the file is always a new
/// one, never one already there (nor what a link put there leads to). Its access rules are those its
/// folder passes on.
fn new_file_with(
    dir: &Path,
    name: &str,
    ext: &str,
    options: &mut std::fs::OpenOptions,
) -> std::io::Result<(std::fs::File, PathBuf)> {
    // It fails if anything is there, a link included (Windows: the link itself is what is looked
    // at, never what it leads to: `create_new` opens it so).
    options.create_new(true);
    for n in 1..=SAME_NAME {
        let path = dir.join(numbered(name, n, ext));
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("{SAME_NAME} files named {name} in {}", dir.display()),
    ))
}

/// Write `text` as a new `<name>.txt` (or `<name>-2.txt`…) in `dir`: staged whole in a new file
/// beside it, then linked in place under a name nothing has (a hard link never replaces a
/// file), so a reader never sees half of it.
fn write_new_text(dir: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let dir = place::made(dir)?;
    let (part, staged) = staging(&dir, name)?;
    let placed = written(&part, text).and_then(|()| link_in_place(&staged, &dir, name, text));
    // Windows takes the staged name away with its handle; elsewhere it is removed here.
    drop(part);
    #[cfg(not(windows))]
    let _ = std::fs::remove_file(&staged);
    placed
}

/// `text` written whole to `file`, and on the disk.
fn written(mut file: &std::fs::File, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// The new file a report is staged in. On Windows its name is removed by the handle it is written
/// through, when that closes, however the monitor ends: never by its path, which is looked up
/// again. (Its other name, [`link_in_place`]'s, stays.)
fn staging(dir: &Path, name: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    let mut options = stage_options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    staged(dir, &format!("{name}.txt"), &mut options)
}

/// How a staged file is opened: for writing, and on Windows with the right to remove and rename it
/// by its handle, which no other program gets meanwhile (nor another monitor's
/// [`crate::dumpfile::sweep`]).
pub(crate) fn stage_options() -> std::fs::OpenOptions {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        options
            .access_mode(GENERIC_WRITE | DELETE)
            .share_mode(SHARE_READ_WRITE);
    }
    options
}

/// A new file for what is to be `name` once it is whole: `<name>.part`
/// ([`crate::dumpfile::sweep`] knows these names).
pub(crate) fn staged(
    dir: &Path,
    name: &str,
    options: &mut std::fs::OpenOptions,
) -> std::io::Result<(std::fs::File, PathBuf)> {
    new_file_with(dir, name, "part", options)
}

/// Give `staged`, which holds `text`, the first free name of `<name>.txt`, `<name>-2.txt`… in
/// `dir`.
fn link_in_place(staged: &Path, dir: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    for n in 1..=SAME_NAME {
        let path = dir.join(numbered(name, n, "txt"));
        match std::fs::hard_link(staged, &path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            // A disk without hard links (FAT).
            Err(_) if std::fs::symlink_metadata(&path).is_err() => {
                return write_in_place(dir, name, text);
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        format!("{SAME_NAME} reports named {name} in {}", dir.display()),
    ))
}

/// Write `text` straight into its new `<name>.txt` (or `<name>-2.txt`…) in `dir`, where a staged
/// file can't be linked: no one can read it before it is whole (Windows: it isn't shared for
/// reading meanwhile), and one that couldn't be written whole is removed.
fn write_in_place(dir: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_DELETE: u32 = 0x4;
        options.share_mode(FILE_SHARE_DELETE);
    }
    let (file, path) = new_file_with(dir, name, "txt", &mut options)?;
    match written(&file, text) {
        Ok(()) => Ok(path),
        Err(e) => {
            // The file is still open: its name is still its own.
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

/// Read `dump` (none for an exit nothing caught), write the report beside it in `data`'s crashes
/// folder, and return it. `symbols`: Breakpad symbol stores to try (a release's). The text is
/// written whole, then put in place: a reader never sees half of it. It never replaces a file, and
/// its folder is the one the monitor holds ([`place::made`]).
pub fn make(
    dump: Option<&Path>,
    kind: Kind,
    notes: Notes,
    data: &Path,
    symbols: &[std::path::PathBuf],
) -> Made {
    let analysis = dump.and_then(|d| match crate::analyze::analyze(d, symbols) {
        Ok(a) => Some(a),
        Err(e) => {
            tracing::warn!("crash report: the dump couldn't be read: {e}");
            None
        }
    });
    let input = Input {
        kind: Some(kind),
        time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        notes: notes.clone(),
        analysis: analysis.as_ref(),
        log_tail: crate::logs::tail_or_recent(data, crate::logs::RECENT, &notes.log),
        dump: dump
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned()),
    };
    let text = text(&input, &Homes::of_this_account());
    let signature = signature(kind, &input);
    // Beside the dump, of the same name; alone in the crashes folder for an exit.
    let (dir, name) = match dump {
        Some(d) => (
            d.parent()
                .map_or_else(|| crashes_dir(data), Path::to_path_buf),
            d.file_stem()
                .map_or_else(|| stem(kind), |s| s.to_string_lossy().into_owned()),
        ),
        None => (crashes_dir(data), stem(kind)),
    };
    let path = match write_new_text(&dir, &name, &text) {
        Ok(path) => path,
        Err(e) => {
            let path = dir.join(format!("{name}.txt"));
            tracing::error!("crash report: {} wasn't written: {e}", path.display());
            path
        }
    };
    Made {
        kind,
        text,
        signature,
        path,
        dump: dump.map(Path::to_path_buf),
        analysis,
        notes,
    }
}

impl Made {
    /// The stack the report is about (the window thread for a freeze, the crashed thread
    /// otherwise; a panic's from where it began).
    pub fn key_frames(&self) -> &[Frame] {
        let input = Input {
            kind: Some(self.kind),
            notes: self.notes.clone(),
            analysis: self.analysis.as_ref(),
            ..Default::default()
        };
        let Some(t) = key_thread(self.kind, &input) else {
            return &[];
        };
        let from = if self.kind == Kind::Panic {
            panic_entry(&t.frames)
        } else {
            0
        };
        &t.frames[from.min(t.frames.len())..]
    }

    /// A freeze's verdict.
    pub fn freeze_verdict(&self) -> Verdict {
        let input = Input {
            kind: Some(self.kind),
            notes: self.notes.clone(),
            analysis: self.analysis.as_ref(),
            ..Default::default()
        };
        verdict(self.kind, &input)
    }
}

/// What a freeze was, in one word: how the report words it, and what its signature says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The window had answered again before the snapshot: the stacks don't show what held it.
    Over,
    /// Its thread ran all along: a loop.
    Running,
    /// Its thread waited: a deadlock, or a wait on the disk or the network.
    Waiting,
    /// Its thread hardly ran, outside a wait: the computer was too busy.
    Starved,
    /// Not known (not measured, too short, or in between).
    Unknown,
}

impl Verdict {
    /// The verdict's word: `over`, `running`, `waiting`, `starved` or `unknown`.
    pub fn word(self) -> &'static str {
        match self {
            Verdict::Over => "over",
            Verdict::Running => "running",
            Verdict::Waiting => "waiting",
            Verdict::Starved => "starved",
            Verdict::Unknown => "unknown",
        }
    }
}

impl From<Stuck> for Verdict {
    fn from(s: Stuck) -> Verdict {
        match s {
            Stuck::Running => Verdict::Running,
            Stuck::Waiting => Verdict::Waiting,
            Stuck::Starved => Verdict::Starved,
        }
    }
}

/// The verdict of a report of `kind` made from `input` (Unknown for anything but a freeze).
pub fn verdict(kind: Kind, input: &Input) -> Verdict {
    if kind != Kind::Freeze {
        return Verdict::Unknown;
    }
    if over_before_snapshot(kind, input) {
        return Verdict::Over;
    }
    let Some(f) = &input.notes.freeze else {
        return Verdict::Unknown;
    };
    let top = key_thread(kind, input).and_then(|t| t.frames.first());
    stuck(f, top, main_module(input)).map_or(Verdict::Unknown, Verdict::from)
}

/// A function's name as reports name it (no parameters, generic arguments or closures).
pub fn trimmed_function(f: &str) -> String {
    trim_function(f)
}

/// The kind in a sentence.
pub fn description(kind: Kind, notes: &Notes) -> &'static str {
    match kind {
        Kind::Crash => "Mister Cleaner crashed",
        Kind::Panic => "Mister Cleaner hit an internal error and closed",
        Kind::Freeze if notes.recovered => "The window stopped responding (it recovered)",
        Kind::Freeze => "The window stopped responding",
        Kind::Exit => "Mister Cleaner closed unexpectedly",
    }
}

/// A short, stable name for the problem, the same for every report of it (it finds the issue
/// already filed for it): the kind and the first of Mister Cleaner's own functions on the stack
/// that matters ("freeze in mistercleaner::registry::scan").
pub fn signature(kind: Kind, input: &Input) -> String {
    // Without its record a crash's stack starts in the crash handler, the same for all of them: no
    // place to file it under.
    if kind == Kind::Crash && record_lost(input) {
        return "crash without its record".to_owned();
    }
    let main_module = main_module(input);
    // The freeze ended before the snapshot: its stack says nothing about it, and without this
    // every such report would be filed under the start-up function that runs the event loop.
    match verdict(kind, input) {
        Verdict::Over => return format!("{} over before the snapshot", kind.word()),
        // A computer too busy to run Mister Cleaner: one name for all of them, wherever the
        // thread happened to be.
        Verdict::Starved => return format!("{} while the computer was busy", kind.word()),
        _ => {}
    }
    let ours = key_thread(kind, input).and_then(|t| {
        // A panic's stack starts in the panic hook (the reporter asking for the dump): what
        // panicked is below the last frame of Rust's panic machinery.
        let below = if kind == Kind::Panic {
            let e = panic_entry(&t.frames);
            (e..t.frames.len())
                .find(|&i| {
                    !t.frames[i]
                        .function
                        .as_deref()
                        .map(trim_function)
                        .is_some_and(|n| n.starts_with("std::") || n.starts_with("core::"))
                })
                .unwrap_or(e)
        } else {
            0
        };
        first_own_frame(&t.frames[below.min(t.frames.len())..], main_module)
    });
    let place = match (ours, &input.notes.panic) {
        (Some(f), _) => f,
        // No symbols: a panic still says where.
        (None, Some(p)) => strip_column(&p.location),
        (None, None) => key_thread(kind, input)
            .and_then(|t| t.frames.first())
            .map(|f| format!("{}+{:#x}", f.module.as_deref().unwrap_or("?"), f.offset))
            .unwrap_or_else(|| "unknown".to_owned()),
    };
    format!("{} in {place}", kind.word())
}

/// The crash's own record is missing: the monitor says so, or the snapshot has none.
fn record_lost(input: &Input) -> bool {
    input.notes.exception_lost.is_some() || input.analysis.is_some_and(|a| a.reason.is_none())
}

/// The program's own module (the dump's first).
fn main_module<'a>(input: &Input<'a>) -> Option<&'a str> {
    input
        .analysis
        .and_then(|a| a.modules.first())
        .map(|m| m.name.as_str())
}

/// What a frozen window thread was doing, judged from the processor time it got and its top frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuck {
    /// It ran nearly all along: a loop that doesn't end, or a very long one.
    Running,
    /// It hardly ran and sits in a wait: a deadlock, or a wait on the disk or the network.
    Waiting,
    /// It hardly ran, yet sits in ordinary code: the computer didn't give it time, or was loading
    /// Mister Cleaner's code from disk (a page fault stops a thread wherever it is).
    Starved,
}

/// Its share of the processor at least this: running. At most `STARVED_SHARE`, outside a wait:
/// starved. In between, or with too little measured, no verdict.
const RUNNING_SHARE: f64 = 0.6;
const STARVED_SHARE: f64 = 0.3;

pub fn stuck(
    f: &crate::protocol::Freeze,
    top: Option<&Frame>,
    main: Option<&str>,
) -> Option<Stuck> {
    let b = f.busy?;
    if b.wall_ms < 1000 {
        return None;
    }
    let share = b.cpu_ms as f64 / b.wall_ms as f64;
    if share >= RUNNING_SHARE {
        return Some(Stuck::Running);
    }
    let top = top?;
    match top.function.as_deref() {
        Some(_) if is_wait(top, main) => Some(Stuck::Waiting),
        Some(_) => (share <= STARVED_SHARE).then_some(Stuck::Starved),
        // Unnamed (no symbols): Mister Cleaner's own module is ordinary code; a system module
        // where the thread hardly ran is almost always a wait (the system's waits live there).
        None if share > STARVED_SHARE => None,
        None if main.is_some() && top.module.as_deref() == main => Some(Stuck::Starved),
        // The C runtime's copies and compares (a memcmp): never a wait, so a thread that hardly
        // ran there waited for its memory, loaded from disk.
        None if top.module.as_deref().is_some_and(is_memory_routines) => Some(Stuck::Starved),
        None => top.module.is_some().then_some(Stuck::Waiting),
    }
}

/// A module of the C runtime's memory and string routines only (memcpy, memcmp, memset): no
/// wait lives there. Windows' VCRUNTIME140.dll and VCRUNTIME140_1.dll; not ucrtbase.dll, which
/// holds waits as well.
fn is_memory_routines(module: &str) -> bool {
    module.to_ascii_lowercase().starts_with("vcruntime")
}

/// A frame a thread waits in: the system's waits and sleeps, in one of Windows' own modules
/// (ntdll, KERNELBASE, win32u…), or a lock or wait of Rust's standard library or parking_lot
/// (linked into the program). A function of Mister Cleaner's own, or of any other crate, is never
/// one, whatever its name says (`select_all`, `poll_results`): a thread that hardly ran there
/// was starved.
fn is_wait(frame: &Frame, main: Option<&str>) -> bool {
    /// The standard library's and parking_lot's waits and locks, by a part of their name.
    const RUST_WAITS: &[&str] = &[
        "wait",
        "park",
        "sleep",
        "lock_contended",
        "_slow",
        "recv",
        "futex",
        "accept",
    ];
    /// The system's waits, sleeps and blocking I/O, by a part of their name.
    const SYSTEM_WAITS: &[&str] = &[
        "Wait",
        "wait",
        "Sleep",
        "sleep",
        "Delay",
        "Alert",
        "poll",
        "select",
        "Recv",
        "recv",
        "NtRead",
        "IoCompletion",
        "accept",
        "Semaphore",
        "semaphore",
        "Mutant",
        "Event",
    ];
    let Some(name) = frame.function.as_deref() else {
        return false;
    };
    let name = trim_function(name);
    if name.starts_with("std::") || name.starts_with("parking_lot") {
        // A thread's `join` is a wait; a path's is not.
        let joins = name.contains("::thread") && name.contains("join");
        return joins || RUST_WAITS.iter().any(|w| name.contains(w));
    }
    let system = frame
        .module
        .as_deref()
        .is_some_and(|m| main != Some(m) && is_system_module(m));
    system && SYSTEM_WAITS.iter().any(|w| name.contains(w))
}

/// One of Windows' own modules a thread waits in: the system's calls, its windows, sockets and
/// the C runtime's.
fn is_system_module(module: &str) -> bool {
    const SYSTEM: &[&str] = &[
        "ntdll.dll",
        "kernelbase.dll",
        "kernel32.dll",
        "win32u.dll",
        "user32.dll",
        "ws2_32.dll",
        "mswsock.dll",
        "combase.dll",
        "ole32.dll",
        "rpcrt4.dll",
        "sechost.dll",
        "advapi32.dll",
        "ucrtbase.dll",
        "msvcrt.dll",
        "gdi32.dll",
        "gdi32full.dll",
        "winhttp.dll",
        "wininet.dll",
        "dwmapi.dll",
    ];
    let module = module.to_ascii_lowercase();
    SYSTEM.contains(&module.as_str())
}

/// Where a panic begins on its thread's stack (core::panicking::panic_fmt and the like): what is
/// above it is the panic hook and the reporter asking for the dump. Not the last such frame:
/// every stack ends in start-up's std::panicking::catch_unwind. 0 when none is found.
fn panic_entry(frames: &[Frame]) -> usize {
    frames
        .iter()
        .position(|f| {
            f.function.as_deref().map(trim_function).is_some_and(|n| {
                n.starts_with("core::panicking")
                    || n.starts_with("std::panicking::begin_panic")
                    || n.contains("rust_begin_unwind")
            })
        })
        .unwrap_or(0)
}

/// The thread a report is about: the window thread for a freeze, else the one the dump was
/// taken for.
fn key_thread<'a>(kind: Kind, input: &Input<'a>) -> Option<&'a Thread> {
    let a = input.analysis?;
    if kind == Kind::Freeze {
        return window_thread(a, input.notes.freeze.as_ref()?);
    }
    a.thread(a.requesting.or(input.notes.exception_lost)?)
}

/// A freeze's window thread in its dump: by its id, or the first when it is the main thread.
fn window_thread<'a>(a: &'a Analysis, f: &crate::protocol::Freeze) -> Option<&'a Thread> {
    a.thread(f.ui_thread)
        .filter(|_| f.ui_thread != 0)
        .or_else(|| f.main.then(|| a.threads.first()).flatten())
}

/// A freeze whose window thread was already back in the event loop's wait (or in eframe's pause
/// after a frame) when the dump was taken: the frame had ended. The dump follows the watchdog's
/// request, and came 7 s after it on a stalled computer (Mister Download Manager #355).
fn over_before_snapshot(kind: Kind, input: &Input) -> bool {
    kind == Kind::Freeze
        && input.notes.freeze.is_some()
        && key_thread(kind, input)
            .is_some_and(|t| in_event_loop_wait(&t.frames) || in_sleep_after_a_frame(&t.frames))
}

/// The window thread waits in winit's event loop (`wait_for_messages`) with nothing of a frame
/// above it: the first Rust function on the stack is that wait, only the system's calls above
/// it. On Windows a frame runs inside the same wait (the window's messages are handled from it),
/// so the wait deep under a frame's own code is no sign the frame ended.
fn in_event_loop_wait(frames: &[Frame]) -> bool {
    frames
        .iter()
        .filter_map(|f| f.function.as_deref())
        .find(|n| trim_function(n).contains("::"))
        .is_some_and(|n| n.contains("wait_for_messages"))
}

/// The window thread in eframe's pause after a frame of a hidden or minimized window
/// (`sleep_if_invisible_or_minimized`, 10 ms, which release builds fold into eframe's
/// `run_ui_and_paint`): it comes after the app's logic and UI have returned, so the frame had
/// ended. Freezes reported just after the computer woke had their dump taken there, seconds after
/// they were seen, and their stacks said nothing of what held the window (Mister Download
/// Manager #574, #613).
fn in_sleep_after_a_frame(frames: &[Frame]) -> bool {
    // Rust's own frames: the system's below them (ntdll) carry no path.
    let mut named = frames
        .iter()
        .filter_map(|f| f.function.as_deref())
        .map(trim_function)
        .filter(|n| n.contains("::"));
    let Some(sleep) = named.next() else {
        return false;
    };
    if !(sleep.starts_with("std::thread") && sleep.ends_with("sleep")) {
        return false;
    }
    named.next().is_some_and(|caller| {
        caller.starts_with("eframe::native::")
            && (caller.ends_with("sleep_if_invisible_or_minimized")
                || caller.ends_with("run_ui_and_paint"))
    })
}

/// The first frame in the program's own code, past the system, Rust's standard library, locks,
/// panics and the crash reporter itself: a function of the program's own crates first (named as
/// its main module, the dump's first: "mistercleaner", or Mister Cleaner's `mcl_*` crates), else
/// of any crate linked into it (egui, winit…).
fn first_own_frame(frames: &[Frame], main_module: Option<&str>) -> Option<String> {
    let own_crate = main_module
        .map(|m| m.split('.').next().unwrap_or(m).replace('-', "_"))
        .unwrap_or_else(|| "mistercleaner".to_owned());
    let paths: Vec<String> = frames
        .iter()
        .filter(|f| main_module.is_none_or(|m| f.module.as_deref() == Some(m)))
        .filter_map(|f| f.function.as_deref())
        .map(trim_function)
        .filter(|p| is_code(p))
        .collect();
    let crate_of = |p: &str| p.split("::").next().unwrap_or("").to_owned();
    paths
        .iter()
        .find(|p| {
            let c = crate_of(p);
            c == own_crate || (c.starts_with("mcl_") && c != "mcl_crash")
        })
        .or_else(|| paths.first())
        .cloned()
}

/// A Rust function path outside the machinery (not a C symbol, not std, locks or panics).
fn is_code(path: &str) -> bool {
    let machinery = [
        "std::",
        "core::",
        "alloc::",
        "parking_lot",
        "lock_api",
        "mcl_crash::",
        "crash_handler",
        "minidumper",
        "backtrace",
        "__rust",
        "rust_begin",
        "rust_panic",
    ];
    path.contains("::") && !machinery.iter().any(|m| path.starts_with(m))
}

/// A function name without its generic arguments and closure numbers, so the same place reads
/// the same in every build.
fn trim_function(f: &str) -> String {
    // Its parameters too ("crashy::frozen(std::sync::Mutex<…>*)": Windows' symbols carry them).
    let f = f.split('(').next().unwrap_or(f);
    let f = f.trim_start_matches(['<', '&']);
    let mut out = String::new();
    let mut depth = 0;
    for c in f.chars() {
        match c {
            '<' => depth += 1,
            '>' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.split("::{{closure}}")
        .next()
        .unwrap_or(&out)
        .trim_end_matches("::")
        .to_owned()
}

fn strip_column(location: &str) -> String {
    // "src/a.rs:12:5" → "src/a.rs:12"
    match location.rsplit_once(':') {
        Some((head, col)) if col.chars().all(|c| c.is_ascii_digit()) && head.contains(':') => {
            head.to_owned()
        }
        _ => location.to_owned(),
    }
}

fn thread_title(t: &Thread) -> String {
    match &t.name {
        Some(n) => format!("{n} ({})", t.id),
        None => t.id.to_string(),
    }
}

fn write_frames(s: &mut String, frames: &[Frame], max: usize) {
    for (i, f) in frames.iter().take(max).enumerate() {
        write_frame(s, Some(i), f);
    }
    if frames.len() > max {
        let _ = writeln!(s, "     … {} more", frames.len() - max);
    }
}

/// One frame, with its number in the stack; none for a call the frame before was inlined into.
pub(crate) fn write_frame(s: &mut String, number: Option<usize>, f: &Frame) {
    match number {
        Some(i) => _ = write!(s, "{i:>3}: "),
        None => s.push_str("     "),
    }
    match &f.function {
        Some(func) => {
            let _ = write!(s, "{func}");
            if let Some(file) = &f.file {
                let _ = write!(
                    s,
                    "\n       at {}:{}",
                    short_path(file),
                    f.line.unwrap_or(0)
                );
            }
            let _ = writeln!(s);
        }
        None => {
            let module = f.module.as_deref().unwrap_or("?");
            let _ = writeln!(s, "{module} + {:#x}", f.offset);
        }
    }
}

/// A source path from the folder that is known: `crates/app/src/app.rs` rather than the build
/// machine's checkout, `library/std/src/…` for the standard library, a crate's own path under the
/// cargo registry. Of any other path the file's name only: its folders are the build machine's,
/// and can name a person.
fn short_path(p: &str) -> String {
    let p = p.replace('\\', "/");
    for mark in ["registry/src/", "git/checkouts/", "library/", "crates/"] {
        // The last one: the folders before it can have such a name too.
        for (i, _) in p.rmatch_indices(mark) {
            let starts = i == 0 || p.as_bytes()[i - 1] == b'/';
            let rest: Vec<&str> = p[i + mark.len()..].split('/').collect();
            if starts && is_known(mark, &rest) {
                return p[i..].to_owned();
            }
        }
    }
    p.rsplit('/').next().unwrap_or_default().to_owned()
}

/// Whether what follows `mark` in a source path shows that it is that folder, not another one of
/// the same name.
fn is_known(mark: &str, rest: &[&str]) -> bool {
    match (mark, rest) {
        ("registry/src/", [index, _, ..]) => index.starts_with("index.crates.io-"),
        ("git/checkouts/", [_, commit, _, ..]) => {
            commit.len() >= 7 && commit.bytes().all(|b| b.is_ascii_hexdigit())
        }
        ("library/", [name, _, ..]) => RUST.contains(name),
        ("crates/", [_, "src" | "tests" | "examples" | "benches", _, ..] | [_, "build.rs"]) => true,
        _ => false,
    }
}

/// The standard library's crates, as its sources' folders are called.
const RUST: &[&str] = &[
    "alloc",
    "backtrace",
    "compiler-builtins",
    "core",
    "panic_abort",
    "panic_unwind",
    "portable-simd",
    "proc_macro",
    "std",
    "std_detect",
    "stdarch",
    "test",
    "unwind",
];

fn duration(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
pub(crate) mod tests;
