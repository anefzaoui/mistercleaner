//! The kind `sets`: files that belong together go and come back in a loop, and in the middle of every few
//! sets the loop puts what has moved so far on the disk and waits, so that many cuts find a set in two
//! halves. After the next start each is whole, at its place or held. With `sets-new`, the program of
//! each set cut in two started first and made a new database, and like SQLite deleted the old `-wal` it
//! found beside it. Where that log had moved already, the old files are all held then, and none lies
//! beside the new one. Where it hadn't, the set stays in two halves: that is told, and the held part can
//! be taken out.

use super::super::super::super::take_set::MOVED;
use super::*;
use mcl_changes::{Named, Names};

/// Databases of three files each, and one set of many (a LevelDB folder), more than a chunk of changes.
const DATABASES: usize = 10;
const MANY: usize = mcl_changes::CHUNK + 44;
/// How long the loop stays in the middle of a set.
const HOLD: std::time::Duration = std::time::Duration::from_millis(1500);
const IN_TWO: &str = "  in the middle of a set, on the disk";

fn root() -> PathBuf {
    folder("MCL_CUT_WORK").join("sets")
}

/// The files of each set, in the order they go.
fn all_sets() -> Vec<Vec<PathBuf>> {
    let database = |i: usize| {
        ["", "-wal", "-shm"]
            .map(|end| root().join(format!("s{i}.db{end}")))
            .to_vec()
    };
    let mut all: Vec<Vec<PathBuf>> = (0..DATABASES).map(database).collect();
    let many = (0..MANY).map(|i| root().join("many").join(format!("{i:06}.ldb")));
    all.push(many.collect());
    all
}

fn names(set: &[PathBuf]) -> Names {
    let folder = set[0].parent().expect("a folder").to_owned();
    let which = match folder == root() {
        true => {
            let name = set[0].file_name().unwrap_or_default().to_string_lossy();
            Named::Starts(name.into_owned())
        }
        false => Named::Any,
    };
    Names {
        folder,
        below: false,
        which: vec![which],
    }
}

/// What a file of a set holds, told from its name alone.
fn content_of(path: &Path) -> Vec<u8> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.extend(name.as_bytes());
    bytes.resize(3000 + 700 * name.len(), 7);
    bytes
}

fn write(path: &Path, bytes: &[u8]) {
    let mut f = File::create(path).unwrap();
    f.write_all(bytes).unwrap();
    f.sync_all().unwrap();
}

fn files_now() -> String {
    let mut all = snapshot(&Win32System::new(), &root());
    // The write times of the folders move with their files.
    all.retain(|e| root().join(&e.0).is_file());
    described(&all)
}

fn before() -> PathBuf {
    folder("MCL_CUT_LOG").join("sets.txt")
}

pub(super) fn work() {
    if !before().exists() {
        std::fs::create_dir_all(data()).unwrap();
        std::fs::create_dir_all(root().join("many")).unwrap();
        for path in all_sets().iter().flatten() {
            write(path, &content_of(path));
        }
        write(&before(), files_now().as_bytes());
    }
    let mut engine = Engine::open(system(), config()).expect("engine opens").0;
    let nail = folder("MCL_CUT_WORK").join("nail");
    let (mut steps, mut calls) = (log(), 0);
    MOVED.set(Some(Box::new(move |count| {
        say(&mut steps, &format!("  {count} of a set moved"));
        // Every set has three files at least.
        if !(1..=2).contains(&count) {
            return;
        }
        calls += 1;
        if calls % 5 == 0 {
            // A file written through takes the volume's log to the disk, and the moves with it.
            write(&nail, count.to_string().as_bytes());
            say(&mut steps, IN_TWO);
            std::thread::sleep(HOLD);
        }
    })));
    let mut log = log();
    let sets = all_sets();
    for round in 1.. {
        say(&mut log, &format!("round {round}: clean"));
        let changes = sets.iter().flatten().map(|path| Change::Clean {
            path: path.clone(),
            root: root(),
        });
        let mut preview = engine.preview("Test", changes.collect());
        let mut first = 1;
        for set in &sets {
            let last = first + set.len() as u32 - 1;
            preview = preview
                .together(first, last)
                .belongs(first, vec![names(set)])
                .known_database(first, last);
            first = last + 1;
        }
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.done.len() + report.left.len(), first as usize - 1);
        // The virus scanner may have one open for a moment: its set stays, whole.
        for (i, (here, held)) in stand(&sets).into_iter().enumerate() {
            assert!(here == 0 || held == 0, "set {i} is in two halves");
        }
        let batch = report.batch.expect("a batch");
        say(&mut log, &format!("  batch {batch} made"));
        let made = report.done.len();
        say(&mut log, &format!("round {round}: undo ({made} made)"));
        let undo = engine.undo_batch(batch, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
        assert_eq!(files_now(), std::fs::read_to_string(before()).unwrap());
    }
}

/// Of each set, how many files are at their places and how many are held, each of them whole.
fn stand(sets: &[Vec<PathBuf>]) -> Vec<(usize, usize)> {
    let held = contents_below(&config().dir.join(HOLDING));
    let of = |set: &Vec<PathBuf>| {
        let (mut here, mut kept) = (0, 0);
        for path in set {
            let whole = content_of(path);
            let is_here = std::fs::read(path).is_ok_and(|c| c == whole);
            let is_held = held.contains(&whole);
            assert!(
                is_here != is_held,
                "{path:?}: here {is_here}, held {is_held}"
            );
            here += usize::from(is_here);
            kept += usize::from(is_held);
        }
        (here, kept)
    };
    sets.iter().map(of).collect()
}

pub(super) fn check(steps: &str, new: bool) {
    let sets = all_sets();
    let at_cut = stand(&sets);
    let halves: Vec<usize> = (0..sets.len())
        .filter(|i| at_cut[*i].0 > 0 && at_cut[*i].1 > 0)
        .collect();
    let certain = steps.lines().last() == Some(IN_TWO);
    println!("in two halves: {halves:?}, held in the middle of a set: {certain}");
    // The journal's lines and the moves so far were on the disk.
    assert!(!certain || !halves.is_empty(), "no set is in two halves");
    // One whose first file is away: its program doesn't find a database, and makes one.
    let made: Vec<usize> = halves
        .iter()
        .copied()
        .filter(|i| new && !sets[*i][0].exists())
        .collect();
    for i in &made {
        write(&sets[*i][0], b"a new one");
    }
    println!("new databases made before the start: {made:?}");
    let mut without_log = Vec::new();
    for i in made.iter().copied().filter(|i| *i < DATABASES) {
        if sets[i][1].exists() {
            std::fs::remove_file(&sets[i][1]).unwrap();
            without_log.push(i);
        }
    }
    println!("their old logs deleted: {without_log:?}");

    let (mut engine, _) = open_after_the_cut();
    for i in &without_log {
        stays_in_halves(&mut engine, *i, &sets[*i]);
    }
    let held = contents_below(&config().dir.join(HOLDING));
    for (i, set) in sets.iter().enumerate() {
        if without_log.contains(&i) {
            continue;
        }
        let kept = set.iter().filter(|p| held.contains(&content_of(p))).count();
        if made.contains(&i) {
            assert_eq!(kept, set.len(), "set {i}: old files beside a new database");
            assert_eq!(std::fs::read(&set[0]).unwrap(), b"a new one");
            assert!(set[1..].iter().all(|p| !p.exists()), "set {i}");
            std::fs::remove_file(&set[0]).unwrap();
        } else {
            assert!(kept == 0 || kept == set.len(), "set {i} is in two halves");
        }
    }
    // Those that lost their log are made anew at the end.
    let others: Vec<Vec<PathBuf>> = (0..sets.len())
        .filter(|i| !without_log.contains(i))
        .map(|i| sets[i].clone())
        .collect();
    let whole = stand(&others);
    println!(
        "sets at their places: {}, held: {}",
        whole.iter().filter(|s| s.1 == 0).count(),
        whole.iter().filter(|s| s.0 == 0).count()
    );
    // What the journal says is what is so.
    for batch in engine.batches() {
        for step in batch.steps.values() {
            let (path, _) = step.step.change.path().expect("a file");
            let told = step.status == Status::Done;
            let is = held.contains(&content_of(path));
            assert!(!told || is, "{path:?} is called held");
        }
    }
    let ids: Vec<u64> = engine.batches().map(|b| b.id).collect();
    for batch in ids.into_iter().rev() {
        let mut undo = engine.undo_batch(batch, UndoOptions::default());
        // What was taken out can't come back.
        undo.failed.retain(|f| f.2 != UndoError::Purged);
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    }
    assert!(stand(&others).iter().all(|s| s.1 == 0), "still held");
    let others_of = |text: &str| -> Vec<String> {
        let lost = |line: &str| {
            let mut names = without_log.iter().map(|i| format!("s{i}.db"));
            names.any(|name| line.starts_with(&name))
        };
        text.lines()
            .filter(|l| !lost(l))
            .map(str::to_owned)
            .collect()
    };
    let was = std::fs::read_to_string(before()).unwrap();
    assert_eq!(others_of(&files_now()), others_of(&was));
    println!("all files are as they were");
    if !without_log.is_empty() {
        for path in without_log.iter().flat_map(|i| &sets[*i]) {
            write(path, &content_of(path));
        }
        write(&before(), files_now().as_bytes());
    }
}

/// A set whose old log is gone: nothing makes it whole. It is told, and what is held of it comes out
/// whole, beside nothing. (That a purge keeps it is for the tests on made-up disks: here it would take
/// the other sets' undo.)
fn stays_in_halves(engine: &mut Engine<Probe>, i: usize, set: &[PathBuf]) {
    let halves = engine.half_sets();
    let half = halves
        .iter()
        .find(|h| h.held.contains(&set[0]) || h.not_held.contains(&set[0]))
        .unwrap_or_else(|| panic!("set {i} in two halves isn't told: {halves:?}"));
    assert_eq!(half.held, set[..1], "set {i}");
    assert!(!half.waiting, "set {i}");
    let out = folder("MCL_CUT_WORK").join(format!("out{i}"));
    let _ = std::fs::remove_dir_all(&out);
    let copies = engine
        .take_out(half.batch, half.set, &out)
        .expect("taken out");
    assert_eq!(copies.len(), 1);
    assert_eq!(std::fs::read(&copies[0]).unwrap(), content_of(&set[0]));
    assert_eq!(std::fs::read(&set[0]).unwrap(), b"a new one");
    std::fs::remove_file(&set[0]).unwrap();
    println!("set {i}: its held part taken out");
}
