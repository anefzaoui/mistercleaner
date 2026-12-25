//! A fix and its undo on the change engine's simulated Windows, with a scan of the same.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;

use mcl_changes::fake::{FakeSystem, Op, SID};
use mcl_changes::{Config, NamedValue, RegKey, RegRoot, RegTree, RegValue, Side};
use mcl_registry::fake::{FakePc, hkcu, hklm};
use mcl_registry::{Check, Listed, There, Unread, scan};
use tempfile::TempDir;

use super::*;
use crate::cleaning::clean::{Held, PastState};

const NOW: &str = r"Software\Microsoft\Windows\CurrentVersion";

/// What a test does when an entry is judged, by how many were before it.
type Hook = Box<dyn Fn(usize, &World)>;

/// A PC: the registry of the engine's simulated Windows, the files of the rules' made-up one.
struct World {
    tmp: TempDir,
    fake: FakeSystem,
    files: RefCell<FakePc>,
    judged: Cell<usize>,
    hook: RefCell<Option<Hook>>,
    clock: Cell<Duration>,
    progress: Arc<RunProgress>,
}

/// Its files are asked once for each entry that is judged.
impl Pc for World {
    fn two_views(&self) -> bool {
        true
    }
    fn windows(&self) -> Option<String> {
        self.files.borrow().windows.clone()
    }
    fn expand(&self, text: &str) -> String {
        self.files.borrow().expand(text)
    }
    fn account_classes(&self) -> Result<RegKey, Unread> {
        Ok(classes())
    }
    fn roams(&self) -> bool {
        self.files.borrow().roams()
    }
    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        self.told();
        Ok(Listed {
            items: self.export(key)?.map_or(Vec::new(), |t| t.values),
            ..Listed::default()
        })
    }
    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        let tree = self.export(key)?.unwrap_or_default();
        Ok(Listed {
            items: tree.subkeys.into_iter().map(|k| k.name).collect(),
            ..Listed::default()
        })
    }
    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        Ok(self.export(key)?.is_some())
    }
    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        self.told();
        self.export(key)
    }
    fn at(&self, path: &str) -> There {
        self.files.borrow().at(path)
    }
    fn program(&self, command: &str) -> There {
        self.files.borrow().program(command)
    }
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let fake = FakeSystem::new();
        fake.put_dir(tmp.path());
        World {
            tmp,
            fake,
            files: RefCell::default(),
            judged: Cell::new(0),
            hook: RefCell::new(None),
            clock: Cell::new(Duration::ZERO),
            progress: RunProgress::new(),
        }
    }

    /// As a [`Pc`] reads: through no link key.
    fn export(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        self.fake.reg_export_key(key).map_err(|_| Unread)
    }

    fn told(&self) {
        let n = self.judged.replace(self.judged.get() + 1);
        if let Some(hook) = self.hook.borrow().as_ref() {
            hook(n, self);
        }
    }

    /// From here on, `hook` runs when an entry is judged.
    fn when_judged(&self, hook: impl Fn(usize, &World) + 'static) {
        self.judged.set(0);
        *self.hook.borrow_mut() = Some(Box::new(hook));
    }

    fn dir(&self) -> PathBuf {
        self.tmp.path().join("changes")
    }

    fn open(&self) -> Engine<FakeSystem> {
        let config = Config {
            side: Side::Person {
                places: Vec::new(),
                personal: Vec::new(),
            },
            dir: self.dir(),
            protected_paths: vec![self.tmp.path().to_owned()],
            protected_keys: vec![hkcu(&format!(r"{NOW}\Uninstall\Mister Cleaner"))],
        };
        Engine::open(self.fake.clone(), config).unwrap().0
    }

    /// What starts with Windows and isn't there: a value.
    fn start(&self, name: &str) {
        let text = format!(r#""C:\Gone\{name}.exe""#);
        self.fake.put_value(&run_key(), name, RegValue::sz(&text));
    }

    /// A program that isn't there any more: a key with a key in it.
    fn program(&self, name: &str) -> RegKey {
        let key = hkcu(&format!(r"{NOW}\Uninstall\{name}"));
        let folder = format!(r"C:\Gone\{name}");
        let uninstall = format!(r#""{folder}\uninstall.exe""#);
        for (value, text) in [
            ("DisplayName", name),
            ("UninstallString", &uninstall),
            ("InstallLocation", &folder),
        ] {
            self.fake.put_value(&key, value, RegValue::sz(text));
        }
        key
    }

    fn order(&self, checks: &[Check]) -> Order {
        let report = scan(self, checks, &mut |_| true);
        Order::of(report.findings).0
    }

    fn fix(&self, engine: &mut Engine<FakeSystem>, order: &Order) -> Fixed {
        self.fix_with(engine, order, Exclusions::default(), &mut |_| {})
    }

    fn fix_with(
        &self,
        engine: &mut Engine<FakeSystem>,
        order: &Order,
        exclusions: Exclusions,
        on: &mut dyn FnMut(usize),
    ) -> Fixed {
        let start = Instant::now();
        let with = With {
            pc: self,
            exclusions,
            file: Some("copy.reg"),
            progress: &self.progress,
            now: &|| start + self.clock.get(),
            on,
        };
        fix(engine, order, with)
    }

    fn started(&self, name: &str) -> bool {
        self.fake.value(&run_key(), name).is_some()
    }
}

/// The key that `HKCU\Software\Classes` leads to, in the simulated Windows too.
fn classes() -> RegKey {
    RegKey::new(RegRoot::Users, &format!("{SID}_Classes"))
}

fn run_key() -> RegKey {
    hkcu(&format!(r"{NOW}\Run"))
}

/// The entry of `order` with this in its data.
fn at(order: &Order, data: &str) -> usize {
    let found = order.entries().iter().position(|f| f.data.contains(data));
    found.unwrap()
}

const BOTH: [Check; 2] = [Check::Startup, Check::Applications];

#[test]
fn a_fix_and_its_undo_leave_the_registry_as_it_was() {
    let w = World::new();
    w.start("One");
    w.start("Two");
    let boat = w.program("Paper Boat");
    w.fake
        .put_value(&boat.child("Parts"), "", RegValue::dword(7));
    let before = w.fake.snapshot();
    let order = w.order(&BOTH);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, vec![Became::Fixed; order.entries().len()]);
    assert_eq!(fixed.ended, None);
    assert!(!w.started("One") && !w.fake.key_exists(&boat));
    let back = undo(&mut engine, &w, fixed.run, None);
    assert_eq!((back.back, back.out), (order.entries().len(), vec![]));
    assert_eq!(w.fake.snapshot(), before);
    // Once more: nothing is left to put back, and nothing is said to be.
    assert_eq!(undo(&mut engine, &w, fixed.run, None), PutBack::default());
}

/// The program of the second entry is there again when it is judged, after the preview was made.
/// Its value is byte for byte the same, so only the judging can tell.
#[test]
fn a_file_that_is_back_after_the_preview_keeps_its_entry() {
    let w = World::new();
    ["One", "Two", "Three"].iter().for_each(|n| w.start(n));
    let order = w.order(&[Check::Startup]);
    assert_eq!(order.entries().len(), 3);
    let two = at(&order, "Two");
    w.when_judged(move |n, w| {
        if n == two {
            w.files.borrow_mut().put(r"C:\Gone\Two.exe");
        }
    });
    let fixed = w.fix(&mut w.open(), &order);
    let mut wanted = vec![Became::Fixed; 3];
    wanted[two] = Became::Left(Why::Changed);
    assert_eq!(fixed.became, wanted);
    assert!(w.started("Two") && !w.started("One") && !w.started("Three"));
}

/// The first entry's program comes back while the group is judged once more, without the second.
#[test]
fn every_new_preview_is_judged_whole() {
    let w = World::new();
    ["One", "Two", "Three"].iter().for_each(|n| w.start(n));
    let order = w.order(&[Check::Startup]);
    let first = order.entries()[0].data.clone();
    let second = order.entries()[1].data.clone();
    let file = |data: &str| data.trim_matches('"').to_owned();
    w.when_judged(move |n, w| match n {
        1 => w.files.borrow_mut().put(&file(&second)),
        3 => w.files.borrow_mut().put(&file(&first)),
        _ => {}
    });
    let fixed = w.fix(&mut w.open(), &order);
    let left = Became::Left(Why::Changed);
    assert_eq!(fixed.became, vec![left, left, Became::Fixed]);
}

#[test]
fn an_entry_that_changed_or_went_since_the_scan_is_said_so() {
    let w = World::new();
    ["Changed", "Went", "Same"].iter().for_each(|n| w.start(n));
    let boat = w.program("Boat");
    let order = w.order(&BOTH);
    let other = RegValue::sz(r#""C:\Gone\Other.exe""#);
    w.fake.put_value(&run_key(), "Changed", other.clone());
    let mut fake = w.fake.clone();
    fake.reg_delete_value(&run_key(), "Went").unwrap();
    w.fake.put_value(&boat, "New", RegValue::dword(1));
    let fixed = w.fix(&mut w.open(), &order);
    let became = |data| fixed.became[at(&order, data)];
    assert_eq!(became("Changed"), Became::Left(Why::Changed));
    assert_eq!(became("Went"), Became::Gone);
    assert_eq!(became("Same"), Became::Fixed);
    assert_eq!(became("Boat"), Became::Left(Why::Changed));
    assert_eq!(w.fake.value(&run_key(), "Changed"), Some(other));
    assert!(w.fake.key_exists(&boat));
}

/// Windows refuses the second of four: it is left, the others go, all in one run.
#[test]
fn after_a_refused_entry_the_rest_goes_on() {
    let w = World::new();
    ["One", "Two", "Three", "Four"]
        .iter()
        .for_each(|n| w.start(n));
    let before = w.fake.snapshot();
    let order = w.order(&[Check::Startup]);
    let denied = SysError::new(ErrorKind::AccessDenied, "denied").with_code(5);
    w.fake.fail(Op::DeleteValue, 1, denied);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    let mut wanted = vec![Became::Fixed; 4];
    wanted[1] = Became::Left(Why::Refused);
    assert_eq!((fixed.became, fixed.ended), (wanted, None));
    assert_eq!(batches_of(&engine, fixed.run).len(), 2);
    assert_eq!(undo(&mut engine, &w, fixed.run, None).back, 3);
    assert_eq!(w.fake.snapshot(), before);
}

/// A key of which only a part went isn't "left", and its undo is there though nothing else went.
#[test]
fn a_key_that_went_partly_is_said_so_and_comes_back() {
    let w = World::new();
    let boat = w.program("Boat");
    for part in ["A", "B"] {
        w.fake.put_value(&boat.child(part), "x", RegValue::dword(1));
    }
    let before = w.fake.snapshot();
    let order = w.order(&[Check::Applications]);
    w.fake.fail_key_delete_partway();
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, vec![Became::Partly]);
    assert!(fixed.can_undo());
    assert_ne!(w.fake.snapshot(), before);
    assert_eq!(undo(&mut engine, &w, fixed.run, None).out, vec![]);
    assert_eq!(w.fake.snapshot(), before);
}

/// No file can be made where the engine keeps what an undo of a key needs, as on a full disk: the
/// fix ends there, and what wasn't reached is said so.
#[cfg(windows)]
#[test]
fn without_room_for_a_keys_copy_the_fix_ends() {
    use std::os::windows::process::CommandExt;
    let w = World::new();
    w.start("One");
    let keys = ["A", "B"].map(|n| w.program(n));
    let order = w.order(&BOTH);
    let mut engine = w.open();
    let status = std::process::Command::new("icacls")
        .arg(w.dir().join(mcl_changes::HOLDING))
        // Everyone: no new files, folders as before.
        .args(["/deny", "*S-1-1-0:(OI)(CI)(WD)"])
        .creation_flags(0x0800_0000)
        .stdout(std::process::Stdio::null())
        .status();
    assert!(status.unwrap().success());
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.ended, Some(Ended::NoCopy));
    assert!(keys.iter().all(|k| w.fake.key_exists(k)));
    for name in ["A", "B"] {
        assert_eq!(fixed.became[at(&order, name)], Became::NotReached);
    }
}

/// Judging that takes long, on a sleeping disk: the group goes with what it has, and the rest is
/// judged anew. All of it goes in the end.
#[test]
fn a_group_that_takes_long_is_closed_early() {
    let w = World::new();
    ["One", "Two", "Three", "Four", "Five"]
        .iter()
        .for_each(|n| w.start(n));
    let order = w.order(&[Check::Startup]);
    w.when_judged(|_, w| w.clock.set(w.clock.get() + Duration::from_millis(600)));
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!((fixed.became, fixed.ended), (vec![Became::Fixed; 5], None));
    assert!(batches_of(&engine, fixed.run).len() > 1);
}

#[test]
fn a_fix_that_is_stopped_says_what_it_didnt_reach() {
    let w = World::new();
    for n in 0..GROUP + 3 {
        w.start(&format!("N{n:02}"));
    }
    let order = w.order(&[Check::Startup]);
    let mut engine = w.open();
    let stop = w.progress.clone();
    let fixed = w.fix_with(&mut engine, &order, Exclusions::default(), &mut |done| {
        if done > 0 {
            stop.stop();
        }
    });
    assert_eq!(fixed.ended, Some(Ended::Stopped));
    assert_eq!(fixed.count(Became::Fixed), GROUP);
    assert_eq!(fixed.count(Became::NotReached), 3);
}

/// Stop pressed while the second of five goes: that one is finished, and no other goes, though all
/// five are one group. What went comes back.
#[test]
fn a_stop_ends_the_fix_after_the_entry_it_is_at() {
    let w = World::new();
    ["One", "Two", "Three", "Four", "Five"]
        .iter()
        .for_each(|n| w.start(n));
    let before = w.fake.snapshot();
    let order = w.order(&[Check::Startup]);
    let stop = w.progress.clone();
    w.fake.before_op(Op::DeleteValue, 1, move |_| stop.stop());
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    let (out, not) = (Became::Fixed, Became::NotReached);
    assert_eq!(fixed.became, [out, out, not, not, not]);
    assert_eq!(fixed.ended, Some(Ended::Stopped));
    assert_eq!(undo(&mut engine, &w, fixed.run, None).back, 2);
    assert_eq!(w.fake.snapshot(), before);
}

/// Stop pressed while the entries are judged: nothing goes.
#[test]
fn a_stop_while_judging_leaves_all() {
    let w = World::new();
    ["One", "Two", "Three"].iter().for_each(|n| w.start(n));
    let before = w.fake.snapshot();
    let order = w.order(&[Check::Startup]);
    w.when_judged(|n, w| {
        if n == 1 {
            w.progress.stop();
        }
    });
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, [Became::NotReached; 3]);
    assert_eq!(fixed.ended, Some(Ended::Stopped));
    assert_eq!(engine.batches().count(), 0);
    assert_eq!(w.fake.snapshot(), before);
}

#[test]
fn what_is_excluded_or_mister_cleaners_own_stays() {
    let w = World::new();
    w.program("Mister Cleaner");
    let mine = w.program("Mine");
    w.program("Boat");
    let order = w.order(&[Check::Applications]);
    let exclusions = Exclusions {
        paths: Vec::new(),
        keys: vec![mine],
    };
    let fixed = w.fix_with(&mut w.open(), &order, exclusions, &mut |_| {});
    let became = |data| fixed.became[at(&order, data)];
    assert_eq!(became("Mister Cleaner"), Became::Left(Why::Own));
    assert_eq!(became("Mine"), Became::Left(Why::Excluded));
    assert_eq!(became("Boat"), Became::Fixed);
}

/// Everyone's entries can't be ordered, and the engine of the person's side refuses them itself.
#[test]
fn everyones_entries_stay() {
    let w = World::new();
    w.start("One");
    let everyones = hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run");
    let text = RegValue::sz(r#""C:\Gone\All.exe""#);
    w.fake.put_value(&everyones, "All", text.clone());
    let report = scan(&w, &[Check::Startup], &mut |_| true);
    assert_eq!(report.findings.len(), 2);
    let (order, others) = Order::of(report.findings.clone());
    assert_eq!((order.entries().len(), others), (1, 1));
    let forced = Order(report.findings);
    let fixed = w.fix(&mut w.open(), &forced);
    let mut became = fixed.became;
    became.sort_by_key(|b| *b == Became::Fixed);
    assert_eq!(became, [Became::Left(Why::Refused), Became::Fixed]);
    assert_eq!(w.fake.value(&everyones, "All"), Some(text));
}

/// Three batches of one run, one entry of the middle one undone before, and one whose place is
/// taken again: that one stays, by name.
#[test]
fn the_undo_of_a_run_is_that_of_all_its_batches() {
    let w = World::new();
    ["One", "Two", "Three", "Four", "Five"]
        .iter()
        .for_each(|n| w.start(n));
    let order = w.order(&[Check::Startup]);
    w.when_judged(|_, w| w.clock.set(w.clock.get() + Duration::from_millis(600)));
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    let batches = batches_of(&engine, fixed.run);
    assert_eq!(batches.len(), 3, "{batches:?}");
    let one = undo(&mut engine, &w, fixed.run, Some(&[2]));
    assert_eq!((one.back, one.out), (1, vec![]));
    w.fake.put_value(&run_key(), "Five", RegValue::sz("new"));
    let all = undo(&mut engine, &w, fixed.run, None);
    assert_eq!(all.back, 3);
    let name = format!("{}, Five", run_key());
    assert_eq!(all.out, vec![(name, StaysOut::InPlace)]);
    assert_eq!(w.fake.value(&run_key(), "Five"), Some(RegValue::sz("new")));
}

/// The undo of one fix never takes another's, nor what another page did under the same number.
#[test]
fn a_fix_has_a_number_of_its_own() {
    let w = World::new();
    let mut engine = w.open();
    let mut runs = Vec::new();
    for name in ["One", "Two"] {
        w.start(name);
        runs.push(w.fix(&mut engine, &w.order(&[Check::Startup])).run);
    }
    assert_ne!(runs[0], runs[1]);
    undo(&mut engine, &w, runs[0], None);
    assert!(w.started("One") && !w.started("Two"));
}

/// The batches of a fix.
fn batches_of(engine: &Engine<FakeSystem>, run: u64) -> Vec<u64> {
    let own = engine.batches().filter(|b| b.run == Some(run));
    own.map(|b| b.id).collect()
}

fn moment(time: u64) -> Moment {
    Moment {
        year: u16::try_from(time % 1000).unwrap(),
        ..Moment::default()
    }
}

/// What Past fixes lists: each fix with the entries that went, whatever number of batches it took,
/// and what became of them, also after the program was started again.
#[test]
fn past_fixes_are_told_from_the_journal() {
    let w = World::new();
    let mut engine = w.open();
    assert_eq!(past(&engine, &moment), vec![]);
    w.start("One");
    let first = w.fix(&mut engine, &w.order(&[Check::Startup]));
    ["Two", "Three", "Four"].iter().for_each(|n| w.start(n));
    let boat = w.program("Boat");
    let order = w.order(&BOTH);
    let denied = SysError::new(ErrorKind::AccessDenied, "denied").with_code(5);
    // The first of the three values.
    w.fake.fail(Op::DeleteValue, 0, denied);
    let second = w.fix(&mut engine, &order);
    assert_eq!(second.count(Became::Fixed), 3);
    drop(engine);
    let mut engine = w.open();
    let all = past(&engine, &moment);
    let told: Vec<_> = all.iter().map(|p| (p.clean, p.registry, p.state)).collect();
    let kept = PastState::Kept;
    assert_eq!(told, [(second.run, 3, kept), (first.run, 1, kept)]);
    assert_eq!(backup_of(&engine, second.run).as_deref(), Some("copy.reg"));

    let files = entries(&engine, second.run);
    assert_eq!(files.len(), 3);
    let key = files.iter().position(|f| f.value.is_none()).unwrap();
    assert_eq!(files[key].path, boat.to_string());
    let back = undo(&mut engine, &w, second.run, Some(&[key]));
    assert_eq!((back.back, back.out), (1, vec![]));
    assert!(w.fake.key_exists(&boat));
    assert_eq!(entries(&engine, second.run)[key].fate, Fate::Back);
    let held = Held {
        registry: 2,
        ..Held::default()
    };
    assert_eq!(
        past(&engine, &moment)[0].state,
        PastState::PartlyUndone(held)
    );
    undo(&mut engine, &w, second.run, None);
    assert_eq!(past(&engine, &moment)[0].state, PastState::Undone);
}

/// The same entry in two fixes: the first can't come back before the second, and says so.
#[test]
fn a_later_fix_of_the_same_entry_is_undone_first() {
    let w = World::new();
    let mut engine = w.open();
    let runs = [0, 1].map(|_| {
        w.start("One");
        w.fix(&mut engine, &w.order(&[Check::Startup])).run
    });
    let first = undo(&mut engine, &w, runs[0], None);
    assert_eq!(first.back, 0);
    assert_eq!(
        first.out,
        vec![(format!("{}, One", run_key()), StaysOut::Later)]
    );
    assert!(!w.started("One"));
    assert_eq!(undo(&mut engine, &w, runs[1], None).back, 1);
}

/// A program with something in two keys of its own, fixed; the registry before, and the fix.
fn boat_fixed(w: &World, engine: &mut Engine<FakeSystem>) -> (RegKey, String, u64) {
    let boat = w.program("Boat");
    for part in ["A", "B"] {
        w.fake.put_value(&boat.child(part), "x", RegValue::dword(1));
    }
    let before = w.fake.snapshot();
    let fixed = w.fix(engine, &w.order(&[Check::Applications]));
    assert_eq!(fixed.became, [Became::Fixed]);
    (boat, before, fixed.run)
}

/// The first try writes only a part of the key. The next one gives it the rest, also after a
/// restart, for one entry and for the whole fix.
#[test]
fn an_undo_that_stopped_in_the_middle_of_a_key_is_gone_on_with() {
    for only in [None, Some(&[0][..])] {
        let w = World::new();
        let mut engine = w.open();
        let (boat, before, run) = boat_fixed(&w, &mut engine);
        w.fake.fail_import_partway();
        let first = undo(&mut engine, &w, run, only);
        let partly = vec![(boat.to_string(), StaysOut::Partly)];
        assert_eq!((first.back, first.out), (0, partly));
        assert!(w.fake.key_exists(&boat) && w.fake.snapshot() != before);
        drop(engine);
        let mut engine = w.open();
        let second = undo(&mut engine, &w, run, only);
        assert_eq!((second.back, second.out), (1, vec![]));
        assert_eq!(w.fake.snapshot(), before);
        assert_eq!(past(&engine, &moment)[0].state, PastState::Undone);
    }
}

/// The same, but another program wrote in that part since, a value or a key: it stays as it is.
#[test]
fn a_part_with_something_newer_in_it_is_left() {
    let newer: [fn(&World, &RegKey); 4] = [
        |w, boat| w.fake.put_value(boat, "New", RegValue::dword(9)),
        |w, boat| w.fake.put_value(boat, "DisplayName", RegValue::sz("Newer")),
        |w, boat| w.fake.ensure_key(&boat.child("New")),
        |w, boat| {
            let below = boat.child("A");
            w.fake.put_value(&below, "x", RegValue::dword(9));
        },
    ];
    for (n, newer) in newer.iter().enumerate() {
        let w = World::new();
        let mut engine = w.open();
        let (boat, _, run) = boat_fixed(&w, &mut engine);
        w.fake.fail_import_partway();
        undo(&mut engine, &w, run, None);
        newer(&w, &boat);
        let there = w.fake.snapshot();
        let back = undo(&mut engine, &w, run, None);
        let mixed = vec![(boat.to_string(), StaysOut::Mixed)];
        assert_eq!((back.back, back.out), (0, mixed), "{n}");
        assert_eq!(w.fake.snapshot(), there, "{n}");
    }
}

/// Windows stopped a key's removal half way, and the key's program wrote there since: that stays.
/// With nothing newer in it, the rest comes back.
#[test]
fn a_half_removed_key_comes_back_unless_something_newer_is_in_it() {
    for newer in [false, true] {
        let w = World::new();
        let boat = w.program("Boat");
        for part in ["A", "B"] {
            w.fake.put_value(&boat.child(part), "x", RegValue::dword(1));
        }
        let before = w.fake.snapshot();
        let order = w.order(&[Check::Applications]);
        w.fake.fail_key_delete_partway();
        let mut engine = w.open();
        let fixed = w.fix(&mut engine, &order);
        assert_eq!(fixed.became, [Became::Partly]);
        if newer {
            w.fake
                .put_value(&boat, "DisplayName", RegValue::sz("Newer"));
        }
        let there = w.fake.snapshot();
        let back = undo(&mut engine, &w, fixed.run, None);
        if newer {
            assert_eq!(back.out, [(boat.to_string(), StaysOut::Mixed)]);
            assert_eq!(w.fake.snapshot(), there);
        } else {
            assert_eq!((back.back, back.out), (1, vec![]));
            assert_eq!(w.fake.snapshot(), before);
        }
    }
}

/// A value was changed while it was to go, so its removal failed with nothing of ours in its place:
/// an undo doesn't put the old one over it.
#[test]
fn a_value_that_changed_as_it_was_to_go_is_never_written_over() {
    let w = World::new();
    w.start("One");
    w.start("Two");
    let order = w.order(&[Check::Startup]);
    let one = at(&order, "One");
    w.fake.before_op(Op::DeleteValue, one, |fake| {
        fake.put_value(&run_key(), "One", RegValue::sz("newer"));
    });
    let denied = SysError::new(ErrorKind::AccessDenied, "denied").with_code(5);
    w.fake.fail(Op::DeleteValue, one, denied);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became[one], Became::Left(Why::Changed));
    let back = undo(&mut engine, &w, fixed.run, None);
    assert_eq!(back.back, 1);
    assert_eq!(w.fake.value(&run_key(), "One"), Some(RegValue::sz("newer")));
}

/// Each reason in its own words: only what Windows refused is said to be Windows'.
#[test]
fn an_undo_that_failed_isnt_always_windows_fault() {
    let w = World::new();
    let engine = w.open();
    let why = |e| stays_out(&engine, (1, 1), e);
    assert_eq!(
        why(UndoError::Journal("full".into())),
        Some(StaysOut::Notes)
    );
    let link = UndoError::Refused(Refusal::KeyLink);
    assert_eq!(why(link), Some(StaysOut::Unsafe));
    let denied = SysError::new(ErrorKind::AccessDenied, "denied");
    assert_eq!(why(UndoError::System(denied)), Some(StaysOut::Refused));
}

/// The program ended in the middle of a key's removal: what is left gets the rest back.
#[test]
fn a_key_whose_removal_was_cut_off_comes_back() {
    let w = World::new();
    let boat = w.program("Boat");
    for part in ["A", "B"] {
        w.fake.put_value(&boat.child(part), "x", RegValue::dword(1));
    }
    let before = w.fake.snapshot();
    let order = w.order(&[Check::Applications]);
    let mut engine = w.open();
    w.fake.crash_key_delete_partway();
    let cut = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.fix(&mut engine, &order)));
    assert!(cut.is_err());
    drop(engine);
    assert_ne!(w.fake.snapshot(), before);
    let mut engine = w.open();
    let run = past(&engine, &moment)[0].clean;
    let back = undo(&mut engine, &w, run, None);
    assert_eq!((back.back, back.out), (1, vec![]));
    assert_eq!(w.fake.snapshot(), before);
}

/// Another program makes the key right before the undo does: that one stays, by name.
#[test]
fn a_key_made_at_the_last_moment_stays() {
    let w = World::new();
    let mut engine = w.open();
    let (boat, _, run) = boat_fixed(&w, &mut engine);
    let theirs = boat.clone();
    w.fake.before_op(Op::ImportKey, 0, move |fake| {
        fake.put_value(&theirs, "New", RegValue::dword(9));
    });
    let back = undo(&mut engine, &w, run, None);
    let taken = vec![(boat.to_string(), StaysOut::InPlace)];
    assert_eq!((back.back, back.out), (0, taken));
    let tree = w.fake.export(&boat).unwrap();
    assert_eq!((tree.values.len(), tree.subkeys.len()), (1, 0));
}

/// The same of a key of which an undo put back a part: that part stays.
#[test]
fn without_its_copy_a_part_stays_a_part() {
    let w = World::new();
    let mut engine = w.open();
    let (boat, _, run) = boat_fixed(&w, &mut engine);
    w.fake.fail_import_partway();
    undo(&mut engine, &w, run, None);
    let copy = steps_of(&engine, run)[0].1.step.holding.clone().unwrap();
    std::fs::remove_file(engine.holding_dir().join(copy)).unwrap();
    let there = w.fake.snapshot();
    let back = undo(&mut engine, &w, run, None);
    assert_eq!(back.out, [(boat.to_string(), StaysOut::NoCopy)]);
    assert_eq!(w.fake.snapshot(), there);
}

/// The kept copy of a key is gone, by another program or because it was deleted for good.
#[test]
fn without_its_copy_a_key_stays_out() {
    for for_good in [false, true] {
        let w = World::new();
        let mut engine = w.open();
        let (boat, _, run) = boat_fixed(&w, &mut engine);
        let (batch, step) = steps_of(&engine, run)[0];
        let copy = engine
            .holding_dir()
            .join(step.step.holding.as_ref().unwrap());
        assert!(copy.is_file());
        if for_good {
            engine.purge_batch(batch).unwrap();
            assert_eq!(entries(&engine, run)[0].fate, Fate::Deleted);
        } else {
            std::fs::remove_file(copy).unwrap();
        }
        let back = undo(&mut engine, &w, run, Some(&[0]));
        let gone = vec![(boat.to_string(), StaysOut::NoCopy)];
        assert_eq!((back.back, back.out), (0, gone), "for good: {for_good}");
        assert!(!w.fake.key_exists(&boat));
    }
}

#[test]
fn another_accounts_fix_stays_out() {
    let w = World::new();
    w.start("One");
    let mut engine = w.open();
    let run = w.fix(&mut engine, &w.order(&[Check::Startup])).run;
    drop(engine);
    w.fake
        .run_as("S-1-5-21-1111111111-2222222222-3333333333-1002");
    let mut engine = w.open();
    let before = w.fake.snapshot();
    let back = undo(&mut engine, &w, run, None);
    let theirs = vec![(format!("{}, One", run_key()), StaysOut::OtherAccount)];
    assert_eq!((back.back, back.out), (0, theirs));
    assert_eq!(w.fake.snapshot(), before);
}

/// Another program changes the value right before Windows is asked to remove it, and Windows
/// refuses: the value is still there, so it isn't said to be gone.
#[test]
fn a_value_that_is_still_there_isnt_said_to_be_gone() {
    let w = World::new();
    w.start("One");
    let order = w.order(&[Check::Startup]);
    w.fake.before_op(Op::DeleteValue, 0, |fake| {
        fake.put_value(&run_key(), "One", RegValue::sz("newer"));
    });
    let denied = SysError::new(ErrorKind::AccessDenied, "denied").with_code(5);
    w.fake.fail(Op::DeleteValue, 0, denied);
    let fixed = w.fix(&mut w.open(), &order);
    assert_eq!(fixed.became, [Became::Left(Why::Changed)]);
    assert!(w.started("One"));
}

/// The value is another one when the preview is made, and the listed one again when it is judged:
/// what the engine would hold it to isn't what was listed.
#[test]
fn a_preview_of_another_value_isnt_run() {
    let w = World::new();
    w.start("One");
    let order = w.order(&[Check::Startup]);
    w.fake.put_value(&run_key(), "One", RegValue::sz("newer"));
    w.when_judged(|_, w| w.start("One"));
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, [Became::Left(Why::Changed)]);
    assert_eq!(engine.batches().count(), 0);
}

/// The entry and its data are the same, and its program is still missing, but by now the account's
/// settings go with it to other PCs, where the program may be: proven at the scan isn't enough.
#[test]
fn an_entry_that_got_a_doubt_since_the_scan_stays() {
    let w = World::new();
    w.start("One");
    let order = w.order(&[Check::Startup]);
    assert_eq!(order.entries()[0].doubt, None);
    w.when_judged(|_, w| w.files.borrow_mut().roams = true);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, [Became::Left(Why::Changed)]);
    assert!(w.started("One"));
    assert_eq!(engine.batches().count(), 0);
    // One that is ordered with that doubt known goes.
    let known = w.order(&[Check::Startup]);
    assert!(known.entries()[0].doubt.is_some());
    assert_eq!(w.fix(&mut engine, &known).became, [Became::Fixed]);
}

/// A key with a part that can't be read can't be kept, so it stays.
#[test]
fn a_key_that_cant_be_read_whole_stays() {
    let w = World::new();
    let boat = w.program("Boat");
    let order = w.order(&[Check::Applications]);
    w.fake.unreadable_security(&boat);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, [Became::Left(Why::Unread)]);
    assert!(w.fake.key_exists(&boat));
}

/// `HKCU\Software\Classes` is a link: what is found behind it goes and comes back all the same, also
/// when its undo stopped in the middle.
#[test]
fn an_entry_behind_the_link_to_the_accounts_classes_goes_and_comes_back() {
    let w = World::new();
    let ending = hkcu(r"Software\Classes\.boat");
    w.fake.put_value(&ending, "", RegValue::sz("Boat.Drawing"));
    let before = w.fake.snapshot();
    let order = w.order(&[Check::FileExtensions]);
    assert_eq!(order.entries().len(), 1);
    let mut engine = w.open();
    let fixed = w.fix(&mut engine, &order);
    assert_eq!(fixed.became, [Became::Fixed]);
    assert!(!w.fake.key_exists(&ending));
    w.fake.fail_import_partway();
    let first = undo(&mut engine, &w, fixed.run, None);
    assert_eq!(first.out, [(ending.to_string(), StaysOut::Partly)]);
    let second = undo(&mut engine, &w, fixed.run, None);
    assert_eq!((second.back, second.out), (1, vec![]));
    assert_eq!(w.fake.snapshot(), before);
}
