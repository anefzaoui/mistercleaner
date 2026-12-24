//! Custom Clean's state across frames: both lists with their ticks, the applications being found,
//! and Analyze. The page draws it and passes its clicks on; the work runs in the background
//! ([`super::task`]).

use std::sync::Arc;

use mcl_cleaners::{Item, NotProtected};

use crate::appicons::Known;

use super::account::Account;
use super::catalog::{self, Kind, Row};
use super::task::{Analyzing, Detecting, Polled, Report, Selected};
use super::ticks::Ticks;

/// What a tab is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Windows,
    Applications,
}

/// Where Analyze is.
pub enum Run {
    Idle,
    /// Asked for before the installed applications were found: it starts once they are.
    Finding,
    Running(Analyzing),
    Done(Report),
    /// It failed inside Mister Cleaner (the log says why); Analyze can be clicked again.
    Failed,
    /// It didn't run: Mister Cleaner's own folders can't be made sure of. The page says which and
    /// why, as only the person can put it right.
    Refused(NotProtected),
}

/// An item Health Check may look at ([`Custom::safe`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafeItem {
    pub group: String,
    pub label: String,
    /// What a browser keeps; else a leftover of Windows or a program.
    pub browser: bool,
    /// Still ticked on Custom Clean, or never touched.
    pub ticked: bool,
    /// Its own icon, or its group's program's.
    pub icon: Known,
    pub defs: Vec<String>,
}

/// Calls for the window to be drawn again (a thread's work is ready).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Custom {
    windows: Vec<Row>,
    windows_on: Vec<bool>,
    /// The Applications tab's rows, once the installed applications are found.
    apps: Option<Vec<Row>>,
    apps_on: Vec<bool>,
    /// What the person ticked otherwise than it starts, in this run and before.
    ticks: Ticks,
    /// The Windows tab's boxes aren't set as saved yet.
    saved_waits: bool,
    detecting: Option<Detecting>,
    /// The last search for the installed applications failed (the log says why); the tab or
    /// Analyze starts it again.
    apps_failed: bool,
    pub run: Run,
    defs: fn() -> &'static [Item],
    account: Option<Arc<Account>>,
}

impl Default for Custom {
    fn default() -> Custom {
        Custom::new(|| &mcl_cleaners::definitions().items[..], None)
    }
}

impl Custom {
    /// With the definitions `defs` gives, for `account` (`None`: the account this copy cleans,
    /// worked out when first needed).
    pub fn new(defs: fn() -> &'static [Item], account: Option<Arc<Account>>) -> Custom {
        let own = account
            .as_ref()
            .map_or_else(super::account::current_is_own, |a| a.own);
        let windows = catalog::windows_rows(own);
        let ticks = Ticks::default();
        Custom {
            windows_on: ticks.starts(&windows, &|row| catalog::mark(row, defs())),
            windows,
            apps: None,
            apps_on: Vec::new(),
            ticks,
            saved_waits: false,
            detecting: None,
            apps_failed: false,
            run: Run::Idle,
            defs,
            account,
        }
    }

    fn account(&mut self) -> Arc<Account> {
        self.account
            .get_or_insert_with(|| Arc::new(Account::current()))
            .clone()
    }

    /// Start with the ticks saved in an earlier run. The page sets the boxes when it is first shown
    /// ([`Custom::tick`]): what a tick was given to is told from the definitions, and reading them
    /// would hold up every start.
    pub fn use_saved(&mut self, saved: mcl_settings::Object) {
        self.ticks = Ticks::saved(saved);
        self.saved_waits = true;
    }

    /// The ticks to save, once after each change of one.
    pub fn ticks_to_save(&mut self) -> Option<mcl_settings::Object> {
        self.ticks.unsaved()
    }

    /// A tab's rows and their ticks; the Applications tab has none until its applications are
    /// found ([`Custom::find_apps`]).
    pub fn rows(&self, tab: Tab) -> (&[Row], &[bool]) {
        match tab {
            Tab::Windows => (&self.windows, &self.windows_on),
            Tab::Applications => (self.apps.as_deref().unwrap_or(&[]), &self.apps_on),
        }
    }

    /// Ticks or unticks rows `ids` of `tab`, for the next runs too (group rows have no tick and
    /// are left alone).
    pub fn set(&mut self, tab: Tab, ids: &[usize], on: bool) {
        let defs = self.defs;
        let (rows, ticks) = match tab {
            Tab::Windows => (&self.windows[..], &mut self.windows_on),
            Tab::Applications => (self.apps.as_deref().unwrap_or(&[]), &mut self.apps_on),
        };
        for &i in ids {
            if let (Some(row @ Row::Item { .. }), Some(t)) = (rows.get(i), ticks.get_mut(i)) {
                *t = on;
                self.ticks.set(row, on, &|row| catalog::mark(row, defs()));
            }
        }
    }

    /// Whether the installed applications are being looked for.
    pub fn finding_apps(&self) -> bool {
        self.detecting.is_some()
    }

    /// Whether the last search for the installed applications failed.
    pub fn apps_failed(&self) -> bool {
        self.apps_failed
    }

    /// Starts looking for the installed applications, unless they are found or being looked
    /// for; after a failure, it starts again.
    pub fn find_apps(&mut self, wake: &Wake) {
        if self.apps.is_some() || self.detecting.is_some() {
            return;
        }
        self.apps_failed = false;
        let account = self.account();
        let wake = wake.clone();
        let defs = self.defs;
        self.detecting = Some(Detecting::start(Box::new(defs), account, move || wake()));
    }

    /// The Analyze button: starts Analyze of what is ticked on both tabs (once the applications
    /// are found), or cancels the one running.
    pub fn analyze(&mut self, wake: &Wake) {
        match &self.run {
            Run::Running(a) => a.cancel(),
            Run::Finding => self.run = Run::Idle,
            Run::Idle | Run::Done(_) | Run::Failed | Run::Refused(_) => {
                if self.apps.is_some() {
                    self.start(wake);
                } else {
                    self.find_apps(wake);
                    self.run = Run::Finding;
                }
            }
        }
    }

    fn start(&mut self, wake: &Wake) {
        self.run = Run::Running(self.analyze_only(self.selected(), wake));
    }

    /// Analyze of `selected` alone, whatever is ticked and beside the page's own (Health Check's).
    /// Like every Analyze, it only looks.
    pub fn analyze_only(&mut self, selected: Vec<Selected>, wake: &Wake) -> Analyzing {
        let account = self.account();
        let wake = wake.clone();
        Analyzing::start(selected, Box::new(self.defs), account, move || wake())
    }

    /// The items Health Check may look at (#29), of both tabs: sorted as safe, ticked as they
    /// start, and doing their job today. One that loses something, or that nobody has read, is
    /// never among them, also when the person ticked it. The Applications tab's are there once
    /// its applications are found.
    pub fn safe(&self) -> Vec<SafeItem> {
        let mut safe = Vec::new();
        for tab in [Tab::Windows, Tab::Applications] {
            let (rows, on) = self.rows(tab);
            let mut program: Option<&Known> = None;
            for (row, on) in rows.iter().zip(on) {
                match row {
                    Row::Group { icon, .. } => program = icon.as_ref(),
                    Row::Item {
                        group,
                        label,
                        default_on: true,
                        loses: None,
                        unread: false,
                        defs,
                        icon,
                        ..
                    } if !defs.is_empty() => safe.push(SafeItem {
                        group: group.clone(),
                        label: label.clone(),
                        browser: catalog::kind_of(group) == Kind::Browser,
                        ticked: *on,
                        icon: icon.as_ref().or(program).cloned().unwrap_or_else(|| Known {
                            name: label.clone(),
                            kind: super::icons::kind_of(group, label),
                            ..Known::default()
                        }),
                        defs: defs.clone(),
                    }),
                    Row::Item { .. } => {}
                }
            }
        }
        safe
    }

    /// The ticked rows of both tabs, Windows first.
    pub fn selected(&self) -> Vec<Selected> {
        let tabs = [
            (&self.windows[..], &self.windows_on),
            (self.apps.as_deref().unwrap_or(&[]), &self.apps_on),
        ];
        tabs.into_iter()
            .flat_map(|(rows, on)| rows.iter().zip(on.iter()))
            .filter_map(|(row, on)| match row {
                Row::Item {
                    group, label, defs, ..
                } if *on => Some(Selected {
                    label: format!("{group} - {label}"),
                    defs: defs.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// Takes what the background work has finished. Returns whether some is still running (the
    /// window then draws again soon, for the progress).
    pub fn tick(&mut self, wake: &Wake) -> bool {
        if std::mem::take(&mut self.saved_waits) {
            let defs = self.defs;
            let mark = |row: &Row| catalog::mark(row, defs());
            self.windows_on = self.ticks.starts(&self.windows, &mark);
        }
        let detected = self.detecting.as_ref().map(Detecting::poll);
        match detected {
            None | Some(Polled::Pending) => {}
            Some(Polled::Ready(rows)) => {
                self.detecting = None;
                let defs = self.defs;
                self.apps_on = self.ticks.starts(&rows, &|row| catalog::mark(row, defs()));
                self.apps = Some(rows);
                if matches!(self.run, Run::Finding) {
                    self.start(wake);
                }
            }
            // The task logged why. Nothing waits for it any more; the next try starts afresh.
            Some(Polled::Failed(why)) => {
                tracing::warn!(
                    "Custom Clean: no list of applications ({why}); a click on the tab or on \
                     Analyze tries again"
                );
                self.detecting = None;
                self.apps_failed = true;
                if matches!(self.run, Run::Finding) {
                    self.run = Run::Failed;
                }
            }
        }
        if let Run::Running(a) = &self.run {
            match a.poll() {
                Polled::Pending => {}
                Polled::Ready(Ok(report)) => self.run = Run::Done(report),
                Polled::Ready(Err(refused)) => {
                    tracing::warn!("Custom Clean: Analyze didn't run: {refused}");
                    self.run = Run::Refused(refused);
                }
                Polled::Failed(why) => {
                    tracing::warn!(
                        "Custom Clean: Analyze ended without results ({why}); it can be run again"
                    );
                    self.run = Run::Failed;
                }
            }
        }
        self.detecting.is_some() || matches!(self.run, Run::Running(_) | Run::Finding)
    }
}

/// Custom Clean of a made-up PC under `root`, and a wait until it is through, for other pages'
/// tests.
#[cfg(test)]
pub(crate) mod made_up {
    pub(crate) use super::tests::{read_page as page, settle};
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleaning::account::{memory_registry, test_env};
    use std::path::Path;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    fn fixture() -> &'static [Item] {
        static DEFS: OnceLock<Vec<Item>> = OnceLock::new();
        DEFS.get_or_init(|| {
            mcl_cleaners::winapp2::parse(
                "fixture.ini",
                "[Delta Logs *]\nLangSecRef=3024\nDefault=True\nDetectFile=%ProgramFiles%\\Delta\n\
                 FileKey1=%LocalAppData%\\Delta|*.log\n\
                 [Epsilon *]\nLangSecRef=3021\nDetectFile=%ProgramFiles%\\Epsilon\n\
                 FileKey1=%LocalAppData%\\Epsilon|*.log\n",
            )
            .items
        })
    }

    /// The same, as if somebody had read what each entry deletes.
    fn read() -> &'static [Item] {
        static DEFS: OnceLock<Vec<Item>> = OnceLock::new();
        DEFS.get_or_init(|| {
            let mut defs = fixture().to_vec();
            for d in &mut defs {
                d.unread = false;
            }
            defs
        })
    }

    fn custom(root: &Path) -> Custom {
        let root = mcl_cleaners::real_path(root).unwrap();
        let account = Account {
            env: test_env(&root),
            registry: Arc::new(memory_registry("")),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: crate::cleaning::account::protect(
                &std::env::temp_dir().join("Mister Cleaner tests, not made"),
            ),
            own: false,
            left_out: Vec::new(),
        };
        Custom::new(fixture, Some(Arc::new(account)))
    }

    pub(crate) fn settle(c: &mut Custom, wake: &Wake) {
        let until = Instant::now() + Duration::from_secs(30);
        while c.tick(wake) {
            assert!(Instant::now() < until, "still busy");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wake() -> Wake {
        Arc::new(|| {})
    }

    #[test]
    fn analyze_finds_the_applications_first_then_runs_on_both_tabs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir_all(root.join(r"Program Files\Delta")).unwrap();
        let log = root.join(r"Users\tester\AppData\Local\Delta\a.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, [0u8; 10]).unwrap();

        let mut c = custom(root);
        let w = wake();
        assert!(c.rows(Tab::Applications).0.is_empty());
        c.analyze(&w);
        assert!(matches!(c.run, Run::Finding));
        assert!(c.finding_apps());
        settle(&mut c, &w);
        let Run::Done(report) = &c.run else {
            panic!("Analyze didn't finish");
        };
        // The Windows tab's ticked rows, then the found application, ticked by its default.
        let labels: Vec<&str> = report.findings.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels[0], "Microsoft Edge - Internet Cache");
        assert_eq!(*labels.last().unwrap(), "Utilities - Delta Logs");
        assert_eq!(labels.len(), 4 + 1);
        let delta = report.findings.last().unwrap();
        assert_eq!((delta.files, delta.bytes), (1, 10));
        // Epsilon isn't installed: not listed.
        let (apps, on) = c.rows(Tab::Applications);
        assert_eq!(apps.len(), 2);
        assert_eq!(on, [false, true]);
    }

    /// Health Check's items: safe ones only, also when the person ticked others; one they unticked
    /// is still named, as unticked.
    #[test]
    fn health_check_gets_the_safe_items_only() {
        let tmp = tempfile::tempdir().unwrap();
        for app in ["Delta", "Epsilon"] {
            std::fs::create_dir_all(tmp.path().join("Program Files").join(app)).unwrap();
        }
        let mut c = custom_with(tmp.path(), read);
        let w = wake();
        c.find_apps(&w);
        settle(&mut c, &w);
        for tab in [Tab::Windows, Tab::Applications] {
            let all: Vec<usize> = (0..c.rows(tab).0.len()).collect();
            c.set(tab, &all, true);
        }
        let safe = c.safe();
        assert!(safe.iter().all(|i| i.ticked && !i.defs.is_empty()));
        let named = |i: &SafeItem| format!("{} - {}", i.group, i.label);
        let names: Vec<String> = safe.iter().map(named).collect();
        for want in ["Microsoft Edge - Internet Cache", "Utilities - Delta Logs"] {
            assert!(names.iter().any(|n| n == want), "{want} in {names:?}");
        }
        for (tab, item) in [
            (Tab::Windows, "Cookies"),
            (Tab::Windows, "Empty Recycle Bin"),
            (Tab::Applications, "Epsilon"),
        ] {
            let listed = c.rows(tab).0.iter();
            let mut listed =
                listed.filter(|r| matches!(r, Row::Item { label, .. } if label == item));
            assert!(listed.next().is_some(), "{item} is on the page");
            assert!(!names.iter().any(|n| n.ends_with(item)), "{item}");
        }
        let edge = safe.iter().find(|i| i.group == "Microsoft Edge").unwrap();
        assert!(edge.browser);
        assert!(
            !safe
                .iter()
                .find(|i| i.label == "Delta Logs")
                .unwrap()
                .browser
        );

        let cache = c.rows(Tab::Windows).0.iter();
        let mut cache = cache.enumerate().filter_map(|(i, r)| {
            matches!(r, Row::Item { label, .. } if label == "Internet Cache").then_some(i)
        });
        let cache = cache.next().unwrap();
        c.set(Tab::Windows, &[cache], false);
        let unticked: Vec<String> = c.safe().iter().filter(|i| !i.ticked).map(named).collect();
        assert_eq!(unticked, ["Microsoft Edge - Internet Cache"]);
    }

    /// The applications are found after the saved ticks are read: they get theirs then. An entry
    /// that isn't on this PC, or that nobody has read, is ticked by no saved word (#19).
    #[test]
    fn saved_ticks_reach_the_applications_once_they_are_found() {
        let tmp = tempfile::tempdir().unwrap();
        for app in ["Delta", "Epsilon"] {
            std::fs::create_dir_all(tmp.path().join("Program Files").join(app)).unwrap();
        }
        let mut c = custom_with(tmp.path(), read);
        let w = wake();
        c.find_apps(&w);
        settle(&mut c, &w);
        let epsilon = &c.rows(Tab::Applications).0[1];
        let epsilon = format!("on:{}", catalog::mark(epsilon, read()));
        let list = serde_json::json!({
            "winapp2/Epsilon": epsilon, "winapp2/Delta Logs": "off", "winapp2/Not Here": epsilon,
        });
        let list = list.as_object().unwrap().clone();
        for (defs, epsilon) in [(read as fn() -> _, true), (fixture, false)] {
            let mut c = custom_with(tmp.path(), defs);
            c.use_saved(list.clone());
            c.find_apps(&w);
            settle(&mut c, &w);
            let (rows, on) = c.rows(Tab::Applications);
            let on: Vec<(&str, bool)> = rows
                .iter()
                .zip(on)
                .filter_map(|(r, on)| match r {
                    Row::Item { id, .. } => Some((id.as_str(), *on)),
                    Row::Group { .. } => None,
                })
                .collect();
            let wanted = [("winapp2/Epsilon", epsilon), ("winapp2/Delta Logs", false)];
            assert_eq!(on, wanted);
            assert_eq!(c.ticks_to_save(), None, "nobody clicked");
        }
    }

    /// A tick on an entry that loses something is for what it deletes and what the page says goes
    /// with it: when either changes in a later version, it starts unticked. The same in another
    /// order is the same. A safe entry keeps its tick through every such change.
    #[test]
    fn a_tick_counts_only_while_the_entry_does_the_same() {
        const HEAD: &str = "[Delta *]\nLangSecRef=3024\nDetectFile=%ProgramFiles%\\Delta\n";
        const A: &str = "FileKey1=%AppData%\\Delta|*.ini;*.log\n";
        const B: &str = "RegKey1=HKCU\\Software\\Delta\\MRU\n";
        let item = |lines: &[&str], warning: &str| -> Vec<Item> {
            let ini = format!("{HEAD}{}", lines.concat());
            let mut items = mcl_cleaners::winapp2::parse("fixture.ini", &ini).items;
            for d in &mut items {
                d.kind = mcl_cleaners::ItemKind::Loses;
                d.warning = Some(warning.into());
                d.unread = false;
            }
            items
        };
        const SAYS: &str = "Its options go.";
        let more_names = "FileKey1=%AppData%\\Delta|*.ini;*.log;*.dat\n";
        let deeper = "FileKey1=%AppData%\\Delta|*.ini;*.log|RECURSE\n";
        let excluded = "ExcludeKey1=FILE|%AppData%\\Delta\\|a.ini\n";
        let versions: Vec<(&str, Vec<Item>, bool)> = vec![
            ("the same", item(&[A, B], SAYS), true),
            (
                "in another order",
                item(
                    &[
                        "RegKey1=HKCU\\Software\\Delta\\MRU\n",
                        "FileKey1=%AppData%\\Delta|*.log;*.ini\n",
                    ],
                    SAYS,
                ),
                true,
            ),
            (
                "another sentence",
                item(&[A, B], "Its saved games go."),
                false,
            ),
            ("more names", item(&[more_names, B], SAYS), false),
            ("deeper", item(&[deeper, B], SAYS), false),
            (
                "a rule more",
                item(&[A, B, "FileKey2=%AppData%\\Delta\\Saves|*\n"], SAYS),
                false,
            ),
            ("a rule less", item(&[A], SAYS), false),
            ("an exclusion", item(&[A, B, excluded], SAYS), false),
        ];
        static DEFS: std::sync::Mutex<&[Item]> = std::sync::Mutex::new(&[]);
        let use_defs = |items: Vec<Item>| *DEFS.lock().unwrap() = items.leak();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(r"Program Files\Delta")).unwrap();
        let w = wake();
        let start = |saved: mcl_settings::Object| {
            let mut c = custom_with(tmp.path(), || *DEFS.lock().unwrap());
            c.use_saved(saved);
            c.find_apps(&w);
            settle(&mut c, &w);
            assert_eq!(c.rows(Tab::Applications).0.len(), 2);
            c
        };

        use_defs(item(&[A, B], SAYS));
        let mut c = start(mcl_settings::Object::new());
        c.set(Tab::Applications, &[1], true);
        let saved = c.ticks_to_save().expect("a click");
        for (what, items, counts) in versions {
            use_defs(items.clone());
            let c = start(saved.clone());
            assert_eq!(c.rows(Tab::Applications).1[1], counts, "{what}");
            let safe = items.into_iter().map(|d| Item {
                kind: mcl_cleaners::ItemKind::Safe,
                ..d
            });
            use_defs(safe.collect());
            let mut c = start(saved.clone());
            assert!(c.rows(Tab::Applications).1[1], "{what}, safe");
            assert_eq!(c.ticks_to_save(), None);
        }
    }

    #[test]
    fn ticks_are_set_on_items_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = custom(tmp.path());
        let before = c.rows(Tab::Windows).1.to_vec();
        // Row 0 is a group: nothing to tick.
        c.set(Tab::Windows, &[0], !before[0]);
        assert_eq!(c.rows(Tab::Windows).1, before);
        c.set(Tab::Windows, &[1], !before[1]);
        assert_eq!(c.rows(Tab::Windows).1[1], !before[1]);
        // Past the end, or on a tab with no rows yet: nothing.
        c.set(Tab::Windows, &[10_000], true);
        c.set(Tab::Applications, &[0], true);
        assert_eq!(c.selected().len(), 3);
        // Several at once, on or off.
        c.set(Tab::Windows, &[1, 2], true);
        assert!(c.rows(Tab::Windows).1[1] && c.rows(Tab::Windows).1[2]);
        c.set(Tab::Windows, &[1, 2], false);
        assert!(!c.rows(Tab::Windows).1[1] && !c.rows(Tab::Windows).1[2]);
    }

    #[test]
    fn the_button_cancels_a_running_analyze() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = custom(tmp.path());
        let w = wake();
        c.find_apps(&w);
        settle(&mut c, &w);
        c.analyze(&w);
        assert!(matches!(c.run, Run::Running(_)));
        c.analyze(&w);
        if let Run::Running(a) = &c.run {
            assert!(a.is_cancelled());
        }
        settle(&mut c, &w);
        assert!(matches!(c.run, Run::Done(_)));
        // Asked while the applications are still being found: asked again, it is called off.
        let mut c = custom(tmp.path());
        c.analyze(&w);
        c.analyze(&w);
        assert!(matches!(c.run, Run::Idle));
        settle(&mut c, &w);
        assert!(matches!(c.run, Run::Idle));
    }

    /// The page of a PC under `root` whose entries somebody has read.
    pub(crate) fn read_page(root: &Path) -> Custom {
        custom_with(root, read)
    }

    /// A page with its own definitions (a test's, which may panic on purpose).
    fn custom_with(root: &Path, defs: fn() -> &'static [Item]) -> Custom {
        let mut c = custom(root);
        c.defs = defs;
        c
    }

    /// Told apart from a failure: the page has the reason to show. And it can be tried again.
    #[test]
    fn an_analyze_that_is_refused_keeps_the_reason() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = custom(tmp.path());
        let mut account = Arc::into_inner(c.account.take().unwrap()).unwrap();
        account.protected = crate::cleaning::account::protect(Path::new("no full path"));
        c.account = Some(Arc::new(account));
        let w = wake();
        for _ in 0..2 {
            c.analyze(&w);
            settle(&mut c, &w);
            match &c.run {
                Run::Refused(why) => assert_eq!(why.0, "no full path is not a full path"),
                _ => panic!("not refused"),
            }
        }
    }

    #[test]
    fn a_failed_search_for_applications_shows_and_can_be_tried_again() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static BROKEN: AtomicBool = AtomicBool::new(true);
        fn flaky() -> &'static [Item] {
            assert!(!BROKEN.load(Ordering::SeqCst), "injected: detection");
            fixture()
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(r"Program Files\Delta")).unwrap();
        let mut c = custom_with(tmp.path(), flaky);
        let w = wake();
        // Analyze asked while the applications are looked for: the search fails, and so does it.
        c.analyze(&w);
        settle(&mut c, &w);
        assert!(c.apps_failed());
        assert!(!c.finding_apps());
        assert!(matches!(c.run, Run::Failed));
        assert!(c.rows(Tab::Applications).0.is_empty());
        // Nothing keeps the window busy, and a new try works.
        assert!(!c.tick(&w));
        BROKEN.store(false, Ordering::SeqCst);
        c.find_apps(&w);
        assert!(!c.apps_failed());
        settle(&mut c, &w);
        assert_eq!(c.rows(Tab::Applications).0.len(), 2);
        c.analyze(&w);
        settle(&mut c, &w);
        assert!(matches!(c.run, Run::Done(_)));
    }

    #[test]
    fn a_failed_analyze_shows_and_can_be_run_again() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static BROKEN: AtomicBool = AtomicBool::new(false);
        fn flaky() -> &'static [Item] {
            assert!(!BROKEN.load(Ordering::SeqCst), "injected: analyze");
            fixture()
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut c = custom_with(tmp.path(), flaky);
        let w = wake();
        c.find_apps(&w);
        settle(&mut c, &w);
        BROKEN.store(true, Ordering::SeqCst);
        c.analyze(&w);
        settle(&mut c, &w);
        assert!(matches!(c.run, Run::Failed));
        assert!(!c.tick(&w));
        BROKEN.store(false, Ordering::SeqCst);
        c.analyze(&w);
        settle(&mut c, &w);
        assert!(matches!(c.run, Run::Done(_)));
    }
}
