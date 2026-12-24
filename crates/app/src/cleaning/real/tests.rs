//! Real cleans, through the page's side ([`Cleaner`]) and with the real engine, of files in a folder of
//! the test's own and of entries in a registry key of its own. No journal, file or entry of this PC's
//! account is touched, and which programs run is made up.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use mcl_changes::{Config, Side};

use super::super::account::{memory_registry, protect, test_env};
use super::super::clean::{
    Cleaned, Deleted, End, Fate, Held, Kept, Looked, OpenProgram, Past, PastState, PutBack, Why,
};
use super::*;
use crate::own_changes::door::tried_in;
use crate::win32::changes::Win32System;
use crate::win32::changes::tests::TestKey;
use crate::win32::tests::{Scratch, scratch};

type Hook = Box<dyn FnMut(usize) + Send>;

/// Which programs run, and what happens as that is asked.
#[derive(Default)]
struct Programs {
    now: Vec<Process>,
    unknown: bool,
    asked: usize,
    hook: Option<Hook>,
}

/// What a test sets while the thread works.
#[derive(Clone)]
struct Set(Arc<Mutex<Programs>>);

impl Set {
    fn with<T>(&self, f: impl FnOnce(&mut Programs) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn runs(&self, exe: &str, window: bool) {
        let exe = exe.into();
        self.with(|p| p.now.push(Process { exe, window }));
    }

    /// `f` is called each time it is asked from now on, with how often that was, from 1 on.
    fn when_asked(&self, f: impl FnMut(usize) + Send + 'static) {
        let hook: Hook = Box::new(f);
        self.with(|p| (p.asked, p.hook) = (0, Some(hook)));
    }
}

struct Tried {
    root: PathBuf,
    registry: String,
    programs: Set,
    deletes: bool,
    own: bool,
    no_documents: bool,
    databases: bool,
    /// More sets than the plan made, by their first and last change.
    more_sets: Vec<(u32, u32)>,
}

impl Tried {
    fn config(&self, places: &Places) -> Config {
        Config {
            side: Side::Person {
                places: places.places.clone(),
                personal: places.personal.clone(),
            },
            dir: self.root.join("data"),
            protected_paths: places.own.clone(),
            protected_keys: Vec::new(),
        }
    }
}

impl Way for Tried {
    type S = Win32System;

    fn open(&self, act: Act, places: &Places) -> Result<Own<Win32System>, Failure> {
        let config = self.config(places);
        // The made-up profile is the test's own folder.
        let system = Win32System::with_person_top(&self.root);
        tried_in(act, system, config).map(|(own, _)| own)
    }

    fn deletes(&self) -> bool {
        self.deletes
    }

    fn any(&self) -> bool {
        self.root.join("data").is_dir()
    }

    fn account(&self) -> Account {
        Account {
            env: test_env(&self.root),
            registry: Arc::new(memory_registry(&self.registry)),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: protect(&self.root.join("Mister Cleaner")),
            own: self.own,
            left_out: Vec::new(),
        }
    }

    fn personal(&self) -> Vec<(&'static str, Option<PathBuf>)> {
        let documents = self.root.join(r"Users\tester\Documents");
        vec![("Documents", (!self.no_documents).then_some(documents))]
    }

    fn running(&self) -> io::Result<Vec<Process>> {
        let (n, hook) = self.programs.with(|p| {
            p.asked += 1;
            (p.asked, p.hook.take())
        });
        if let Some(mut hook) = hook {
            hook(n);
            self.programs.with(|p| p.hook = Some(hook));
        }
        self.programs.with(|p| match p.unknown {
            true => Err(io::ErrorKind::Other.into()),
            false => Ok(p.now.clone()),
        })
    }

    fn drive(&self) -> String {
        "C:".into()
    }

    fn plan(&self, ask: &plan::Ask) -> Result<CleanPlan, NotPlanned> {
        let mut made = match self.databases {
            true => plan::plan_with_databases(ask),
            false => plan::plan(ask),
        }?;
        for &(first, last) in &self.more_sets {
            let set = made.sets[0].clone();
            assert_eq!((set.first, set.last), (1, 3), "the plan's own");
            made.sets.push(plan::Together { first, last, ..set });
        }
        Ok(made)
    }
}

/// An account in a temporary folder, and who cleans it.
struct World {
    real: Real,
    root: PathBuf,
    programs: Set,
    orders: u64,
    rows: Vec<Selected>,
    _dir: Scratch,
}

/// The items, as their rows: `Cache` takes logs anywhere below its folder and the emptied folders,
/// `Program` belongs to `editor.exe`, `Entries` is the registry's.
const ITEMS: &str = r"
[Cache *]
LangSecRef=3021
FileKey1=%LocalAppData%\Cache|*.log|REMOVESELF
[Program *]
LangSecRef=3021
FileKey1=%AppData%\Editor|*.tmp
";

fn world(change: impl FnOnce(&mut Tried)) -> World {
    world_of(ITEMS, change)
}

fn world_of(ini: &str, change: impl FnOnce(&mut Tried)) -> World {
    let parsed = mcl_cleaners::winapp2::parse("test", ini);
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    let mut items = parsed.items;
    for item in &mut items {
        item.unread = false;
        if item.name.contains("Program") {
            item.application = "Sample Editor".into();
            item.program = Some("Sample Editor".into());
            item.close_first = vec!["Editor.exe".into()];
        }
    }
    let rows = items.iter().map(|i| Selected {
        label: i.name.trim_end_matches(" *").to_owned(),
        defs: vec![i.id.clone()],
    });
    let rows = rows.collect();
    world_with(Box::leak(items.into_boxed_slice()), rows, change)
}

fn world_with(
    defs: &'static [Item],
    rows: Vec<Selected>,
    change: impl FnOnce(&mut Tried),
) -> World {
    // Its rule lets no other account in, as a profile's does, wherever the tests' folder lies.
    let dir = scratch();
    let root = mcl_cleaners::real_path(dir.path()).unwrap();
    fs::create_dir_all(root.join(r"Users\tester\AppData\Local\Temp")).unwrap();
    fs::create_dir_all(root.join(r"Users\tester\Documents")).unwrap();
    let programs = Set(Arc::default());
    let mut way = Tried {
        root: root.clone(),
        registry: String::new(),
        programs: programs.clone(),
        deletes: true,
        own: true,
        no_documents: false,
        databases: false,
        more_sets: Vec::new(),
    };
    change(&mut way);
    let real = Real::start(way, move || defs, || {});
    World {
        real,
        root,
        programs,
        orders: 0,
        rows,
        _dir: dir,
    }
}

const LONG: Duration = Duration::from_secs(600);

impl World {
    fn local(&self, rel: &str) -> PathBuf {
        self.root.join(r"Users\tester\AppData\Local").join(rel)
    }

    fn roaming(&self, rel: &str) -> PathBuf {
        self.root.join(r"Users\tester\AppData\Roaming").join(rel)
    }

    /// Gives an order; its number.
    fn give(&mut self, order: impl FnOnce(&mut dyn Cleaner, u64)) -> u64 {
        self.orders += 1;
        order(&mut self.real, self.orders);
        self.orders
    }

    /// What the last order is answered with.
    fn hear(&mut self) -> News {
        let until = Instant::now() + LONG;
        loop {
            match self.real.news() {
                Some((n, news)) if n == self.orders => return news,
                Some(_) => {}
                None => {
                    assert!(Instant::now() < until, "no answer");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
    }

    fn ask(&mut self, order: impl FnOnce(&mut dyn Cleaner, u64)) -> News {
        self.give(order);
        self.hear()
    }

    /// Looks at every item: the look's number, and what it told.
    fn look(&mut self) -> (u64, Looked) {
        let rows = self.rows.clone();
        match self.ask(|c, n| c.look(n, rows)) {
            News::Looked(looked) => (self.orders, looked),
            other => panic!("{other:?}"),
        }
    }

    fn clean(&mut self, look: u64, how: How) -> Cleaned {
        match self.ask(|c, n| c.clean(n, look, how)) {
            News::Cleaned(cleaned) => cleaned,
            other => panic!("{other:?}"),
        }
    }

    /// Looks and cleans; the clean's number.
    fn cleaned(&mut self) -> u64 {
        let (look, _) = self.look();
        let cleaned = self.clean(look, How::Keep);
        cleaned.clean.expect("something was cleaned")
    }

    fn undo(&mut self, cleans: Vec<u64>) -> PutBack {
        match self.ask(|c, n| c.undo(n, cleans)) {
            News::PutBack(back) => back,
            other => panic!("{other:?}"),
        }
    }

    fn delete(&mut self, cleans: Vec<u64>) -> Deleted {
        match self.ask(|c, n| c.delete_for_good(n, cleans)) {
            News::Deleted(deleted) => deleted,
            other => panic!("{other:?}"),
        }
    }

    fn past(&mut self) -> Vec<Past> {
        match self.ask(|c, n| c.ask_past(n)) {
            News::Past(past) => past,
            other => panic!("{other:?}"),
        }
    }

    fn files(&mut self, of: Of) -> Vec<File> {
        match self.ask(|c, n| c.ask_files(n, of)) {
            News::Files(files) => files,
            other => panic!("{other:?}"),
        }
    }

    fn failed(&mut self, order: impl FnOnce(&mut dyn Cleaner, u64)) -> Failed {
        match self.ask(order) {
            News::Failed(why) => why,
            other => panic!("{other:?}"),
        }
    }
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fates(files: &[File]) -> Vec<(&str, Fate)> {
    let name = |f: &'_ File| -> usize { f.path.rfind('\\').map_or(0, |at| at + 1) };
    let mut all: Vec<_> = files.iter().map(|f| (&f.path[name(f)..], f.fate)).collect();
    all.sort_by_key(|(name, _)| *name);
    all
}

/// What was told goes, what nobody listed stays, all of it comes back as it was, and nothing is left of
/// the clean then.
#[test]
fn a_clean_takes_what_was_told_and_an_undo_brings_it_back() {
    let mut w = world(|_| {});
    let (one, two) = (w.local(r"Cache\one.log"), w.local(r"Cache\deep\two.log"));
    let other = w.local(r"Cache\other.txt");
    write(&one, b"one");
    write(&two, b"second");
    write(&other, b"nobody's");
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"a");
    assert_eq!(w.past(), []);
    assert!(!w.root.join("data").exists(), "asking makes no journal");

    let (look, looked) = w.look();
    assert_eq!((looked.all.files, looked.all.bytes), (3, 10), "{looked:?}");
    assert!(one.exists() && two.exists() && tmp.exists(), "a look");
    let goes = w.files(Of::Look(look));
    assert!(goes.iter().all(|f| f.fate == Fate::Goes));
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(cleaned.end, End::Whole);
    assert_eq!((cleaned.all.files, cleaned.all.bytes), (3, 10));
    // The other folder has nobody's file in it, which no item lists: that is known before.
    assert_eq!((looked.all.folders, cleaned.all.folders), (1, 1));
    assert_eq!(looked.all.left, [(Why::NotEmpty, 1)]);
    assert_eq!(cleaned.all.left, [(Why::NotEmpty, 1)]);
    assert!(!one.exists() && !two.exists() && !tmp.exists());
    assert_eq!(fs::read(&other).unwrap(), b"nobody's");
    assert_eq!(
        fates(&w.files(Of::Item(0))),
        [
            ("Cache", Fate::Stayed(Why::NotEmpty)),
            ("deep", Fate::Kept),
            ("one.log", Fate::Kept),
            ("two.log", Fate::Kept),
        ]
    );

    let clean = cleaned.clean.unwrap();
    let past = w.past();
    assert_eq!(past.len(), 1);
    assert_eq!(
        (past[0].clean, past[0].files, past[0].bytes),
        (clean, 3, 10)
    );
    assert_eq!(past[0].state, PastState::Kept);
    assert!(past[0].at.today && !past[0].gone.any() && !past[0].unsure.any());
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, &back.left[..]), (3, &[][..]), "{back:?}");
    assert_eq!(fs::read(&one).unwrap(), b"one");
    assert_eq!(fs::read(&two).unwrap(), b"second");
    assert_eq!(fs::read(&tmp).unwrap(), b"a");
    assert_eq!(w.past(), [], "nothing is left of it");
}

/// Only what the look told goes: a file that came since, was changed or was replaced stays. A look is
/// cleaned once, and by its own number.
#[test]
fn what_changed_since_the_look_stays() {
    let mut w = world(|_| {});
    let at = |name: &str| w.local(&format!(r"Cache\{name}.log"));
    let (same, changed, replaced, new) = (at("same"), at("changed"), at("replaced"), at("new"));
    for path in [&same, &changed, &replaced] {
        write(path, b"as it was");
    }
    let (look, looked) = w.look();
    assert_eq!(looked.all.files, 3);
    write(&new, b"new");
    write(&changed, b"longer than it was");
    fs::remove_file(&replaced).unwrap();
    write(&replaced, b"as it was");
    let wrong = w.failed(|c, n| c.clean(n, look + 7, How::Keep));
    assert_eq!(wrong, Failed::Inside);
    assert!(same.exists(), "a number nobody told");
    let (look, looked) = {
        // That ended the look: only a new one can be cleaned.
        let rows = w.rows.clone();
        fs::remove_file(&new).unwrap();
        w.give(|c, n| c.look(n, rows));
        match w.hear() {
            News::Looked(looked) => (w.orders, looked),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(looked.all.files, 3);
    write(&new, b"new");
    write(&changed, b"once more, longer than it was");
    fs::remove_file(&replaced).unwrap();
    write(&replaced, b"as it was");
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(cleaned.all.files, 1, "{cleaned:?}");
    // Their folder stays with them.
    assert_eq!(cleaned.all.left, [(Why::Changed, 2), (Why::NotEmpty, 1)]);
    assert!(!same.exists() && new.exists() && changed.exists() && replaced.exists());
    assert_eq!(
        fates(&w.files(Of::Item(0))),
        [
            ("Cache", Fate::Stayed(Why::NotEmpty)),
            ("changed.log", Fate::Stayed(Why::Changed)),
            ("replaced.log", Fate::Stayed(Why::Changed)),
            ("same.log", Fate::Kept),
        ]
    );
    let again = w.failed(|c, n| c.clean(n, look, How::Keep));
    assert_eq!(again, Failed::Inside, "once only");
}

/// A program that runs keeps its items out, with its name; one without a window is told as such.
#[test]
fn a_running_program_keeps_its_items_out() {
    let mut w = world(|_| {});
    let (log, tmp) = (w.local(r"Cache\one.log"), w.roaming(r"Editor\a.tmp"));
    write(&log, b"one");
    write(&tmp, b"tmp");
    w.programs.runs("EDITOR.EXE", false);
    w.programs.runs("other.exe", true);
    let (look, looked) = w.look();
    let [open] = &looked.open[..] else {
        panic!("{looked:?}")
    };
    assert_eq!((&open.name[..], open.background), ("Sample Editor", true));
    assert_eq!((open.files, open.bytes), (1, 3));
    assert_eq!(
        (looked.all.files, looked.all.bytes),
        (1, 3),
        "the log alone"
    );
    // It ends before the yes: what was told still stays.
    w.programs.with(|p| p.now.clear());
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(cleaned.all.files, 1);
    assert!(!log.exists() && tmp.exists());
    let item = cleaned.items.iter().find(|i| i.label.contains("Program"));
    let open = item.and_then(|i| i.open.as_ref()).expect("told");
    assert_eq!((&open.name[..], open.files), ("Sample Editor", 1));
    // Which programs run isn't known: nothing is even looked at.
    w.programs.with(|p| p.unknown = true);
    let rows = w.rows.clone();
    assert_eq!(w.failed(|c, n| c.look(n, rows)), Failed::Inside);
}

/// A program that starts after the look keeps what is left of its items, also in the middle of the clean.
#[test]
fn a_program_that_starts_later_keeps_its_items_too() {
    for (from, kept) in [(1, 3), (4, 1)] {
        let mut w = world(|_| {});
        let log = w.local(r"Cache\one.log");
        write(&log, b"one");
        let tmp: Vec<PathBuf> = (0..3)
            .map(|n| w.roaming(&format!(r"Editor\{n}.tmp")))
            .collect();
        for path in &tmp {
            write(path, b"tmp");
        }
        let (look, looked) = w.look();
        assert_eq!((looked.all.files, looked.open.len()), (4, 0));
        // Asked once as the clean begins, then right before each of the program's files.
        let programs = w.programs.clone();
        w.programs.when_asked(move |n| {
            if n == from {
                programs.runs("editor.exe", true);
            }
        });
        let cleaned = w.clean(look, How::Keep);
        assert!(!log.exists());
        let stayed = tmp.iter().filter(|p| p.exists()).count();
        assert_eq!(stayed, kept, "from {from}");
        assert_eq!(cleaned.all.files, 4 - kept as u64, "{cleaned:?}");
        let item = cleaned.items.iter().find(|i| i.label.contains("Program"));
        let item = item.unwrap();
        match kept {
            3 => {
                let open = item.open.as_ref().expect("its program ran");
                assert_eq!((open.files, open.bytes), (3, 9));
                assert_eq!(item.counts.left, []);
            }
            // A part went, so it isn't said to have been left alone.
            _ => {
                assert!(item.open.is_none());
                assert_eq!(item.counts.left, [(Why::InUse, 1)]);
            }
        }
    }
}

/// A file that an item without a program counts and a program's item names too stays when that program was
/// started since the look, whichever item comes first; and the program is named.
#[test]
fn a_program_of_any_item_that_names_a_file_keeps_it() {
    let ini = "[Temps *]\nLangSecRef=3021\nFileKey1=%AppData%\\Editor|a.*\n\
               [Program *]\nLangSecRef=3021\nFileKey1=%AppData%\\Editor|*.tmp\n";
    let mut w = world_of(ini, |_| {});
    let (a, b) = (w.roaming(r"Editor\a.tmp"), w.roaming(r"Editor\b.tmp"));
    write(&a, b"aa");
    write(&b, b"b");
    let (look, looked) = w.look();
    let going: Vec<_> = looked.goes.iter().map(|g| &g.label[..]).collect();
    assert_eq!((going, looked.all.files), (vec!["Temps", "Program"], 2));
    let programs = w.programs.clone();
    w.programs.when_asked(move |n| {
        if n == 1 {
            programs.runs("editor.exe", true);
        }
    });
    let cleaned = w.clean(look, How::Keep);
    assert!(a.exists() && b.exists(), "{cleaned:?}");
    assert_eq!((cleaned.all.files, cleaned.clean), (0, None));
    // The first item's own files aren't the program's to tell, so it is told by itself.
    assert_eq!(cleaned.items[0].counts.left, [(Why::InUse, 1)]);
    let [started] = &cleaned.started[..] else {
        panic!("{cleaned:?}")
    };
    assert_eq!(
        (&started.name[..], started.files, started.bytes),
        ("Sample Editor", 1, 2)
    );
    let open = cleaned.items[1].open.as_ref().expect("its program ran");
    assert_eq!((open.files, open.bytes), (1, 1));
}

/// Registry entries that stay have their true reason, at the look and in the clean: rights, the running
/// program by its name, before the look or after it.
#[test]
fn registry_entries_that_stay_say_why() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let value = mcl_changes::RegValue::dword(7);
    for name in ["one", "two"] {
        sys.reg_set_value(&key.0, name, &value).unwrap();
    }
    let path = format!(r"HKCU\{}", key.0.path);
    let computers = r"HKLM\Software\MisterCleanerTest";
    let ini = format!(
        "[Program *]\nLangSecRef=3021\nRegKey1={path}|one\nRegKey2={path}|two\n\
         [Computer *]\nLangSecRef=3021\nRegKey1={computers}|x\n"
    );
    let listed = format!("{path}|one\n{path}|two\n{computers}|x");
    for from_the_start in [true, false] {
        let mut w = world_of(&ini, |t| t.registry = listed.clone());
        if from_the_start {
            w.programs.runs("editor.exe", true);
        }
        let (look, looked) = w.look();
        assert_eq!(looked.all.left_registry, [(Why::Rights, 1)], "{looked:?}");
        assert_eq!(looked.all.registry, if from_the_start { 0 } else { 2 });
        if from_the_start {
            assert_eq!(looked.open[0].registry, 2, "{looked:?}");
        }
        let programs = w.programs.clone();
        w.programs.when_asked(move |n| {
            if n == 1 && !from_the_start {
                programs.runs("editor.exe", true);
            }
        });
        let cleaned = w.clean(look, How::Keep);
        assert_eq!(cleaned.all.left_registry, [(Why::Rights, 1)], "{cleaned:?}");
        let open = cleaned.items[0].open.as_ref().expect("its program ran");
        assert_eq!((&open.name[..], open.registry), ("Sample Editor", 2));
        assert_eq!(fates(&w.files(Of::Item(1)))[0].1, Fate::Stayed(Why::Rights));
        for name in ["one", "two"] {
            assert_eq!(sys.reg_value(&key.0, name).unwrap(), Some(value.clone()));
        }
    }
}

/// When it can't be told in the middle of a clean which programs run, a program's files stay, and that is
/// the reason said: they aren't in a place that isn't cleaned.
#[test]
fn what_could_not_be_told_is_said_to_be_that() {
    let mut w = world(|_| {});
    let (log, tmp) = (w.local(r"Cache\one.log"), w.roaming(r"Editor\a.tmp"));
    write(&log, b"one");
    write(&tmp, b"tmp");
    let (look, _) = w.look();
    let programs = w.programs.clone();
    w.programs
        .when_asked(move |n| programs.with(|p| p.unknown = n > 1));
    let cleaned = w.clean(look, How::Keep);
    assert!(!log.exists() && tmp.exists(), "{cleaned:?}");
    assert_eq!(cleaned.all.left, [(Why::Untold, 1)]);
    assert!(cleaned.started.is_empty());
}

/// Two browsers can run under the same file name: then both are named, and one that isn't here never is.
#[test]
fn browsers_with_one_file_name_are_told_apart_or_all_named() {
    let row = |label: &str, def: &str| Selected {
        label: label.into(),
        defs: vec![def.into()],
    };
    let rows = || {
        vec![
            row("Google Chrome - Cache", "bleachbit/google_chrome/cache"),
            row("Helium - Cache", "bleachbit/helium/cache"),
        ]
    };
    let chrome = r"Google\Chrome\User Data\Default\Cache\f_1";
    let helium = r"imput\Helium\User Data\Default\Cache\f_1";
    for (here, exe, named) in [
        (
            vec![chrome, helium],
            "chrome.exe",
            vec!["Google Chrome or Helium"],
        ),
        (vec![chrome], "chrome.exe", vec!["Google Chrome"]),
        (vec![helium], "chrome.exe", vec!["Helium"]),
        (vec![chrome, helium], "helium.exe", vec!["Helium"]),
    ] {
        let defs = &mcl_cleaners::definitions().items[..];
        let mut w = world_with(defs, rows(), |_| {});
        for path in &here {
            write(&w.local(path), b"cached");
        }
        w.programs.runs(exe, true);
        let (_, looked) = w.look();
        let names: Vec<&str> = looked.open.iter().map(|p| &p.name[..]).collect();
        assert_eq!(names, named, "{exe}, {here:?}");
    }
}

/// The definitions people get: Winapp2's Discord is kept out while Discord runs, and comes back only when it
/// has ended; of Evernote nobody can tell, so its name is told before the clean and with it.
#[test]
fn programs_of_winapp2_are_seen_or_named() {
    let rows = |name: &str| {
        vec![Selected {
            label: format!("Applications - {name}"),
            defs: vec![format!("winapp2/{name}")],
        }]
    };
    let defs = &mcl_cleaners::definitions().items[..];
    let mut w = world_with(defs, rows("Discord"), |_| {});
    let cached = w.roaming(r"Discord\Crashpad\reports\one.dmp");
    write(&cached, b"cached");
    w.programs.runs("Discord.exe", false);
    let (_, looked) = w.look();
    assert_eq!((looked.all.files, looked.open.len()), (0, 1), "{looked:?}");
    assert_eq!(looked.open[0].name, "Discord");
    w.programs.with(|p| p.now.clear());
    let (look, looked) = w.look();
    assert_eq!((looked.all.files, &looked.unseen[..]), (1, &[][..]));
    let clean = w.clean(look, How::Keep).clean.expect("cleaned");
    assert!(w.past()[0].unseen.is_empty());
    w.programs.runs("discord.exe", true);
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, &back.open[0].name[..]), (0, "Discord"));

    let mut w = world_with(defs, rows("Evernote"), |_| {});
    let update = w.local(r"Evernote\Evernote\AutoUpdate\setup.exe");
    write(&update, b"setup");
    let (look, looked) = w.look();
    assert_eq!(
        (looked.all.files, &looked.unseen[..]),
        (1, &["Evernote".to_owned()][..])
    );
    let clean = w.clean(look, How::Keep).clean.expect("cleaned");
    assert_eq!(w.past()[0].unseen, ["Evernote"]);
    assert_eq!(w.undo(vec![clean]).files, 1);
    assert!(update.exists());
}

/// An app that comes with Windows is a program like any other: nobody can see whether it runs, so it is named.
#[test]
fn an_app_of_windows_is_named_too() {
    let row = Selected {
        label: "Windows - Notepad".into(),
        defs: vec!["winapp2/Windows Notepad".into()],
    };
    let mut w = world_with(&mcl_cleaners::definitions().items, vec![row], |_| {});
    let app = r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe";
    let (web, tab) = (
        w.local(&format!(r"{app}\AC\made")),
        w.local(&format!(r"{app}\LocalState\TabState\a.bin")),
    );
    write(&web, b"web");
    write(&tab, b"never saved");
    let (look, looked) = w.look();
    assert_eq!(looked.unseen, ["Windows Notepad"]);
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(cleaned.all.files, 1);
    assert!(!web.exists() && tab.exists());
}

/// A program of which only some file names are known: seen by one of those, it is left alone; else it is named.
#[test]
fn a_program_known_in_part_is_seen_and_named() {
    let row = Selected {
        label: "Teams".into(),
        defs: vec!["winapp2/Microsoft Teams".into()],
    };
    let mut w = world_with(&mcl_cleaners::definitions().items, vec![row], |_| {});
    let log = w.roaming(r"Microsoft\Teams\logs.txt");
    write(&log, b"log");
    let (_, looked) = w.look();
    assert_eq!(
        (looked.all.files, &looked.unseen[..]),
        (1, &["Microsoft Teams".to_owned()][..])
    );
    w.programs.runs("ms-teams.exe", true);
    let (_, looked) = w.look();
    assert_eq!(
        (looked.all.files, &looked.open[0].name[..]),
        (0, "Microsoft Teams")
    );
    assert!(looked.unseen.is_empty(), "it is said to be open already");
}

/// A row can have a program that is known and one that isn't: the second is named all the same.
#[test]
fn a_program_beside_a_known_one_is_named_too() {
    let ini = "[Program *]\nLangSecRef=3021\nFileKey1=%AppData%\\Editor|*.tmp\n\
               [Other Tool *]\nLangSecRef=3021\nFileKey1=%AppData%\\Other|*.tmp\n";
    let mut w = world_of(ini, |_| {});
    let defs = w.rows.iter().flat_map(|r| r.defs.clone()).collect();
    w.rows = vec![Selected {
        label: "Both".into(),
        defs,
    }];
    write(&w.roaming(r"Editor\a.tmp"), b"a");
    write(&w.roaming(r"Other\b.tmp"), b"b");
    let (_, looked) = w.look();
    assert_eq!((looked.all.files, looked.open.len()), (2, 0));
    assert_eq!(looked.unseen, ["Other Tool"]);
}

/// Before an undo nobody is asked to close what this side sees by itself, also when a definition from
/// another source of the same program names no file of it.
#[test]
fn an_undo_does_not_ask_about_a_program_it_can_see() {
    let row = Selected {
        label: "HandBrake - Logs".into(),
        defs: vec!["winapp2/HandBrake".into()],
    };
    let mut w = world_with(&mcl_cleaners::definitions().items, vec![row], |_| {});
    let log = w.roaming(r"HandBrake\logs\one.txt");
    write(&log, b"log");
    let clean = w.cleaned();
    assert!(!log.exists());
    assert!(w.past()[0].unseen.is_empty(), "{:?}", w.past()[0].unseen);
    w.programs.runs("HandBrake.exe", true);
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, &back.open[0].name[..]), (0, "HandBrake"));
}

/// Every folder of the person's own that Windows tells of is left alone: these, each somewhere else. Only
/// asked, nothing is looked into.
#[test]
fn every_personal_folder_is_known() {
    let all = crate::win32::personal_folders();
    let names: Vec<&str> = all.iter().map(|(name, _)| *name).collect();
    for name in [
        "Documents",
        "Desktop",
        "Downloads",
        "Favorites",
        "Contacts",
        "Saved Games",
    ] {
        assert!(names.contains(&name), "{name} may be cleaned");
    }
    let there: HashSet<&PathBuf> = all.iter().filter_map(|(_, path)| path.as_ref()).collect();
    assert_eq!(
        there.len(),
        all.len(),
        "one isn't told, or two are the same"
    );
}

/// Stopped in the middle: what went is told, listed and can be undone; the rest was not begun.
#[test]
fn a_stop_leaves_what_was_done_undoable() {
    let mut w = world(|_| {});
    let tmp: Vec<PathBuf> = (0..5)
        .map(|n| w.roaming(&format!(r"Editor\{n}.tmp")))
        .collect();
    for path in &tmp {
        write(path, b"tmp");
    }
    let (look, _) = w.look();
    let (both, order) = (w.real.both.clone(), w.orders + 1);
    w.programs.when_asked(move |n| {
        if n == 3 {
            stop(&both, order);
        }
    });
    let cleaned = w.clean(look, How::DeleteNow);
    let went = tmp.iter().filter(|p| !p.exists()).count() as u64;
    assert!((1..5).contains(&went), "{went}");
    assert_eq!(cleaned.all.files, went, "{cleaned:?}");
    let rest = Held {
        files: 5 - went,
        bytes: 3 * (5 - went),
        ..Held::default()
    };
    assert_eq!(cleaned.end, End::Stopped(rest));
    assert_eq!(cleaned.how, How::Keep, "it deleted nothing");
    let not_begun = w.files(Of::Item(0));
    let not_begun = not_begun.iter().filter(|f| f.fate == Fate::NotBegun);
    assert_eq!(not_begun.count() as u64, 5 - went);
    let past = w.past();
    assert_eq!((past.len(), past[0].files), (1, went));
    assert_eq!(w.undo(vec![past[0].clean]).files, went);
    assert!(tmp.iter().all(|p| p.exists()));
}

/// Stopped before it was begun: a clean does nothing and says so, a look is never told of.
#[test]
fn a_stop_before_the_beginning_changes_nothing() {
    let mut w = world(|_| {});
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"tmp");
    let (look, _) = w.look();
    let order = w.orders + 1;
    stop(&w.real.both, order);
    let cleaned = w.clean(look, How::Keep);
    assert!(tmp.exists() && cleaned.clean.is_none() && !cleaned.all.any());
    assert!(matches!(cleaned.end, End::Stopped(rest) if rest.files == 1));

    let rows = w.rows.clone();
    let order = w.orders + 1;
    stop(&w.real.both, order);
    w.give(|c, n| c.look(n, rows));
    // The next order is answered, and the look before it never was.
    w.give(|c, n| c.ask_past(n));
    let until = Instant::now() + LONG;
    let first = loop {
        if let Some((n, _)) = w.real.news() {
            break n;
        }
        assert!(Instant::now() < until, "no answer");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(first, order + 1);
    assert!(tmp.exists());
}

/// An undo that is stopped leaves the rest kept, and a later one brings it back.
#[test]
fn a_stopped_undo_can_go_on_later() {
    let mut w = world(|_| {});
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"tmp");
    let clean = w.cleaned();
    let order = w.orders + 1;
    stop(&w.real.both, order);
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, back.rest.files, back.rest.bytes), (0, 1, 3));
    assert!(!tmp.exists());
    assert_eq!(w.past()[0].state, PastState::Kept);
    assert_eq!(w.undo(vec![clean]).files, 1);
    assert!(tmp.exists());
}

/// The newest is undone first, whatever order they are given in, and nothing newer is written over.
#[test]
fn an_undo_goes_back_step_by_step_and_never_over_a_newer_file() {
    let mut w = world(|_| {});
    let log = w.local(r"Cache\one.log");
    // It keeps the folder where it is: this is about the files alone.
    write(&w.local(r"Cache\other.txt"), b"nobody's");
    write(&log, b"first");
    let first = w.cleaned();
    write(&log, b"second");
    let second = w.cleaned();
    assert_eq!(
        w.past().iter().map(|p| p.clean).collect::<Vec<_>>(),
        [second, first]
    );
    let back = w.undo(vec![first, second]);
    // The second is back, so the first has something newer in its place.
    assert_eq!(back.files, 1, "{back:?}");
    assert_eq!(back.left, [(Kept::Newer, 1)]);
    assert_eq!(fs::read(&log).unwrap(), b"second");
    let past = w.past();
    assert_eq!((past.len(), past[0].clean), (1, first));
    assert_eq!(past[0].state, PastState::Kept);
    fs::remove_file(&log).unwrap();
    assert_eq!(w.undo(vec![first]).files, 1);
    assert_eq!(fs::read(&log).unwrap(), b"first");
}

/// A cache's folder is made again as soon as its program runs. The files that went with the old one still
/// come back, into the new one, and what is new in it stays.
#[test]
fn files_come_back_into_a_folder_that_was_made_again() {
    let mut w = world(|_| {});
    let (one, two) = (w.local(r"Cache\one.log"), w.local(r"Cache\deep\two.log"));
    write(&one, b"one");
    write(&two, b"two");
    let clean = w.cleaned();
    assert!(!w.local("Cache").exists());
    let new = w.local(r"Cache\deep\new.log");
    write(&new, b"new");
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, &back.left[..]), (2, &[][..]), "{back:?}");
    assert_eq!(fs::read(&one).unwrap(), b"one");
    assert_eq!(fs::read(&two).unwrap(), b"two");
    assert_eq!(fs::read(&new).unwrap(), b"new");
}

/// Something else is where the folder was: its files wait for that, and nobody blames a later clean.
#[test]
fn a_file_in_the_folders_place_is_the_reason_for_all_of_it() {
    let mut w = world(|_| {});
    write(&w.local(r"Cache\one.log"), b"one");
    let clean = w.cleaned();
    write(&w.local("Cache"), b"a file");
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, back.folders), (0, 0), "{back:?}");
    assert_eq!(back.left, [(Kept::Newer, 1)]);
    assert_eq!(back.left_folders, [(Kept::Newer, 1)]);
    fs::remove_file(w.local("Cache")).unwrap();
    assert_eq!(w.undo(vec![clean]).files, 1);
}

/// Nothing of a clean comes back under a program that has files in it, in all its kinds; the other
/// cleans do, and this one once the program has ended.
#[test]
fn nothing_is_put_back_under_a_running_program() {
    let mut w = world(|_| {});
    let (tmp, log) = (w.roaming(r"Editor\a.tmp"), w.local(r"Cache\one.log"));
    // It keeps the folder, which both cleans would else take.
    write(&w.local(r"Cache\other.txt"), b"nobody's");
    write(&log, b"first");
    let first = w.cleaned();
    write(&tmp, b"aa");
    write(&w.local(r"Cache\two.log"), b"b");
    let second = w.cleaned();

    w.programs.runs("editor.EXE", false);
    let back = w.undo(vec![first, second]);
    assert_eq!(back.files, 1, "{back:?}");
    assert_eq!(back.left, [(Kept::Open, 2)]);
    assert_eq!(back.open, [OpenProgram::new("Sample Editor", true)]);
    assert!(log.exists() && !tmp.exists() && !w.local(r"Cache\two.log").exists());
    assert_eq!(w.past()[0].state, PastState::Kept);

    w.programs.with(|p| p.now.clear());
    let back = w.undo(vec![second]);
    assert_eq!((back.files, back.open.len()), (2, 0), "{back:?}");
    assert_eq!(fs::read(&tmp).unwrap(), b"aa");

    // When that can't be told, nothing is.
    write(&tmp, b"aa");
    let third = w.cleaned();
    w.programs.with(|p| p.unknown = true);
    w.failed(|c, n| c.undo(n, vec![third]));
    assert!(!tmp.exists());
}

/// A kept copy that is gone is said to be, before and at the undo.
#[test]
fn a_kept_copy_that_is_gone_is_told() {
    let mut w = world(|_| {});
    let (a, b) = (w.roaming(r"Editor\a.tmp"), w.roaming(r"Editor\b.tmp"));
    write(&a, b"aa");
    write(&b, b"b");
    let clean = w.cleaned();
    let folder = kept_folder(&w.root.join("data"), clean);
    let of_a = fs::read_dir(&folder).unwrap().flatten();
    let of_a = of_a
        .map(|e| e.path())
        .find(|p| fs::read(p).is_ok_and(|b| b == b"aa"));
    fs::remove_file(of_a.expect("the kept copy")).unwrap();
    let past = w.past();
    assert_eq!((past[0].gone.files, past[0].gone.bytes), (1, 2), "{past:?}");
    assert_eq!(
        fates(&w.files(Of::Clean(clean))),
        [("a.tmp", Fate::Lost), ("b.tmp", Fate::Kept)]
    );
    let back = w.undo(vec![clean]);
    assert_eq!((back.files, &back.left[..]), (1, &[(Kept::Missing, 1)][..]));
    assert!(!a.exists() && b.exists());
}

fn kept_folder(data: &Path, clean: u64) -> PathBuf {
    let mut open = vec![data.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.file_name() == *format!("b{clean}") {
                return entry.path();
            }
            if entry.path().is_dir() {
                open.push(entry.path());
            }
        }
    }
    panic!("nothing is kept of {clean}");
}

/// "Delete for good" takes what a clean keeps, that clean's alone, and it can't be undone then.
#[test]
fn deleting_for_good_takes_one_cleans_files() {
    let mut w = world(|_| {});
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"first");
    let first = w.cleaned();
    write(&tmp, b"2nd");
    let second = w.cleaned();
    let deleted = w.delete(vec![first]);
    assert_eq!((deleted.files, deleted.bytes), (1, 5), "{deleted:?}");
    assert!(deleted.left.is_empty() && !deleted.rest.any());
    let past = w.past();
    assert_eq!(past.iter().map(|p| p.clean).collect::<Vec<_>>(), [second]);
    assert_eq!(w.undo(vec![first]).files, 0);
    assert!(!tmp.exists());
    assert_eq!(w.undo(vec![second]).files, 1);
    assert_eq!(fs::read(&tmp).unwrap(), b"2nd");
}

/// "Delete them now": all is kept first and deleted then; what was no longer the file that was told of
/// stays where it is.
#[test]
fn delete_now_deletes_what_it_kept_and_nothing_else() {
    let mut w = world(|_| {});
    let (a, b) = (w.roaming(r"Editor\a.tmp"), w.roaming(r"Editor\b.tmp"));
    write(&a, b"a");
    write(&b, b"b");
    let (look, _) = w.look();
    write(&b, b"changed");
    let cleaned = w.clean(look, How::DeleteNow);
    assert_eq!((cleaned.how, &cleaned.end), (How::DeleteNow, &End::Whole));
    assert_eq!((cleaned.all.files, cleaned.clean), (1, None), "{cleaned:?}");
    assert!(!cleaned.kept.any() && !cleaned.stuck.any());
    assert!(!a.exists());
    assert_eq!(fs::read(&b).unwrap(), b"changed");
    assert_eq!(
        fates(&w.files(Of::Item(0))),
        [
            ("a.tmp", Fate::Deleted),
            ("b.tmp", Fate::Stayed(Why::Changed))
        ]
    );
    assert_eq!(w.past(), []);
}

/// "Delete them now" that can't delete one of them: the list of the files says of each what became of it,
/// and what the record still holds of the deleted entries is told.
#[test]
fn delete_now_tells_each_file_apart() {
    use std::os::windows::fs::OpenOptionsExt;
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let value = mcl_changes::RegValue::dword(7);
    sys.reg_set_value(&key.0, "goes", &value).unwrap();
    let path = format!(r"HKCU\{}", key.0.path);
    let ini = format!("{ITEMS}[Entries *]\nLangSecRef=3021\nRegKey1={path}|goes\n");
    let mut w = world_of(&ini, |t| t.registry = format!("{path}|goes"));
    for (name, bytes) in [("a", "first"), ("b", "2nd"), ("c", "3")] {
        write(&w.roaming(&format!(r"Editor\{name}.tmp")), bytes.as_bytes());
    }
    let (look, looked) = w.look();
    assert_eq!((looked.all.files, looked.all.registry), (3, 1));
    // Another program has the first kept copy open, and lets nobody delete it.
    let held = Arc::new(Mutex::new(None));
    let (data, holds) = (w.root.join("data"), held.clone());
    w.programs.when_asked(move |n| {
        if n != 4 {
            return;
        }
        let all = fs::read_dir(kept_folder(&data, 1)).unwrap().flatten();
        let first = all
            .map(|e| e.path())
            .find(|p| fs::read(p).is_ok_and(|b| b == b"first"));
        let open = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(first.expect("kept"));
        *holds.lock().unwrap() = Some(open.unwrap());
    });
    let cleaned = w.clean(look, How::DeleteNow);
    drop(held.lock().unwrap().take().expect("it was held"));
    assert_eq!(
        (cleaned.stuck.files, cleaned.clean),
        (1, Some(1)),
        "{cleaned:?}"
    );
    let program = cleaned
        .items
        .iter()
        .position(|i| i.label.contains("Program"));
    assert_eq!(
        fates(&w.files(Of::Item(program.unwrap()))),
        [
            ("a.tmp", Fate::Stuck),
            ("b.tmp", Fate::Deleted),
            ("c.tmp", Fate::Deleted)
        ]
    );
    assert!(cleaned.still_told, "{cleaned:?}");
}

/// While deleting for good is closed, nobody can order it: not a deletion, and not a clean that ends in
/// one, which then doesn't clean either.
#[test]
fn closed_deleting_for_good_deletes_nothing() {
    let mut w = world(|t| t.deletes = false);
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"tmp");
    let (look, _) = w.look();
    let why = w.failed(|c, n| c.clean(n, look, How::DeleteNow));
    assert_eq!(why, Failed::Inside);
    assert!(tmp.exists());
    let clean = w.cleaned();
    assert_eq!(
        w.failed(|c, n| c.delete_for_good(n, vec![clean])),
        Failed::Inside
    );
    assert_eq!(
        w.failed(|c, n| c.put_back_anyway(n, vec![])),
        Failed::Inside
    );
    assert_eq!(w.undo(vec![clean]).files, 1, "it was still kept");
}

/// What a person's own folder or Mister Cleaner's own has is never taken, whatever an item says.
#[test]
fn personal_folders_and_our_own_stay() {
    let ini = r"
[Cache *]
LangSecRef=3021
FileKey1=%UserProfile%|*.log|RECURSE
FileKey2=%SystemDrive%\Mister Cleaner|*.log|RECURSE
";
    let mut w = world_of(ini, |_| {});
    let goes = w.local(r"Cache\one.log");
    let mine = w.root.join(r"Users\tester\Documents\mine.log");
    let own = w.root.join(r"Mister Cleaner\own.log");
    for path in [&goes, &mine, &own] {
        write(path, b"log");
    }
    let (look, looked) = w.look();
    assert_eq!(looked.all.files, 1, "{looked:?}");
    let cleaned = w.clean(look, How::DeleteNow);
    assert_eq!(cleaned.all.files, 1);
    assert_eq!(cleaned.all.left, [(Why::Refused, 1)], "the personal one");
    assert!(!goes.exists() && mine.exists() && own.exists());
}

/// What was never saved, and notes, stay also when a definition asks for all of it: no app has to run.
#[test]
fn what_was_never_saved_stays_whatever_a_definition_says() {
    let ini = "[All *]\nLangSecRef=3021\nFileKey1=%LocalAppData%|*|RECURSE\nFileKey2=%AppData%|*|RECURSE\n";
    let mut w = world_of(ini, |_| {});
    let ise = r"Microsoft_Corporation\PowerShell_ISE.exe_StrongName_x\3.0.0.0";
    // Beside them, and cleaned: the places aren't wider than they have to be.
    let goes = [
        w.local(r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\AC\made"),
        w.local(&format!(r"{ise}\user.config")),
        w.roaming(r"Microsoft\Word\made.tmp"),
        w.roaming(r"Microsoft\Word\B123\made.tmp"),
    ];
    let notes = w
        .local(r"Packages\Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe\LocalState\plum.sqlite-wal");
    let mine = [
        w.local(r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\TabState\a.bin"),
        w.local(r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\WindowState\a.bin"),
        w.local(r"Packages\Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe\LocalState\a.m4a"),
        w.local(r"Microsoft\Office\UnsavedFiles\Letter.asd"),
        w.local(r"Comms\UnistoreDB\store.vol"),
        w.roaming(r"Microsoft\Sticky Notes\StickyNotes.snt"),
        w.local(r"Packages\Microsoft.ScreenSketch_8wekyb3d8bbwe\TempState\Snips\a.png"),
        w.local(r"Packages\MicrosoftWindows.Client.CBS_cw5n1h2txyewy\TempState\ScreenClip\a.png"),
        w.local(&format!(r"{ise}\AutoSaveFiles\Untitled1.ps1")),
        w.local(&format!(r"{ise}\AutoSaveInformation\1.xml")),
        w.roaming(r"Microsoft\Word\AutoRecovery save of A.asd"),
        w.roaming(r"Microsoft\Word\B123\AutoRecovery save of B.ASD"),
        notes,
    ];
    for path in mine.iter().chain(&goes) {
        write(path, b"text");
    }
    let (look, _) = w.look();
    let cleaned = w.clean(look, How::DeleteNow);
    assert_eq!(cleaned.all.files, goes.len() as u64, "{cleaned:?}");
    for path in &goes {
        assert!(!path.exists(), "{}", path.display());
    }
    for path in &mine {
        assert!(path.exists(), "{}", path.display());
    }
}

/// Nothing is even looked at when a folder that must be left alone can't be told, or for a test
/// profile, whose registry is made up.
#[test]
fn nothing_is_cleaned_without_knowing_whose_it_is() {
    let mut w = world(|t| t.no_documents = true);
    let rows = w.rows.clone();
    let why = w.failed(|c, n| c.look(n, rows));
    assert_eq!(why, Failed::Folder("Documents".into()));
    let mut w = world(|t| t.own = false);
    let rows = w.rows.clone();
    assert_eq!(w.failed(|c, n| c.look(n, rows)), Failed::Inside);
}

/// A second Mister Cleaner has the journal: nothing is changed, the reason is said, and the look isn't
/// lost for the journal's sake but asked anew.
#[test]
fn a_second_copy_stops_a_clean() {
    let mut w = world(|_| {});
    let tmp = w.roaming(r"Editor\a.tmp");
    write(&tmp, b"tmp");
    let (look, _) = w.look();
    let config = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: w.root.join("data"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    };
    let system = Win32System::with_person_top(&w.root);
    let second = tried_in(Act::Clean, system, config).unwrap();
    assert_eq!(w.failed(|c, n| c.clean(n, look, How::Keep)), Failed::Busy);
    assert_eq!(w.failed(|c, n| c.ask_past(n)), Failed::Busy);
    assert_eq!(w.failed(|c, n| c.undo(n, vec![1])), Failed::Busy);
    assert!(tmp.exists());
    drop(second);
    let rows = w.rows.clone();
    assert!(matches!(w.ask(|c, n| c.look(n, rows)), News::Looked(_)));
}

/// Entries of the person's own registry go and come back with their data; one that changed since stays.
#[test]
fn registry_entries_go_and_come_back() {
    let key = TestKey::new();
    let mut sys = Win32System::new();
    let value = mcl_changes::RegValue::dword(7);
    for name in ["goes", "changes"] {
        sys.reg_set_value(&key.0, name, &value).unwrap();
    }
    let path = format!(r"HKCU\{}", key.0.path);
    let ini =
        format!("[Entries *]\nLangSecRef=3021\nRegKey1={path}|goes\nRegKey2={path}|changes\n");
    let listed = format!("{path}|goes\n{path}|changes");
    let mut w = world_of(&ini, |t| t.registry = listed);
    let (look, looked) = w.look();
    assert_eq!(looked.all.registry, 2, "{looked:?}");
    let other = mcl_changes::RegValue::dword(8);
    sys.reg_set_value(&key.0, "changes", &other).unwrap();
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(
        (cleaned.all.registry, &cleaned.all.left_registry[..]),
        (1, &[(Why::Changed, 1)][..]),
        "{cleaned:?}"
    );
    assert_eq!(sys.reg_value(&key.0, "goes").unwrap(), None);
    assert_eq!(sys.reg_value(&key.0, "changes").unwrap(), Some(other));
    let back = w.undo(vec![cleaned.clean.unwrap()]);
    assert_eq!((back.registry, &back.left_registry[..]), (1, &[][..]));
    assert_eq!(sys.reg_value(&key.0, "goes").unwrap(), Some(value));
}

/// A database goes whole with its side files, or not at all: also when a program opens one of them, or
/// changes it, between the look and the clean.
#[test]
fn a_database_goes_whole_or_stays_whole() {
    let ini = "[Cache *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|data.db\n";
    let mut head = b"SQLite format 3\0".to_vec();
    head.resize(512, 0);
    for case in ["free", "open", "changed"] {
        let mut w = world_of(ini, |t| t.databases = true);
        let all =
            ["data.db", "data.db-wal", "data.db-shm"].map(|n| w.local(&format!(r"Cache\{n}")));
        write(&all[0], &head);
        write(&all[1], b"wal");
        write(&all[2], b"shm");
        let (look, looked) = w.look();
        assert_eq!((looked.all.files, looked.added), (3, 2), "{looked:?}");
        let open = match case {
            "open" => Some(fs::File::open(&all[2]).unwrap()),
            "changed" => {
                write(&all[2], b"longer now");
                None
            }
            _ => None,
        };
        let cleaned = w.clean(look, How::Keep);
        drop(open);
        let there = all.iter().filter(|p| p.exists()).count();
        assert_eq!(
            there,
            if case == "free" { 0 } else { 3 },
            "{case}: {cleaned:?}"
        );
        assert_eq!(cleaned.all.files, 3 - there as u64, "{case}");
        if case != "free" {
            let left: u64 = cleaned.all.left.iter().map(|(_, n)| n).sum();
            assert_eq!((left, cleaned.clean), (3, None), "{case}: {cleaned:?}");
        }
    }
}

/// A set inside another, or across its end, is a fault of ours that the engine doesn't refuse: nothing is
/// cleaned then, and the look can't be confirmed.
#[test]
fn sets_that_overlap_start_no_clean() {
    // Item by item: the database's three files are 1 to 3, the others 4 and 5.
    let ini = "[Cache *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|data.db\n\
               [Logs *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|*.log\n";
    let mut head = b"SQLite format 3\0".to_vec();
    head.resize(512, 0);
    let (good, bad) = (true, false);
    for (more, fine) in [
        (vec![(4, 5)], good),
        (vec![(4, 4), (5, 5)], good),
        (vec![(2, 2)], bad),
        (vec![(1, 5)], bad),
        (vec![(3, 4)], bad),
        (vec![(1, 3)], bad),
        (vec![(4, 5), (5, 5)], bad),
        (vec![(5, 6)], bad),
        (vec![(5, 4)], bad),
        (vec![(0, 0)], bad),
    ] {
        let mut w = world_of(ini, |t| {
            t.databases = true;
            t.more_sets = more.clone();
        });
        let names = ["data.db", "data.db-wal", "data.db-shm", "a.log", "b.log"];
        let all = names.map(|n| w.local(&format!(r"Cache\{n}")));
        write(&all[0], &head);
        for path in &all[1..] {
            write(path, b"more");
        }
        let rows = w.rows.clone();
        let mut number = 0;
        let told = w.ask(|real, n| {
            number = n;
            real.look(n, rows);
        });
        match told {
            News::Looked(looked) if fine => assert_eq!(looked.all.files, 5, "{more:?}"),
            News::Failed(Failed::Inside) if !fine => {
                let again = w.failed(|real, n| real.clean(n, number, How::Keep));
                assert_eq!(again, Failed::Inside, "{more:?}");
            }
            other => panic!("{more:?}: {other:?}"),
        }
        assert!(all.iter().all(|p| p.exists()), "{more:?}");
    }
}

/// While databases stay, they are told apart and in no other number.
#[test]
fn databases_stay_and_are_told() {
    let ini = "[Cache *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|*\n";
    let mut w = world_of(ini, |_| {});
    let db = w.local(r"Cache\data.db");
    let mut head = b"SQLite format 3\0".to_vec();
    head.resize(512, 0);
    write(&db, &head);
    write(&w.local(r"Cache\one.log"), b"one");
    let (look, looked) = w.look();
    assert_eq!(
        (looked.databases, looked.all.files),
        ((1, 512), 1),
        "{looked:?}"
    );
    assert_eq!(looked.all.left, []);
    let cleaned = w.clean(look, How::Keep);
    assert_eq!((cleaned.databases, cleaned.all.files), ((1, 512), 1));
    assert!(db.exists());
}

/// A file that two items take counts for the first, and the other says so.
#[test]
fn a_shared_file_counts_once() {
    let ini = "[Cache *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|*.log\n\
               [Logs *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Cache|one.*\n";
    let mut w = world_of(ini, |_| {});
    write(&w.local(r"Cache\one.log"), b"one");
    let (look, looked) = w.look();
    assert_eq!(looked.all.files, 1);
    let shared: Vec<_> = looked
        .goes
        .iter()
        .map(|g| (g.what.files, g.shared))
        .collect();
    assert_eq!(shared, [(1, 0), (0, 1)], "{looked:?}");
    let counted = |c: &Cleaned| -> Vec<_> {
        let items = c.items.iter();
        items.map(|i| (i.counts.files, i.shared)).collect()
    };
    let cleaned = w.clean(look, How::Keep);
    assert_eq!(counted(&cleaned), [(1, 0), (0, 1)], "{cleaned:?}");
    // One that stayed after all isn't counted with the other item either.
    write(&w.local(r"Cache\one.log"), b"two");
    let (look, _) = w.look();
    write(&w.local(r"Cache\one.log"), b"another one");
    let cleaned = w.clean(look, How::Keep);
    assert!(cleaned.items.iter().all(|i| i.shared == 0), "{cleaned:?}");
    assert!(w.local(r"Cache\one.log").exists());
}

/// A file that a running program's item counts stays, so no other item says that it goes with that one.
#[test]
fn a_shared_file_of_a_running_program_goes_with_nobody() {
    let ini = "[Program *]\nLangSecRef=3021\nFileKey1=%AppData%\\Editor|*.tmp\n\
               [Temps *]\nLangSecRef=3021\nFileKey1=%AppData%\\Editor|a.*\n";
    for runs in [false, true] {
        let mut w = world_of(ini, |_| {});
        let tmp = w.roaming(r"Editor\a.tmp");
        write(&tmp, b"tmp");
        if runs {
            w.programs.runs("editor.exe", true);
        }
        let (look, looked) = w.look();
        let shared: u64 = looked.goes.iter().map(|g| g.shared).sum();
        assert_eq!(shared, u64::from(!runs), "{looked:?}");
        assert_eq!(looked.all.files, u64::from(!runs), "{looked:?}");
        let cleaned = w.clean(look, How::Keep);
        let shared: u64 = cleaned.items.iter().map(|i| i.shared).sum();
        assert_eq!(shared, u64::from(!runs), "{cleaned:?}");
        assert_eq!(tmp.exists(), runs);
    }
}

/// The thread fails in the middle of a clean: nobody says that nothing was changed, and what was done
/// is found again.
#[test]
fn a_panic_never_says_that_nothing_was_changed() {
    let mut w = world(|_| {});
    let tmp: Vec<PathBuf> = (0..3)
        .map(|n| w.roaming(&format!(r"Editor\{n}.tmp")))
        .collect();
    for path in &tmp {
        write(path, b"tmp");
    }
    let (look, _) = w.look();
    w.programs
        .when_asked(|n| assert!(n != 3, "a made-up failure"));
    let news = w.ask(|c, n| c.clean(n, look, How::Keep));
    assert_eq!(news, News::Unfinished(Failed::Inside));
    assert!(w.real.progress().is_none(), "it isn't at work any more");
    w.programs.with(|p| p.hook = None);
    let went = tmp.iter().filter(|p| !p.exists()).count() as u64;
    let past = w.past();
    let told: u64 = past.iter().map(|p| p.files).sum();
    assert_eq!(told, went, "{past:?}");
    for clean in past.iter().map(|p| p.clean).collect::<Vec<_>>() {
        w.undo(vec![clean]);
    }
    assert!(tmp.iter().all(|p| p.exists()));
}

/// The definitions people get: Firefox's cache goes while Firefox is closed, with its name when it runs, and
/// its bookmarks stay in both.
#[test]
fn the_real_firefox_item_cleans_its_cache() {
    let rows = || {
        vec![Selected {
            label: "Firefox - Internet Cache".into(),
            defs: vec!["bleachbit/firefox/cache".into()],
        }]
    };
    for runs in [false, true] {
        let defs = &mcl_cleaners::definitions().items[..];
        let mut w = world_with(defs, rows(), |_| {});
        let profile = r"Mozilla\Firefox\Profiles\a.default";
        let cached = w.local(&format!(r"{profile}\cache2\entries\0A1B"));
        let places = w.roaming(&format!(r"{profile}\places.sqlite"));
        write(&cached, b"cached");
        // Firefox leaves it there when it is closed. A profile without it keeps all its files.
        write(&w.roaming(&format!(r"{profile}\parent.lock")), b"");
        write(&places, b"SQLite format 3\0 the bookmarks");
        if runs {
            w.programs.runs("firefox.exe", true);
        }
        let (look, looked) = w.look();
        assert_eq!(looked.open.len(), usize::from(runs), "{looked:?}");
        assert_eq!(looked.all.files, u64::from(!runs), "{looked:?}");
        let cleaned = w.clean(look, How::Keep);
        assert_eq!(cleaned.all.files, u64::from(!runs), "{cleaned:?}");
        assert_eq!(cached.exists(), runs);
        assert!(places.exists());
    }
}

/// How long the most files that go at once take: by themselves, a program's, and a browser's with its lock
/// file. `--ignored --nocapture`, in a release build. Measured and told, held against nothing.
#[test]
#[ignore = "a measurement, some minutes long"]
fn how_long_many_files_take() {
    let files: usize = std::env::var("MCL_TEST_FILES").map_or(50_000, |n| n.parse().unwrap());
    let firefox = r"Mozilla\Firefox\Profiles\a.default";
    for what in ["files", "of a program", "of Firefox"] {
        let mut w = match what {
            "of Firefox" => {
                let row = Selected {
                    label: "Firefox - Cache".into(),
                    defs: vec!["bleachbit/firefox/cache".into()],
                };
                world_with(&mcl_cleaners::definitions().items, vec![row], |_| {})
            }
            _ => world(|_| {}),
        };
        let (dir, end) = match what {
            "files" => (w.local("Cache"), ".log"),
            "of a program" => (w.roaming("Editor"), ".tmp"),
            _ => (w.local(&format!(r"{firefox}\cache2\entries")), ""),
        };
        write(&w.roaming(&format!(r"{firefox}\parent.lock")), b"");
        for n in 0..files {
            write(&dir.join(format!("{n:08X}{end}")), &[n as u8; 4096]);
        }
        let mut times = Vec::new();
        let mut timed = |what: &str, from: Instant| {
            times.push(format!("{what} {:.1} s", from.elapsed().as_secs_f32()));
        };
        let from = Instant::now();
        let (look, looked) = w.look();
        timed("look", from);
        assert_eq!(looked.all.files, files as u64);
        // Asked right before the first set moves; plain files aren't asked about.
        let first = Arc::new(Mutex::new(None));
        let at = first.clone();
        w.programs.when_asked(move |_| {
            at.lock().unwrap().get_or_insert_with(Instant::now);
        });
        let from = Instant::now();
        let cleaned = w.clean(look, How::Keep);
        timed("clean", from);
        w.programs.when_asked(|_| {});
        let before = first.lock().unwrap().map(|at| at - from);
        assert_eq!(cleaned.all.files, files as u64);
        let from = Instant::now();
        assert_eq!(w.past().len(), 1);
        timed("past cleans", from);
        let from = Instant::now();
        assert_eq!(w.undo(vec![cleaned.clean.unwrap()]).files, files as u64);
        timed("undo", from);
        println!(
            "{files} {what}: {}, first moved after {before:?}",
            times.join(", ")
        );
    }
}
