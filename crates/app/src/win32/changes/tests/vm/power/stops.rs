//! The moments the loop waits at so that a cut hits them: each lasts next to no time in the engine, and
//! the registry on the disk is then what the journal doesn't tell yet. A stop first writes the registry
//! to the disk where the engine hasn't, says its name in the log, and waits. The engine itself is
//! the one people get: only the test's calls around it wait.
//!
//! `MCL_CUT_STOP` names one stop to wait at until the end, the others then don't wait: for the test of
//! this program itself.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use super::*;

/// How long each stop lasts.
const WAIT: Duration = Duration::from_secs(2);

/// Half of the keys are gone, one of them in part.
const HALF_GONE: &str = "stop: a key removed in part, on the disk";
/// The engine has put its removals on the disk, and hasn't written "done".
const NOT_DONE: &str = "stop: removals on the disk, not yet called done";
/// Half of the keys are back, one of them in part.
const HALF_BACK: &str = "stop: a key put back in part, on the disk";
/// The engine has put its undo on the disk, and hasn't written "undone".
const NOT_UNDONE: &str = "stop: undo on the disk, not yet called undone";
/// A deletion for good has put the removals on the disk again, and hasn't written that it begins.
const NOT_DELETED: &str = "stop: removals on the disk, deletion not yet written down";

/// A deletion for good is in its second portion: it is written down as begun, and a part of its files is gone.
const HALF_DELETED: &str = "stop: deletion half made";
/// All is deleted and written down so, and the journal still has the old lines: its rewrite was held up.
const DELETED: &str = "stop: deleted, journal not yet rewritten";
/// The engine is in the middle of the rewrite: the new journal is being written beside the old one.
const REWRITING: &str = "stop: journal being rewritten";
/// The new journal is in its place.
const REWRITTEN: &str = "stop: journal rewritten";

/// The stop is at the deletion of this file, counted from the first: with the keys before them, 236 files
/// are in the first portion.
const HALF_WAY: usize = 260;

/// The clean is over, with values alone in it: the journal says "done", and nothing but the engine has
/// put them on the disk.
pub(super) const VALUES_DONE: &str = "stop: values changed and called done";

/// How many subkeys a key has while it is removed or put back in part.
const PART: usize = 5;

#[derive(Clone)]
pub(super) struct Stops {
    /// The key whose removal and return are halted in the middle.
    half: RegKey,
    /// The stop behind the engine's next flush.
    next: Rc<Cell<Option<&'static str>>>,
    /// Whether the loop has come to its rounds.
    on: Rc<Cell<bool>>,
    /// Waits only where a key is removed in part.
    half_only: bool,
    /// How many files the deletion under way has come to.
    deleted: Rc<Cell<usize>>,
}

impl Stops {
    pub(super) fn at(half: RegKey) -> Stops {
        Stops {
            half,
            next: Rc::default(),
            on: Rc::default(),
            half_only: false,
            deleted: Rc::default(),
        }
    }

    pub(super) fn half_only(self) -> Stops {
        Stops {
            half_only: true,
            ..self
        }
    }

    /// The rounds begin: from here on the loop waits.
    pub(super) fn begin(&self) {
        self.on.set(true);
    }

    /// The engine's next flush is that of a deletion for good.
    pub(super) fn deletion_begins(&self) {
        self.next.set(Some(NOT_DELETED));
        self.deleted.set(0);
    }

    /// The engine's rewrite of the journal in `dir` can't be made until this is over, as when the drive is
    /// full: the deletion ends without it.
    pub(super) fn hold_up_the_rewrite(dir: &Path) -> HeldUp {
        use std::os::windows::fs::OpenOptionsExt;
        let path = dir.join(NEW);
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        HeldUp(Some(file), path)
    }

    /// Makes `rewrite`, which rewrites the journal in `dir`, and halts this thread in the middle of it: as
    /// soon as the new journal shows up beside the old one, for as long as a stop lasts.
    pub(super) fn halted_in<T>(dir: &Path, rewrite: impl FnOnce() -> T) -> T {
        use std::os::windows::ffi::OsStrExt;
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
        };
        // SAFETY: asks for this thread's own number.
        let me = unsafe { GetCurrentThreadId() };
        let (path, over) = (dir.join(NEW), AtomicBool::new(false));
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // All it needs is made before: a halted thread may hold the heap's lock.
        let mut log = log();
        let (line, lasts) = (format!("  {REWRITING}\n"), how_long(REWRITING));
        std::thread::scope(|threads| {
            threads.spawn(|| {
                while !path.exists() {
                    if over.load(Ordering::Acquire) {
                        return;
                    }
                    std::hint::spin_loop();
                }
                // SAFETY: the thread that waits for this one at the end of the scope, so it is there; it
                // is let go again below, and its handle closed.
                unsafe {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, me);
                    if thread.is_null() {
                        return;
                    }
                    SuspendThread(thread);
                    let mut said = Ok(());
                    // Or it was quicker, and this is no stop.
                    if GetFileAttributesW(wide.as_ptr()) != INVALID_FILE_ATTRIBUTES {
                        said = log.write_all(line.as_bytes()).and_then(|()| log.sync_all());
                        std::thread::sleep(lasts);
                    }
                    ResumeThread(thread);
                    CloseHandle(thread);
                    said.unwrap();
                }
            });
            let made = rewrite();
            over.store(true, Ordering::Release);
            made
        })
    }

    /// The part of the halted key that its import makes first: its values, rule and class, and some of
    /// its subkeys, as Windows makes them one after the other.
    pub(super) fn half_import(&self) -> super::super::super::Half {
        let half = self.half.path.clone();
        Box::new(move |key, tree| {
            let mut part = is_at(&key.path, &half).then(|| tree.clone())?;
            part.subkeys.truncate(PART);
            Some(part)
        })
    }

    /// Called before (and after some of) the engine's calls to Windows.
    pub(super) fn before(&self, what: &str, path: &Path, log: &mut File) {
        if !self.on.get() {
            return;
        }
        let halted = is_at(&path.to_string_lossy(), &self.half.path);
        match what {
            "reg_delete_key" => {
                self.next.set((!self.half_only).then_some(NOT_DONE));
                if halted {
                    // The engine removes a key from its subkeys up.
                    let mut sys = Win32System::new();
                    for sub in 0..PART {
                        sys.reg_delete_key(&self.half.child(&format!("s{sub}")))
                            .unwrap();
                    }
                    sys.reg_flush(&self.half).unwrap();
                    wait(HALF_GONE, log);
                }
            }
            "reg_import_key" if !self.half_only => self.next.set(Some(NOT_UNDONE)),
            "reg_import_key is half made" => {
                Win32System::new().reg_flush(&self.half).unwrap();
                wait(HALF_BACK, log);
            }
            // The first flush after the last removal writes them all: a hive is written whole.
            "reg_flush is done" => {
                if let Some(stop) = self.next.take() {
                    wait(stop, log);
                }
            }
            "delete_tree" => {
                self.deleted.set(self.deleted.get() + 1);
                if self.deleted.get() == HALF_WAY {
                    wait(HALF_DELETED, log);
                }
            }
            _ => {}
        }
    }
}

/// Whether the engine means the key `own` with this path: one of the account's own it names from the
/// account's number on.
fn is_at(path: &str, own: &str) -> bool {
    path.to_lowercase().ends_with(&own.to_lowercase())
}

/// Where the engine writes the new journal, beside the old one.
pub(super) const NEW: &str = "journal.jsonl.new";

/// [`Stops::hold_up_the_rewrite`], until it is dropped.
pub(super) struct HeldUp(Option<File>, PathBuf);

impl Drop for HeldUp {
    fn drop(&mut self) {
        self.0 = None;
        let _ = std::fs::remove_file(&self.1);
    }
}

pub(super) fn wait(stop: &str, log: &mut File) {
    say(log, &format!("  {stop}"));
    std::thread::sleep(how_long(stop));
}

/// The deletion is written down, the rewrite of the journal held up; then it is made.
pub(super) fn deleted(log: &mut File) {
    wait(DELETED, log);
}

pub(super) fn rewritten(log: &mut File) {
    wait(REWRITTEN, log);
}

/// Whether the cut fell where a deletion for good was half made or over: then nothing of it is kept.
pub(super) fn all_goes(last_step: Option<&str>) -> bool {
    let stop = last_step.map(str::trim).unwrap_or_default();
    [HALF_DELETED, DELETED, REWRITING, REWRITTEN].contains(&stop)
}

fn how_long(stop: &str) -> Duration {
    match std::env::var("MCL_CUT_STOP") {
        Ok(only) if only == stop => Duration::from_secs(300),
        Ok(_) => Duration::ZERO,
        Err(_) => WAIT,
    }
}

/// The numbers of the keys that [`written_since`] writes into: one that went, the one that went in part,
/// and one that was planned and not touched yet.
const WRITTEN: [usize; 3] = [5, KEYS / 2, 25];

/// Between the cut and the engine's start, the keys' own program writes into three of them, if the cut
/// fell where one was removed in part. Whether it did.
pub(super) fn written_since(last_step: Option<&str>) -> bool {
    if last_step.map(str::trim) != Some(HALF_GONE) {
        return false;
    }
    let mut sys = Win32System::new();
    for i in WRITTEN {
        let newer = RegValue::sz("newer than the copy");
        sys.reg_set_value(&key(&format!("k{i}")), "number", &newer)
            .unwrap();
    }
    true
}

/// What the engine found, opening after the cut, of the changes to keys.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    applied: usize,
    partial: usize,
    not_applied: usize,
    undone: usize,
    not_undone: usize,
    unknown: usize,
    /// Those that the undo asked about, being put back in part.
    pub(super) back_in_part: usize,
}

impl Counts {
    pub(super) fn of(engine: &Engine<Probe>, found: &[(u64, u32, Found)]) -> Counts {
        let mut counts = Counts::default();
        for (batch, seq, found) in found {
            let step = &engine.batch(*batch).expect("its batch").steps[seq].step;
            if !matches!(step.change, Change::DeleteKey { .. }) {
                continue;
            }
            *match found {
                Found::Applied => &mut counts.applied,
                Found::Partial => &mut counts.partial,
                Found::NotApplied => &mut counts.not_applied,
                Found::Undone => &mut counts.undone,
                Found::NotUndone => &mut counts.not_undone,
                Found::Unknown(_) => &mut counts.unknown,
                Found::Purged => continue,
            } += 1;
        }
        counts
    }

    /// Says them in one line. A cut at a stop has to have left just what the stop is there for: a
    /// proof of nothing fails. `written`: [`written_since`], which the line says too. `half` is the number of the halted key, of `keys` in all; `changed`
    /// how many of the values were found as changed, of how many.
    pub(super) fn told(
        &self,
        last_step: Option<&str>,
        written: bool,
        half: usize,
        keys: usize,
        (changed, values): (usize, usize),
    ) {
        let stop = last_step.map(str::trim).filter(|l| l.starts_with("stop: "));
        println!(
            "keys: {} Applied, {} Partial, {} NotApplied, {} Undone, {} NotUndone, {} Unknown, {} put back in part | {}{}",
            self.applied,
            self.partial,
            self.not_applied,
            self.undone,
            self.not_undone,
            self.unknown,
            self.back_in_part,
            stop.unwrap_or("at no stop"),
            if written { " | written into since" } else { "" }
        );
        let none = Counts::default();
        // The clean goes through the keys upwards, the undo downwards, with the values first.
        let (expected, changed_there) = match stop {
            // Not one of the three is taken for half removed: a plain undo asks about each.
            Some(HALF_GONE) if written => (
                Counts {
                    applied: half - 1,
                    not_applied: keys - half - 2,
                    unknown: WRITTEN.len(),
                    back_in_part: WRITTEN.len(),
                    ..none
                },
                0,
            ),
            Some(HALF_GONE) => (
                Counts {
                    applied: half,
                    partial: 1,
                    not_applied: keys - half - 1,
                    // Its undo may or may not ask.
                    back_in_part: self.back_in_part,
                    ..none
                },
                0,
            ),
            // In `freed` the values come in the engine's second portion, not made yet.
            Some(NOT_DONE) => (
                Counts {
                    applied: keys,
                    ..none
                },
                if keys == KEYS { values } else { 0 },
            ),
            Some(HALF_BACK) => (
                Counts {
                    undone: keys - half - 1,
                    // What is back is as in its copy: the undo makes the rest, and asks nothing.
                    partial: 1,
                    not_undone: half,
                    ..none
                },
                0,
            ),
            Some(NOT_UNDONE) => (
                Counts {
                    undone: keys,
                    ..none
                },
                0,
            ),
            // All of it was written down as done long before.
            Some(NOT_DELETED | HALF_DELETED | DELETED | REWRITING | REWRITTEN | VALUES_DONE) => {
                (none, values)
            }
            Some(super::sets::ASKED | super::sets::BETWEEN) => (none, 0),
            Some(other) => panic!("{other} isn't a stop"),
            None => return,
        };
        assert_eq!(self, &expected, "not what this stop leaves");
        assert_eq!(changed, changed_there, "values as changed at this stop");
    }
}

/// This program in a process of its own, in `at` and below `own`: the loop, or the check.
fn program(test: &str, kind: &str, at: &Path, own: &RegKey) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut program = std::process::Command::new(std::env::current_exe().unwrap());
    program
        .arg("--exact")
        .arg(format!("win32::changes::tests::vm::power::{test}"))
        .args(["--include-ignored", "--nocapture"])
        .env("MCL_CUT_WORK", at.join("work"))
        .env("MCL_CUT_LOG", at.join("log"))
        .env("MCL_CUT_KIND", kind)
        .env("MCL_CUT_KEY", &own.path)
        .env_remove("MCL_CUT_SIDE")
        .stdin(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    program
}

/// The loop of `kind`, killed while it waits at `stop`; then `between`, then the check: whether it
/// passed, and its words.
fn killed_at(kind: &str, stop: &str, between: impl FnOnce(&RegKey)) -> (bool, String) {
    let dir = super::super::super::scratch();
    let own = super::super::super::TestKey::new();
    for folder in ["work", "log"] {
        std::fs::create_dir(dir.path().join(folder)).unwrap();
    }
    let said = File::create(dir.path().join("loop.txt")).unwrap();
    let mut child = program("vm_works_until_the_power_goes", kind, dir.path(), &own.0)
        .env("MCL_CUT_STOP", stop)
        .stdout(said.try_clone().unwrap())
        .stderr(said)
        .spawn()
        .unwrap();
    let steps = dir.path().join("log").join("steps.log");
    let there = || {
        let steps = std::fs::read_to_string(&steps).unwrap_or_default();
        steps.lines().last().map(str::trim) == Some(stop)
    };
    let begun = std::time::Instant::now();
    let mut reached = there();
    while !reached && begun.elapsed() < Duration::from_secs(240) {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        reached = there();
    }
    let _ = child.kill();
    child.wait().unwrap();
    let said = std::fs::read_to_string(dir.path().join("loop.txt")).unwrap();
    assert!(reached, "{kind} never came to its {stop}: {said}");
    between(&own.0);
    let check = program(
        "vm_nothing_is_lost_after_the_power_went",
        kind,
        dir.path(),
        &own.0,
    )
    .output()
    .unwrap();
    let words = [check.stdout, check.stderr].concat();
    (
        check.status.success(),
        String::from_utf8_lossy(&words).into_owned(),
    )
}

/// The loop and the check themselves, with a killed process in place of a power cut: every stop is
/// reached, leaves what it is there for, and is counted. (What the disk has after a real cut is asked
/// in a machine.)
#[test]
fn a_cut_at_each_stop_is_counted_and_all_comes_back() {
    let stops = [
        (
            "removal",
            HALF_GONE,
            "keys: 20 Applied, 1 Partial, 19 NotApplied,",
        ),
        ("removal", NOT_DONE, "keys: 40 Applied, 0 Partial,"),
        (
            "removal",
            HALF_BACK,
            "1 Partial, 0 NotApplied, 19 Undone, 20 NotUndone, 0 Unknown, 0 put back in part",
        ),
        ("removal", NOT_UNDONE, "40 Undone,"),
        (
            "written",
            HALF_GONE,
            "keys: 19 Applied, 0 Partial, 18 NotApplied, 0 Undone, 0 NotUndone, 3 Unknown, 3 put back",
        ),
        ("values", VALUES_DONE, "values as changed: 20, as before: 0"),
        (
            "sets",
            super::sets::ASKED,
            "of the set asked about, away: 0",
        ),
        (
            "sets",
            super::sets::BETWEEN,
            "of the set under way, away: 1",
        ),
        (
            "freed",
            HALF_GONE,
            "keys: 10 Applied, 1 Partial, 9 NotApplied,",
        ),
        ("freed", NOT_DONE, "keys: 20 Applied, 0 Partial,"),
        ("freed", NOT_DELETED, "deleted for good: 0, still kept: 3"),
        ("freed", HALF_DELETED, "deleted for good: 3"),
        ("freed", DELETED, "deleted for good: 3"),
        ("freed", REWRITING, "a new journal beside the old one: true"),
        ("freed", REWRITTEN, "deleted for good: 3"),
    ];
    for (kind, stop, counted) in stops {
        let (passed, words) = killed_at(kind, stop, |_| {});
        assert!(passed, "{kind}, {stop}: {words}");
        assert!(words.contains(&format!("kind: {kind}")), "{words}");
        assert!(words.contains(counted), "{kind}, {stop}: {words}");
        let ends = match kind {
            "written" => format!("| {stop} | written into since"),
            _ => format!("| {stop}\n"),
        };
        assert!(words.replace('\r', "").contains(&ends), "{words}");
    }
}

/// The check fails when a stop didn't leave what it is there for, and when a value is another
/// program's, before the engine opens.
#[test]
fn a_cut_that_proves_nothing_fails() {
    let (passed, words) = killed_at("removal", HALF_GONE, |own| {
        // As if the part of the removal had never reached the disk.
        make_key(KEYS / 2, &own.child(&format!("k{}", KEYS / 2)));
    });
    assert!(
        !passed && words.contains("not what this stop leaves"),
        "{words}"
    );
    let (passed, words) = killed_at("removal", NOT_DONE, |own| {
        let theirs = RegValue::sz("someone else");
        let mut sys = Win32System::new();
        sys.reg_set_value(&own.child("values"), "v0", &theirs)
            .unwrap();
    });
    let said = "value 0 is neither as before nor as changed";
    assert!(!passed && words.contains(said), "{words}");
    assert!(!words.contains("journal: opened"), "{words}");
}
