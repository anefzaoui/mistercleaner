//! The kind `freed`: each round cleans files, keys and values and deletes that clean for good, by its
//! number, while another clean stands that has to stay whole. A cut may leave a change deleted or
//! still held, never neither, and what the journal calls deleted for good is gone: not back in its
//! place, nor held. It has a folder and a key of its own, since what it deletes doesn't come back.

use std::ops::Range;

use super::*;

/// Some files, keys and values of the loop, by their numbers.
#[derive(Clone)]
struct Part {
    keys: Range<usize>,
    values: Range<usize>,
    files: Range<usize>,
}

/// What each round deletes: more than the engine takes at once, so a deletion has two halves.
const GOES: Part = Part {
    keys: 0..20,
    values: 0..10,
    files: 0..300,
};
/// The key whose removal the loop halts in the middle of.
const HALF: usize = 10;
const STANDS: Part = Part {
    keys: 20..KEYS,
    values: 10..VALUES,
    files: 300..350,
};

fn root() -> PathBuf {
    folder("MCL_CUT_WORK").join("freed")
}

fn file(i: usize) -> PathBuf {
    root().join(format!("f{i}.tmp"))
}

fn file_is_whole(i: usize) -> bool {
    std::fs::read(file(i)).is_ok_and(|c| c == content(i))
}

fn key_name(i: usize) -> String {
    format!(r"freed\k{i}")
}

fn values() -> RegKey {
    key(r"freed\values")
}

/// The keys come first: a saved copy's number tells its key. The values come last, behind all files:
/// among the first 256 changes, the clean itself would put them on the disk with the keys, and no
/// round would ask whether the deletion does.
fn changes(part: &Part) -> Vec<Change> {
    let mut all: Vec<Change> = part
        .keys
        .clone()
        .map(|i| Change::DeleteKey {
            key: key(&key_name(i)),
        })
        .collect();
    all.extend(part.files.clone().map(|i| Change::Clean {
        path: file(i),
        root: root(),
    }));
    all.extend(part.values.clone().map(|v| value_change(values(), v)));
    all
}

/// Makes what isn't there as it was; on the disk when this returns.
fn make(part: &Part) {
    for i in part.files.clone().filter(|i| !file_is_whole(*i)) {
        let mut f = File::create(file(i)).unwrap();
        f.write_all(&content(i)).unwrap();
        f.sync_all().unwrap();
    }
    for i in part.keys.clone() {
        make_key(i, &key(&key_name(i)));
    }
    let mut sys = Win32System::new();
    for v in part.values.clone() {
        sys.reg_set_value(&values(), &format!("v{v}"), &before(v))
            .unwrap();
    }
    sys.reg_flush(&values()).unwrap();
}

fn trees() -> Vec<Option<RegTree>> {
    (0..KEYS).map(|i| tree(&key_name(i))).collect()
}

fn trees_before() -> PathBuf {
    folder("MCL_CUT_LOG").join("freed.json")
}

pub(super) fn work() {
    std::fs::create_dir_all(data()).unwrap();
    std::fs::create_dir_all(root()).unwrap();
    make(&GOES);
    make(&STANDS);
    let mut f = File::create(trees_before()).unwrap();
    f.write_all(&serde_json::to_vec(&trees()).unwrap()).unwrap();
    f.sync_all().unwrap();

    let mut system = system();
    let mut steps = log();
    let stops = Stops::at(key(&key_name(HALF)));
    let waits = stops.clone();
    system.hook = Some(Box::new(move |what, path| {
        waits.before(what, path, &mut steps);
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        say(&mut steps, &format!("  {what} {name}"));
    }));
    let mut engine = Engine::open(system, config()).expect("engine opens").0;

    let mut log = log();
    say(&mut log, "round 0: standing");
    let preview = engine
        .preview("Kept", changes(&STANDS))
        .made_by(BatchKind::Tweak);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert!(report.done.len() > 60, "{report:?}");
    let stands = report.batch.expect("a batch");
    say(&mut log, &format!("  batch {stands} stands"));

    let journal = config().dir.join("journal.jsonl");
    let size = || std::fs::metadata(&journal).expect("the journal").len();
    let changes = changes(&GOES);
    stops.begin();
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
        say(&mut log, &format!("  batch {batch} made"));
        if round % 2 == 1 {
            // As in `keys`: in the other rounds only the engine puts the removals on the disk.
            Win32System::new().reg_flush(&values()).unwrap();
            say(&mut log, "  registry written by the loop");
        }
        say(&mut log, &format!("round {round}: delete ({made} made)"));
        let before = size();
        stops.deletion_begins();
        // In odd rounds the rewrite at its end can't be made, and is made after: so there is a moment
        // between the two. In even rounds it is halted in its middle.
        let dir = config().dir;
        let held_up = (round % 2 == 1).then(|| Stops::hold_up_the_rewrite(&dir));
        let freed = match &held_up {
            Some(_) => engine.purge_batch(batch),
            None => Stops::halted_in(&dir, || engine.purge_batch(batch)),
        }
        .expect("deletes");
        if let Some(held_up) = held_up {
            assert!(freed.still_told, "{freed:?}");
            stops::deleted(&mut log);
            drop(held_up);
            engine.compact().expect("rewritten");
        }
        assert!(freed.kept.is_empty(), "{:?}", freed.kept);
        // A held file the scanner has open is deleted at the next start; nothing else may fail.
        for (_, seq, why) in &freed.failed {
            let change = &engine.batch(batch).expect("batch").steps[seq].step.change;
            assert!(matches!(change, Change::Clean { .. }), "{seq}: {why}");
        }
        let (gone, left) = (freed.purged.len(), freed.failed.len());
        assert_eq!(gone + left, made, "{freed:?}");
        let line = format!("  batch {batch} deleted: {gone}, not yet: {left}");
        say(&mut log, &line);
        // The deletion ends with a rewrite of the journal, unless something of it is left.
        let told = engine.batch(batch).is_some_and(|b| !b.steps.is_empty());
        let dropped = usize::from(!told);
        let line = format!("  journal: {dropped} dropped, {before} to {} bytes", size());
        say(&mut log, &line);
        assert_eq!(dropped == 0, left > 0, "{line}");
        assert!(dropped == 0 || size() < before, "{line}");
        stops::rewritten(&mut log);
        say(&mut log, &format!("round {round}: rest"));
        std::thread::sleep(REST);
        // From here to the next clean, the loop itself makes anew what was deleted.
        say(&mut log, &format!("round {round}: make"));
        make(&GOES);
    }
}

/// Whether a change stands as made, with nothing of what was there before in its place.
fn is_gone(change: &Change) -> bool {
    let sys = Win32System::new();
    match change {
        Change::Clean { path, .. } => !path.exists(),
        Change::DeleteKey { key } => sys.reg_export_key(key).unwrap().is_none(),
        Change::DeleteValue { key, name } => sys.reg_value(key, name).unwrap().is_none(),
        Change::SetValue { key, name, value } => {
            sys.reg_value(key, name).unwrap().as_ref() == Some(value)
        }
        _ => false,
    }
}

/// Whether what a change took is in its place as it was.
fn is_back(change: &Change, keys: &[Option<RegTree>]) -> bool {
    match change {
        Change::Clean { path, .. } => file_number(path).is_some_and(file_is_whole),
        Change::DeleteKey { key } => {
            let i = key.path.rsplit_once(r"\k");
            let i: usize = i.and_then(|(_, n)| n.parse().ok()).expect("a number");
            tree(&key_name(i)) == keys[i]
        }
        Change::DeleteValue { key, name } | Change::SetValue { key, name, .. } => {
            let v: usize = name[1..].parse().expect("a number");
            Win32System::new().reg_value(key, name).unwrap() == Some(before(v))
        }
        _ => false,
    }
}

fn file_number(path: &Path) -> Option<usize> {
    number(Path::new(path.file_name()?))
}

/// The number of the last clean the log says this of.
fn logged(steps: &str, what: &str) -> Option<u64> {
    steps.lines().rev().find_map(|l| {
        let (batch, said) = l.strip_prefix("  batch ")?.split_once(' ')?;
        (said == what).then(|| batch.parse().ok())?
    })
}

pub(super) fn check(steps: &str) {
    let keys: Vec<Option<RegTree>> =
        serde_json::from_slice(&std::fs::read(trees_before()).unwrap()).unwrap();
    let phase = steps.lines().rfind(|l| l.starts_with("round")).unwrap();
    let phase = phase.split_whitespace().nth(2).unwrap();
    let (stands, last) = (logged(steps, "stands"), logged(steps, "made"));

    // Before the engine opens. Until a deletion begins, all is in its place or held; from then on,
    // what belongs to the clean that stands.
    let nothing_deleted = phase == "standing" || phase == "clean";
    let mut parts = vec![STANDS];
    if nothing_deleted {
        parts.push(GOES);
    }
    let holding = config().dir.join(HOLDING);
    let held = contents_below(&holding);
    let saved: Vec<RegTree> = held
        .iter()
        .filter_map(|bytes| serde_json::from_slice(bytes).ok())
        .map(sorted)
        .collect();
    println!("held: {}", held.len());
    let new = config().dir.join(stops::NEW).exists();
    println!("a new journal beside the old one: {new}");
    for part in &parts {
        let lost: Vec<usize> = part
            .files
            .clone()
            .filter(|i| !file_is_whole(*i) && !held.contains(&content(*i)))
            .collect();
        let keys_lost: Vec<usize> = part
            .keys
            .clone()
            .filter(|i| tree(&key_name(*i)) != keys[*i])
            .filter(|i| !saved.iter().any(|s| Some(s) == keys[*i].as_ref()))
            .collect();
        assert!(lost.is_empty(), "neither in their place nor held: {lost:?}");
        assert!(
            keys_lost.is_empty(),
            "keys neither in their place nor saved: {keys_lost:?}"
        );
    }

    let changed = |part: &Part| {
        part.values
            .clone()
            .filter(|v| is_changed(&values(), *v))
            .count()
    };
    let (goes, stand) = (changed(&GOES), changed(&STANDS));
    println!("values as changed: {goes} of 10, and {stand} of the 10 that stand");
    if phase != "standing" {
        assert_eq!(
            stand,
            STANDS.values.len(),
            "a value of the clean that stands"
        );
    }

    let (mut engine, cut) = open_after_the_cut();
    for batch in [stands, last].into_iter().flatten() {
        let known = engine.batch(batch).is_some();
        assert!(known, "the journal doesn't know batch {batch}");
        println!("the journal knows batch {batch}");
    }
    if let Some(batch) = stands.and_then(|b| engine.batch(b)) {
        let whole = batch.steps.values().all(|s| s.status == Status::Done);
        assert!(
            whole && batch.steps.len() > 60,
            "the clean beside it was touched"
        );
    }

    // The clean the cut fell into. While the loop makes things anew, their place says nothing.
    let newest = engine.batches().last().map(|b| b.id);
    let current = match phase {
        "standing" | "make" => None,
        "clean" => newest.filter(|n| Some(*n) != last && Some(*n) != stands),
        _ => last,
    };
    let (mut freed, mut waiting) = (0, 0);
    if let Some(batch) = current.and_then(|b| engine.batch(b)) {
        for step in batch.steps.values() {
            let change = &step.step.change;
            if step.status != Status::Purged {
                waiting += 1;
                continue;
            }
            assert!(is_gone(change), "deleted for good, and back: {change:?}");
            assert!(!whole_in(change, &holding, &keys), "still held: {change:?}");
            freed += 1;
        }
        // Its lines have left the journal: each thing is gone, or a file that was never taken.
        if phase != "clean" && batch.steps.is_empty() {
            for change in changes(&GOES) {
                freed += usize::from(is_gone(&change));
                let never = matches!(change, Change::Clean { .. }) && is_back(&change, &keys);
                assert!(
                    is_gone(&change) || never,
                    "deleted for good, and back: {change:?}"
                );
                assert!(
                    !whole_in(&change, &holding, &keys),
                    "still held: {change:?}"
                );
            }
        }
    }
    match phase {
        "clean" => assert_eq!(freed, 0, "deleted before anybody said so"),
        // The log says that all of it was deleted.
        "rest" => assert_eq!(waiting, 0, "not deleted, against what was said"),
        // Begun, it is brought to its end, at the latest by this start.
        _ if stops::all_goes(steps.lines().last()) => {
            assert_eq!(waiting, 0, "a deletion that had begun");
            assert!(freed >= 300, "{freed}");
        }
        _ => {}
    }
    println!("deleted for good: {freed}, still kept: {waiting}");

    let mut counts = Counts::of(&engine, &cut);
    let (undone, in_part) = undo_what_stands(&mut engine, &cut, &holding, &keys);
    counts.back_in_part = in_part;
    counts.told(
        steps.lines().last(),
        false,
        HALF,
        GOES.keys.len(),
        (goes, GOES.values.len()),
    );
    for change in &undone {
        assert!(is_back(change, &keys), "undone, not as before: {change:?}");
    }
    for change in parts.iter().flat_map(changes) {
        assert!(is_back(&change, &keys), "not as before: {change:?}");
    }
    nothing_unexplained(&engine, &holding, &keys, &trees());
    let files = undone
        .iter()
        .filter(|c| matches!(c, Change::Clean { .. }))
        .count();
    println!("all {files} files are as they were, {freed} changes stay deleted for good");
}
