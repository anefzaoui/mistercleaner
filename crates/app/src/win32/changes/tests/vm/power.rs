//! What a power cut leaves: a program that cleans and undoes in a loop until its machine is switched
//! off from outside, and one that looks, after the next start, at every file and at the journal.
//!
//! `MCL_CUT_WORK` is an empty folder for its files and its engine, `MCL_CUT_LOG` a folder on another
//! disk, where each step is written and flushed before it is made. `MCL_CUT_KIND` says what the loop
//! does: `files` (many files go and come back), `emptied` (files are emptied in place and filled
//! again), `keys` (registry keys are removed and put back, values set and removed), `rewritten`
//! (small batches, cleared once they are undone, and their lines dropped from the journal by a rewrite,
//! while a larger batch stands that every rewrite has to keep), `removal` (keys as in `keys`, but in the
//! middle of each removal the loop writes the registry to the disk and waits: the keys gone so far are
//! really gone then, and no line says so yet), `freed` (each clean is deleted for
//! good while another one stands: `power/freed.rs`) or `sets` (files that belong together:
//! `power/sets.rs`; with `sets-new` the check makes a new database before the engine opens). After each undo of `keys` it
//! rests for some seconds: a cut then asks whether what the journal calls undone was on the disk.
//! Windows writes its registry to the disk whenever it likes. In every odd round of `keys` the loop does
//! it itself, between the cleaning and the undo, so that this moment is certain and not left to chance.
//! With `MCL_CUT_SIDE=person`
//! it is the person's own engine, not elevated: its folder lies in their profile then.
//!
//! ```text
//! <test binary> --exact win32::changes::tests::vm::power::vm_works_until_the_power_goes --include-ignored
//!   (the machine is switched off, started again)
//! <test binary> --exact win32::changes::tests::vm::power::vm_nothing_is_lost_after_the_power_went --include-ignored --nocapture
//! ```

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use mcl_changes::{
    BatchKind, BatchView, Change, Config, End, Engine, EngineError, HOLDING, JournalError,
    NamedValue, RegKey, RegRoot, RegTree, RegValue, Side, Status, SysError, System, UndoError,
    UndoOptions,
};

use super::super::super::Win32System;
use super::super::{Entry, Probe, rules, snapshot};
use super::elevated;

mod freed;
mod sets;

const FILES: usize = 300;
const KEYS: usize = 40;
const VALUES: usize = 20;
/// How long the loop waits after an undo of keys: long enough for a good part of the cuts to hit it,
/// short enough that Windows has mostly not yet written its registry to the disk by itself.
const REST: std::time::Duration = std::time::Duration::from_secs(3);

/// The step of `removal` that a cut has to hit.
const HALFWAY: &str = "  registry written in the middle of a removal";

/// Whether it is the person's own engine.
fn person() -> bool {
    std::env::var("MCL_CUT_SIDE").is_ok_and(|side| side == "person")
}

/// Runs as the account its engine is for: elevated, or the person's own rights.
fn right_account() {
    match person() {
        true => assert_eq!(
            super::super::super::super::is_elevated(),
            Some(false),
            "the person's engine runs with their own rights"
        ),
        false => elevated(),
    }
}

fn folder(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} isn't set")))
}

fn work() -> PathBuf {
    folder("MCL_CUT_WORK").join("work")
}

fn data() -> PathBuf {
    folder("MCL_CUT_WORK").join("data")
}

fn file(i: usize) -> PathBuf {
    work().join(format!("f{i}.tmp"))
}

/// What file `i` holds, told from its number alone.
fn content(i: usize) -> Vec<u8> {
    let mut bytes = format!("file {i}\n").into_bytes();
    bytes.resize(200 + i * 97 % 30_000, i as u8);
    bytes
}

/// The key `name` of the loop's own.
fn key(name: &str) -> RegKey {
    let root = match person() {
        true => RegRoot::CurrentUser,
        false => RegRoot::LocalMachine,
    };
    RegKey::new(root, &format!(r"Software\MisterCleanerCut\{name}"))
}

/// The keys to remove, each with ten more in it, and one whose values change.
fn make_keys() {
    let mut sys = Win32System::new();
    for i in 0..KEYS {
        make_key(i, &key(&format!("k{i}")));
    }
    for v in 0..VALUES {
        let value = RegValue::sz(&format!("before {v}"));
        sys.reg_set_value(&key("values"), &format!("v{v}"), &value)
            .unwrap();
    }
    sys.reg_flush(&key("values")).unwrap();
}

/// The key `i`, with what is in it.
fn make_key(i: usize, top: &RegKey) {
    let mut sys = Win32System::new();
    let mut set = |key: &RegKey, name: &str, value: String| {
        sys.reg_set_value(key, name, &RegValue::sz(&value)).unwrap();
    };
    set(top, "number", i.to_string());
    for sub in 0..10 {
        let text = format!("{i}.{sub} ").repeat(20 + i);
        set(&top.child(&format!("s{sub}")), "text", text);
    }
}

/// What the loop does with them: every key goes, half of the values are set, half are removed.
fn key_changes() -> Vec<Change> {
    let mut all: Vec<Change> = (0..KEYS)
        .map(|i| Change::DeleteKey {
            key: key(&format!("k{i}")),
        })
        .collect();
    for v in 0..VALUES {
        let (key, name) = (key("values"), format!("v{v}"));
        all.push(match v % 2 {
            0 => Change::SetValue {
                key,
                name,
                value: RegValue::sz("after"),
            },
            _ => Change::DeleteValue { key, name },
        });
    }
    all
}

/// A key as it is now, its values and subkeys in the order of their names.
fn tree(name: &str) -> Option<RegTree> {
    let tree = Win32System::new().reg_export_key(&key(name)).unwrap();
    tree.map(sorted)
}

fn sorted(mut tree: RegTree) -> RegTree {
    tree.values.sort_by(|a, b| a.name.cmp(&b.name));
    tree.subkeys = tree.subkeys.into_iter().map(sorted).collect();
    tree.subkeys.sort_by(|a, b| a.name.cmp(&b.name));
    tree
}

/// Every key of the loop, the one with the values last.
fn all_keys() -> Vec<Option<RegTree>> {
    let names = (0..KEYS).map(|i| format!("k{i}"));
    names
        .chain(["values".to_owned()])
        .map(|n| tree(&n))
        .collect()
}

fn config() -> Config {
    let side = match person() {
        true => Side::Person {
            places: vec![work()],
            personal: Vec::new(),
        },
        false => Side::Windows,
    };
    Config {
        side,
        dir: data().join("Mister Cleaner").join("changes"),
        protected_paths: vec![data()],
        protected_keys: Vec::new(),
    }
}

fn system() -> Probe {
    Probe::new(match person() {
        true => Win32System::new(),
        false => Win32System::with_rules(rules(&data())),
    })
}

/// A line that is on the other disk before the step it names is made.
fn say(log: &mut File, line: &str) {
    writeln!(log, "{line}")
        .and_then(|()| log.sync_all())
        .unwrap();
}

fn log() -> File {
    let path = folder("MCL_CUT_LOG").join("steps.log");
    let mut options = OpenOptions::new();
    options.create(true).append(true).open(path).unwrap()
}

/// The files as they are now, without the folder itself (its write time moves).
fn state() -> Vec<Entry> {
    let mut all = snapshot(&Win32System::new(), &work());
    all.retain(|e| !e.0.as_os_str().is_empty());
    all
}

/// The state without the contents (told from the names): what the first start writes down.
fn described(state: &[Entry]) -> String {
    let line = |e: &Entry| format!("{} {} {} {}\n", e.0.display(), e.2, e.3, e.4);
    state.iter().map(line).collect()
}

fn yes(_: &SysError) -> bool {
    true
}

#[test]
#[ignore = "works until its machine is switched off: test machines only"]
fn vm_works_until_the_power_goes() {
    right_account();
    let kind = std::env::var("MCL_CUT_KIND").expect("MCL_CUT_KIND");
    match kind.as_str() {
        "freed" => return freed::work(),
        "sets" | "sets-new" => return sets::work(),
        _ => {}
    }
    let before = folder("MCL_CUT_LOG").join("before.txt");
    if !before.exists() {
        std::fs::create_dir_all(data()).unwrap();
        std::fs::create_dir_all(work()).unwrap();
        for i in 0..FILES {
            let mut f = File::create(file(i)).unwrap();
            f.write_all(&content(i)).unwrap();
            f.sync_all().unwrap();
        }
        make_keys();
        let mut f = File::create(folder("MCL_CUT_LOG").join("keys.json")).unwrap();
        f.write_all(&serde_json::to_vec(&all_keys()).unwrap())
            .unwrap();
        f.sync_all().unwrap();
        let mut f = File::create(&before).unwrap();
        f.write_all(described(&state()).as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    let mut system = system();
    let mut steps = log();
    let halfway = kind == "removal";
    let mut removed = 0;
    system.hook = Some(Box::new(move |what, path| {
        if halfway && what == "reg_delete_key" {
            if removed % KEYS == KEYS / 2 {
                Win32System::new().reg_flush(&key("values")).unwrap();
                say(&mut steps, HALFWAY);
                std::thread::sleep(REST);
            }
            removed += 1;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        say(&mut steps, &format!("  {what} {name}"));
    }));
    let mut engine = Engine::open(system, config()).expect("engine opens").0;
    let mut log = log();
    let root = work();
    let clean = |i: usize| Change::Clean {
        path: file(i),
        root: root.clone(),
    };
    let changes: Vec<Change> = match kind.as_str() {
        "files" => (0..FILES).map(clean).collect(),
        "emptied" => (0..20)
            .map(|i| Change::Truncate {
                path: file(FILES - 1 - i),
                root: None,
            })
            .collect(),
        "keys" | "removal" => key_changes(),
        "rewritten" => (0..3).map(clean).collect(),
        other => panic!("{other} isn't a kind"),
    };
    let journal = config().dir.join("journal.jsonl");
    let size = || std::fs::metadata(&journal).expect("the journal").len();
    let mut dropped = 0;
    if kind == "rewritten" {
        // What a rewrite must not lose. Of another kind, so the clearing below leaves it alone.
        say(&mut log, "round 0: standing");
        let kept = (3..253).map(clean).collect();
        let preview = engine.preview("Kept", kept).made_by(BatchKind::Tweak);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert!(report.done.len() > 200, "{report:?}");
        let batch = report.batch.expect("a batch");
        say(&mut log, &format!("  batch {batch} made"));
    }
    for round in 1.. {
        say(&mut log, &format!("round {round}: clean"));
        let preview = engine.preview("Test", changes.clone());
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        // The machine's virus scanner may have one open for a moment: it stays, whole.
        assert_eq!(
            report.done.len() + report.left.len(),
            changes.len(),
            "{report:?}"
        );
        let made = report.done.len();
        let batch = report.batch.expect("a batch");
        // On the disk of the log before its undo: the check asks whether the journal still knows it.
        say(&mut log, &format!("  batch {batch} made"));
        if kind == "keys" && round % 2 == 1 {
            // The removals reach the disk here, as Windows may write them at any moment: an undo that
            // stays in memory only is then lost by a cut. Every other round leaves it to Windows, or
            // this would hide removals the engine itself never put on the disk.
            Win32System::new().reg_flush(&key("values")).unwrap();
            say(&mut log, "  registry written by the loop");
        }
        say(&mut log, &format!("round {round}: undo ({made} made)"));
        let undo = engine.undo_batch(batch, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
        if kind == "keys" {
            say(&mut log, &format!("round {round}: rest"));
            std::thread::sleep(REST);
        }
        if kind == "rewritten" {
            // A clean put back leaves the journal only once its empty folder is gone: the end of its
            // days does that.
            say(&mut log, &format!("round {round}: clearing"));
            // A day more, so a clock set back after the start doesn't matter. All of it is back:
            // nothing may be left to delete.
            let until = std::time::SystemTime::now() + std::time::Duration::from_secs(24 * 3600);
            let cleared = engine.purge(BatchKind::Other, until).expect("purge");
            assert!(cleared.purged.is_empty(), "{cleared:?}");
        }
        // The newest batch stays: from the second round on, one is dropped.
        if kind == "rewritten" || round % 20 == 0 {
            let before = size();
            say(&mut log, &format!("round {round}: rewrite"));
            let now = engine.compact().expect("compact");
            dropped += now;
            let line = format!("  journal: {now} dropped, {before} to {} bytes", size());
            say(&mut log, &line);
            assert!(now == 0 || size() < before, "{line}");
            // Else the cuts in this kind would test no rewrite at all.
            assert!(
                kind != "rewritten" || round < 20 || dropped > 0,
                "nothing left the journal"
            );
        }
    }
}

/// Every file and key is in its place whole or held whole, at once after the start and before the engine
/// opens; then what the journal still says is undone, and everything is as it was before the loop.
#[test]
#[ignore = "looks at what a power cut left: test machines only"]
fn vm_nothing_is_lost_after_the_power_went() {
    right_account();
    let steps = std::fs::read(folder("MCL_CUT_LOG").join("steps.log")).unwrap();
    let steps = String::from_utf8_lossy(&steps);
    let phase = steps.lines().rfind(|l| l.starts_with("round"));
    println!(
        "cut in: {} | last step: {}",
        phase.unwrap_or("nothing"),
        steps.lines().last().unwrap_or("nothing").trim()
    );
    let made = steps.lines().rev().find_map(|l| {
        let (_, made) = l.strip_prefix("round")?.split_once('(')?;
        made.strip_suffix(" made)")?.parse::<usize>().ok()
    });
    println!(
        "moved or removed in the last clean: {}",
        made.unwrap_or_default()
    );
    let rewrites = || {
        steps
            .lines()
            .filter(|l| l.starts_with("  journal: ") && !l.contains(": 0 dropped"))
    };
    println!(
        "rewrites that made the journal smaller: {}, the last:{}",
        rewrites().count(),
        rewrites().next_back().unwrap_or(" none")
    );
    match std::env::var("MCL_CUT_KIND").as_deref() {
        Ok("freed") => return freed::check(&steps),
        Ok(kind @ ("sets" | "sets-new")) => return sets::check(&steps, kind == "sets-new"),
        _ => {}
    }
    let holding = config().dir.join(HOLDING);
    let held = contents_below(&holding);
    let (mut away, mut lost) = (0, Vec::new());
    for i in 0..FILES {
        let whole = content(i);
        if std::fs::read(file(i)).is_ok_and(|c| c == whole) {
            continue;
        }
        away += 1;
        if !held.contains(&whole) {
            lost.push(i);
        }
    }
    let keys: Vec<Option<RegTree>> =
        serde_json::from_slice(&std::fs::read(folder("MCL_CUT_LOG").join("keys.json")).unwrap())
            .unwrap();
    // A key's saved copy is its export; what isn't one can't be read as one.
    let saved: Vec<RegTree> = held
        .iter()
        .filter_map(|bytes| serde_json::from_slice(bytes).ok())
        .map(sorted)
        .collect();
    let (mut keys_away, mut keys_lost) = (0, Vec::new());
    for (i, before) in keys.iter().take(KEYS).enumerate() {
        let before = before.as_ref().expect("a key");
        if tree(&format!("k{i}")).as_ref() == Some(before) {
            continue;
        }
        keys_away += 1;
        if !saved.contains(before) {
            keys_lost.push(i);
        }
    }
    println!(
        "in their place: {}, held: {} ({away} files, {keys_away} keys)",
        FILES + KEYS - away - keys_away,
        away + keys_away
    );
    assert!(lost.is_empty(), "neither in their place nor held: {lost:?}");
    assert!(
        keys_lost.is_empty(),
        "keys neither in their place nor saved: {keys_lost:?}"
    );
    let (mut engine, cut) = open_after_the_cut();
    // A journal that is gone or empty opens as a new one, and everything in its place would look right.
    // The newest batch always stays in it.
    let last = steps.lines().rev().find_map(|l| {
        let made = l.strip_prefix("  batch ")?.strip_suffix(" made")?;
        made.parse::<u64>().ok()
    });
    if let Some(last) = last {
        assert!(
            engine.batch(last).is_some(),
            "the journal doesn't know batch {last}"
        );
        println!("the journal knows batch {last}");
    }
    undo_what_stands(&mut engine, &cut, &holding, &keys);
    let now = state();
    for entry in &now {
        let i = number(&entry.0);
        assert_eq!(Some(&entry.1), i.map(content).as_ref(), "{:?}", entry.0);
    }
    let before = std::fs::read_to_string(folder("MCL_CUT_LOG").join("before.txt")).unwrap();
    assert_eq!(described(&now), before);
    assert_eq!(all_keys(), keys);
    nothing_unexplained(&engine, &holding, &keys, &all_keys());
    println!("all {} files are as they were", now.len());
}

/// The engine as its next start finds it, and the changes the cut fell into: the journal had their
/// beginning, not their end.
fn open_after_the_cut() -> (Engine<Probe>, Vec<(u64, u32)>) {
    match Engine::open(system(), config()) {
        Ok((engine, recovery)) => {
            println!("journal: opened, settled: {:?}", recovery.found);
            let cut: Vec<(u64, u32)> = recovery.found.iter().map(|(b, s, _)| (*b, *s)).collect();
            (engine, cut)
        }
        // Nothing may be lost here either, but a cut must not damage what was flushed.
        Err(EngineError::Journal(JournalError::Corrupt { line })) => {
            panic!("the cut damaged the journal at line {line}")
        }
        Err(e) => panic!("{e}"),
    }
}

/// Undoes everything that still can be, the newest first; what it undid.
fn undo_what_stands(
    engine: &mut Engine<Probe>,
    cut: &[(u64, u32)],
    holding: &Path,
    keys: &[Option<RegTree>],
) -> Vec<Change> {
    let open: Vec<(u64, u32, Change)> = engine
        .batches()
        .flat_map(|b| b.steps.values().map(move |s| (b.id, s)))
        .filter(|(_, s)| {
            !matches!(
                s.status,
                Status::Undone | Status::Purged | Status::Failed { partial: false }
            )
        })
        .map(|(batch, s)| (batch, s.seq, s.step.change.clone()))
        .collect();
    println!("to undo: {}", open.len());
    for (batch, seq, change) in open.iter().rev() {
        let (batch, seq) = (*batch, *seq);
        let r = match engine.undo_change(batch, seq, UndoOptions::default()) {
            // Cut in the middle of putting it back: the engine can't tell that from another
            // program's change, and asks before it writes over it. Nothing is lost as long as what
            // was there before is still held whole; then it is told to. Only for a change that the
            // cut hit: behind a "done" it would be a fault.
            Err(UndoError::Drifted(why))
                if cut.contains(&(batch, seq)) && whole_in(change, holding, keys) =>
            {
                println!("put back in part, still held whole: change {seq} ({why})");
                engine.undo_change(batch, seq, UndoOptions { force: true })
            }
            r => r,
        };
        r.unwrap_or_else(|e| panic!("change {seq} of batch {batch}: {e}"));
    }
    open.into_iter().map(|(_, _, change)| change).collect()
}

/// What no line of the journal tells of is only what a cut between two steps can leave.
fn nothing_unexplained(
    engine: &Engine<Probe>,
    holding: &Path,
    keys: &[Option<RegTree>],
    now: &[Option<RegTree>],
) {
    let mut copies: BTreeMap<u64, usize> = BTreeMap::new();
    for (batch, item) in engine.stray_items() {
        let name = item.file_name().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(&item).unwrap();
        let view = engine.batch(batch).expect("a batch the journal knows");
        let last = last_known(view);
        explained(&name, &bytes, view.end.as_ref(), last, keys, now)
            .unwrap_or_else(|why| panic!("left over: {name} of batch {batch}: {why}"));
        *copies.entry(batch).or_default() += 1;
    }
    println!("saved copies of keys that no line tells of, by batch: {copies:?}");
    // A batch's folder is made just before its first line, so a cut can leave it empty. Something in
    // one that no batch owns means that lines were lost.
    let unowned: Vec<u64> = engine
        .orphaned()
        .into_iter()
        .filter(|b| !contents_below(&holding.join(format!("b{b}"))).is_empty())
        .collect();
    assert!(unowned.is_empty(), "held for no batch: {unowned:?}");
}

/// The highest number the journal knows of a batch's changes.
fn last_known(batch: &BatchView) -> u32 {
    let made = batch.steps.keys().next_back().copied().unwrap_or(0);
    let skipped = batch.skipped.iter().map(|(seq, _)| *seq).max().unwrap_or(0);
    made.max(skipped)
}

/// Whether a cut explains this file in the folder of a batch, which none of its lines tells of. Keys
/// are saved first, then the journal gets their lines, and only then is any removed: a cut before the
/// lines leaves copies numbered behind the last line, of a batch that was cut, and every key is as it
/// was. Anything else is a fault, such as the line of a removal that got lost.
fn explained(
    name: &str,
    bytes: &[u8],
    end: Option<&End>,
    last: u32,
    before: &[Option<RegTree>],
    now: &[Option<RegTree>],
) -> Result<(), &'static str> {
    if end != Some(&End::Interrupted) {
        return Err("its batch wasn't cut");
    }
    // The last one may still have the name it has while it is written.
    let (seq, whole) = match (
        name.strip_suffix(".key.json"),
        name.strip_suffix(".key.tmp"),
    ) {
        (Some(seq), _) => (seq, true),
        (_, Some(seq)) => (seq, false),
        _ => return Err("not the saved copy of a key"),
    };
    let seq: u32 = seq.parse().map_err(|_| "not a change's number")?;
    if seq <= last {
        return Err("the journal knows later changes: its line was lost");
    }
    // Change 1 is the first key.
    let at = (seq as usize).checked_sub(1).filter(|i| *i < KEYS);
    let key = at.and_then(|i| before.get(i)?.as_ref());
    let key = key.ok_or("no key has this number")?;
    if at.and_then(|i| now.get(i)?.as_ref()) != Some(key) {
        return Err("its key isn't as it was");
    }
    let saved = serde_json::from_slice(bytes).ok().map(sorted);
    if whole && saved.as_ref() != Some(key) {
        return Err("not a whole copy of its key");
    }
    Ok(())
}

#[test]
fn only_what_a_cut_explains_may_be_left_over() {
    let key = |i: usize| {
        Some(RegTree {
            name: format!("k{i}"),
            values: vec![NamedValue {
                name: "number".to_owned(),
                value: RegValue::sz(&i.to_string()),
            }],
            ..RegTree::default()
        })
    };
    let before: Vec<Option<RegTree>> = (0..=KEYS).map(key).collect();
    let copy = |i: usize| serde_json::to_vec(&before[i]).unwrap();
    let cut = Some(&End::Interrupted);
    let ask = |name: &str, bytes: &[u8], end, last, now: &[Option<RegTree>]| {
        explained(name, bytes, end, last, &before, now)
    };
    // Keys were just saved, and the cut came before the first line, or between two lines.
    assert_eq!(ask("1.key.json", &copy(0), cut, 0, &before), Ok(()));
    assert_eq!(ask("9.key.json", &copy(8), cut, 8, &before), Ok(()));
    assert_eq!(ask("9.key.tmp", b"", cut, 8, &before), Ok(()));

    // The batch came to its end, or has none: no cut fell into it.
    for end in [Some(&End::Complete), Some(&End::Stopped), None] {
        assert!(ask("9.key.json", &copy(8), end, 8, &before).is_err());
        assert!(ask("9.key.tmp", b"", end, 8, &before).is_err());
    }
    // A line further on is there, so this one's was too.
    assert!(ask("8.key.json", &copy(7), cut, 8, &before).is_err());
    assert!(ask("8.key.tmp", b"", cut, 9, &before).is_err());
    // Its key is gone, or has another value.
    for other in [None, key(99)] {
        let mut now = before.clone();
        now[8] = other;
        assert!(ask("9.key.json", &copy(8), cut, 8, &now).is_err());
        assert!(ask("9.key.tmp", b"", cut, 8, &now).is_err());
    }
    // Not a whole copy, another key's, a number no key has, or something else.
    assert!(ask("9.key.json", &copy(8)[..9], cut, 8, &before).is_err());
    assert!(ask("9.key.json", &copy(7), cut, 8, &before).is_err());
    assert!(ask("41.key.json", &copy(40), cut, 8, &before).is_err());
    assert!(ask("0.key.json", &copy(0), cut, 0, &before).is_err());
    for name in ["9", "9.key", "x.key.json", ".key.json", "9.key.json.old"] {
        assert!(ask(name, &copy(8), cut, 8, &before).is_err(), "{name}");
    }
}

/// Whether what a change emptied or removed is held whole, told from the loop's own numbers.
fn whole_in(change: &Change, holding: &Path, keys: &[Option<RegTree>]) -> bool {
    let held = contents_below(holding);
    match change {
        Change::Truncate { path, .. } | Change::Clean { path, .. } => path
            .file_name()
            .and_then(|n| number(Path::new(n)))
            .is_some_and(|i| held.contains(&content(i))),
        Change::DeleteKey { key } => {
            let i = key
                .path
                .rsplit_once(r"\k")
                .and_then(|(_, n)| n.parse().ok());
            let before = i.and_then(|i: usize| keys.get(i)?.as_ref());
            held.iter()
                .filter_map(|bytes| serde_json::from_slice(bytes).ok())
                .any(|saved: RegTree| Some(&sorted(saved)) == before)
        }
        _ => false,
    }
}

/// The number in a file's name.
fn number(name: &Path) -> Option<usize> {
    let name = name.to_str()?;
    name.strip_prefix('f')?.strip_suffix(".tmp")?.parse().ok()
}

/// What every file below `dir` holds.
fn contents_below(dir: &Path) -> std::collections::HashSet<Vec<u8>> {
    let mut found = std::collections::HashSet::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else {
                found.insert(std::fs::read(&path).unwrap());
            }
        }
    }
    found
}
