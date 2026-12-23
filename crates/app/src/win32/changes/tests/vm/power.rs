//! What a power cut leaves: a program that cleans and undoes in a loop until its machine is switched
//! off from outside, and one that looks, after the next start, at every file and at the journal.
//!
//! `MCL_CUT_WORK` is an empty folder for its files and its engine, `MCL_CUT_LOG` a folder on another
//! disk, where each step is written and flushed before it is made. `MCL_CUT_KIND` says what the loop
//! does: `files` (many files go and come back), `emptied` (files are emptied in place and filled
//! again) or `rewritten` (small batches, their lines dropped from the journal by a rewrite).
//!
//! ```text
//! <test binary> --exact win32::changes::tests::vm::power::vm_works_until_the_power_goes --include-ignored
//!   (the machine is switched off, started again)
//! <test binary> --exact win32::changes::tests::vm::power::vm_nothing_is_lost_after_the_power_went --include-ignored --nocapture
//! ```

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use mcl_changes::{
    Change, Config, Engine, EngineError, HOLDING, JournalError, Side, Status, SysError, UndoOptions,
};

use super::super::super::Win32System;
use super::super::{Entry, Probe, rules, snapshot};
use super::elevated;

const FILES: usize = 300;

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

fn config() -> Config {
    Config {
        side: Side::Windows,
        dir: data().join("Mister Cleaner").join("changes"),
        protected_paths: vec![data()],
        protected_keys: Vec::new(),
    }
}

fn system() -> Probe {
    Probe::new(Win32System::with_rules(rules(&data())))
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
    elevated();
    let kind = std::env::var("MCL_CUT_KIND").expect("MCL_CUT_KIND");
    let before = folder("MCL_CUT_LOG").join("before.txt");
    if !before.exists() {
        std::fs::create_dir_all(data()).unwrap();
        std::fs::create_dir_all(work()).unwrap();
        for i in 0..FILES {
            let mut f = File::create(file(i)).unwrap();
            f.write_all(&content(i)).unwrap();
            f.sync_all().unwrap();
        }
        let mut f = File::create(&before).unwrap();
        f.write_all(described(&state()).as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    let mut system = system();
    let mut steps = log();
    system.hook = Some(Box::new(move |what, path| {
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
        "rewritten" => (0..3).map(clean).collect(),
        other => panic!("{other} isn't a kind"),
    };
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
        say(&mut log, &format!("round {round}: undo"));
        let batch = report.batch.expect("a batch");
        let undo = engine.undo_batch(batch, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
        // The newest batch stays: from the second round on, one is dropped.
        if kind == "rewritten" || round % 20 == 0 {
            say(&mut log, &format!("round {round}: rewrite"));
            engine.compact().expect("compact");
        }
    }
}

/// Every file is in its place whole or held whole, at once after the start and before the engine
/// opens; then what the journal still says is undone, and everything is as it was before the loop.
#[test]
#[ignore = "looks at what a power cut left: test machines only"]
fn vm_nothing_is_lost_after_the_power_went() {
    elevated();
    let steps = std::fs::read(folder("MCL_CUT_LOG").join("steps.log")).unwrap();
    let steps = String::from_utf8_lossy(&steps);
    let phase = steps.lines().rfind(|l| l.starts_with("round"));
    println!(
        "cut in: {} | last step: {}",
        phase.unwrap_or("nothing"),
        steps.lines().last().unwrap_or("nothing").trim()
    );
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
    println!("in their place: {}, held: {away}", FILES - away);
    assert!(lost.is_empty(), "neither in their place nor held: {lost:?}");
    let mut engine = match Engine::open(system(), config()) {
        Ok((engine, recovery)) => {
            println!("journal: opened, settled: {:?}", recovery.found);
            engine
        }
        // Nothing may be lost here either, but a cut must not damage what was flushed.
        Err(EngineError::Journal(JournalError::Corrupt { line })) => {
            panic!("the cut damaged the journal at line {line}")
        }
        Err(e) => panic!("{e}"),
    };
    let open: Vec<(u64, u32)> = engine
        .batches()
        .flat_map(|b| b.steps.values().map(move |s| (b.id, s)))
        .filter(|(_, s)| !matches!(s.status, Status::Undone | Status::Failed { partial: false }))
        .map(|(batch, s)| (batch, s.seq))
        .collect();
    println!("to undo: {}", open.len());
    for &(batch, seq) in open.iter().rev() {
        engine
            .undo_change(batch, seq, UndoOptions::default())
            .unwrap_or_else(|e| panic!("change {seq} of batch {batch}: {e}"));
    }
    let now = state();
    for entry in &now {
        let i = number(&entry.0);
        assert_eq!(Some(&entry.1), i.map(content).as_ref(), "{:?}", entry.0);
    }
    let before = std::fs::read_to_string(folder("MCL_CUT_LOG").join("before.txt")).unwrap();
    assert_eq!(described(&now), before);
    assert_eq!(engine.stray_items(), vec![]);
    println!("all {} files are as they were", now.len());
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
