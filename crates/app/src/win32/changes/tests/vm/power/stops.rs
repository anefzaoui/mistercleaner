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
}

impl Stops {
    pub(super) fn at(half: RegKey) -> Stops {
        Stops {
            half,
            next: Rc::default(),
            on: Rc::default(),
            half_only: false,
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
    }

    /// The part of the halted key that its import makes first: its values, rule and class, and some of
    /// its subkeys, as Windows makes them one after the other.
    pub(super) fn half_import(&self) -> Box<dyn Fn(&RegKey, &RegTree) -> Option<RegTree>> {
        let half = self.half.clone();
        Box::new(move |key, tree| {
            let mut part = (*key == half).then(|| tree.clone())?;
            part.subkeys.truncate(PART);
            Some(part)
        })
    }

    /// Called before (and after some of) the engine's calls to Windows.
    pub(super) fn before(&self, what: &str, path: &Path, log: &mut File) {
        if !self.on.get() {
            return;
        }
        let halted = path == Path::new(&self.half.path);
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
            _ => {}
        }
    }
}

pub(super) fn wait(stop: &str, log: &mut File) {
    say(log, &format!("  {stop}"));
    std::thread::sleep(match std::env::var("MCL_CUT_STOP") {
        Ok(only) if only == stop => Duration::from_secs(300),
        Ok(_) => Duration::ZERO,
        Err(_) => WAIT,
    });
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
    /// proof of nothing fails. `written`: [`written_since`]. `half` is the number of the halted key, of `keys` in all; `changed`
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
            "keys: {} Applied, {} Partial, {} NotApplied, {} Undone, {} NotUndone, {} Unknown, {} put back in part | {}",
            self.applied,
            self.partial,
            self.not_applied,
            self.undone,
            self.not_undone,
            self.unknown,
            self.back_in_part,
            stop.unwrap_or("at no stop")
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
                    unknown: 1,
                    not_undone: half,
                    back_in_part: 1,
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
            Some(NOT_DELETED | VALUES_DONE) => (none, values),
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
            "19 Undone, 20 NotUndone, 1 Unknown, 1 put back in part",
        ),
        ("removal", NOT_UNDONE, "40 Undone,"),
        (
            "written",
            HALF_GONE,
            "keys: 19 Applied, 0 Partial, 18 NotApplied, 0 Undone, 0 NotUndone, 3 Unknown, 3 put back",
        ),
        ("values", VALUES_DONE, "values as changed: 20, as before: 0"),
        (
            "freed",
            HALF_GONE,
            "keys: 10 Applied, 1 Partial, 9 NotApplied,",
        ),
        ("freed", NOT_DONE, "keys: 20 Applied, 0 Partial,"),
        ("freed", NOT_DELETED, "deleted for good: 0, still kept: 3"),
    ];
    for (kind, stop, counted) in stops {
        let (passed, words) = killed_at(kind, stop, |_| {});
        assert!(passed, "{kind}, {stop}: {words}");
        assert!(words.contains(counted), "{kind}, {stop}: {words}");
        assert!(words.contains(&format!("| {stop}")), "{words}");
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
