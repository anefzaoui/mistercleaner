//! Custom Clean's work in the background: finding the installed applications, and Analyze. Each
//! runs on a thread of its own; the window looks at it once per frame and never waits for it.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, WINDOWS_TAB_HEADINGS};
use mcl_cleaners::{Item, Limits, Options, Progress, Stopped, Target};

use super::account::Account;
use super::catalog::{self, Row};

/// Gives the definitions, on the background thread: reading them all takes a moment.
pub type Loader = Box<dyn FnOnce() -> &'static [Item] + Send>;

/// Finding which applications are installed: the Applications tab's rows, once done.
pub struct Detecting {
    rx: mpsc::Receiver<Vec<Row>>,
}

impl Detecting {
    /// Starts looking; `wake` is called once the rows are ready (to draw the window again).
    pub fn start(
        defs: Loader,
        account: Arc<Account>,
        wake: impl Fn() + Send + 'static,
    ) -> Detecting {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("mcl-detect".into())
            .spawn(move || {
                let started = Instant::now();
                let defs = defs();
                let refs: Vec<&Item> = defs.iter().collect();
                let found: Vec<bool> = mcl_cleaners::detect_all(
                    &refs,
                    &account.env,
                    &*account.registry,
                    &Limits::default(),
                )
                .into_iter()
                // An entry the limits left unchecked is not shown.
                .map(|f| f.unwrap_or(false))
                .collect();
                let rows = catalog::app_rows(
                    PAGE_ITEMS,
                    APP_GROUPS,
                    WINDOWS_TAB_HEADINGS,
                    defs,
                    &found,
                    account.windows,
                );
                tracing::info!(
                    "Custom Clean: {} of {} definitions' applications found, {} rows, in {} ms",
                    found.iter().filter(|f| **f).count(),
                    defs.len(),
                    rows.len(),
                    started.elapsed().as_millis()
                );
                let _ = tx.send(rows);
                wake();
            })
            .expect("a thread for Custom Clean's detection");
        Detecting { rx }
    }

    /// The rows, once (`None` until they are ready, and after they were taken).
    pub fn poll(&self) -> Option<Vec<Row>> {
        self.rx.try_recv().ok()
    }
}

/// A ticked row, to analyze.
#[derive(Clone, Debug)]
pub struct Selected {
    /// What the results call it: "Firefox - Cookies".
    pub label: String,
    /// Its definitions, by id; none when it needs Mister Cleaner's own code.
    pub defs: Vec<String>,
}

/// What Analyze found for one row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finding {
    pub label: String,
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    /// The row needs Mister Cleaner's own code, which isn't written yet: nothing was looked at.
    pub not_yet: bool,
}

/// Analyze's results, one finding per selected row, in their order.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// Why it stopped early: a limit, or a cancel.
    pub stopped: Option<Stopped>,
    pub elapsed: Duration,
}

impl Report {
    pub fn files(&self) -> u64 {
        self.findings.iter().map(|f| f.files).sum()
    }

    pub fn bytes(&self) -> u64 {
        self.findings.iter().map(|f| f.bytes).sum()
    }
}

/// Analyze, running.
pub struct Analyzing {
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Report>,
    labels: Vec<String>,
    /// For each item handed to Analyze, the row it counts for; set by the thread once it has the
    /// definitions.
    owners: Arc<OnceLock<Vec<usize>>>,
}

impl Analyzing {
    /// Starts Analyze of `selected` on its own thread; `wake` is called once it is done.
    pub fn start(
        selected: Vec<Selected>,
        defs: Loader,
        account: Arc<Account>,
        wake: impl Fn() + Send + 'static,
    ) -> Analyzing {
        let progress = Progress::new();
        let (tx, rx) = mpsc::channel();
        let owners = Arc::new(OnceLock::new());
        let labels = selected.iter().map(|s| s.label.clone()).collect();
        let (p, o) = (progress.clone(), owners.clone());
        std::thread::Builder::new()
            .name("mcl-analyze".into())
            .spawn(move || {
                let report = run(&selected, defs(), &account, p, &o);
                tracing::info!(
                    "Analyze: {} items, {} files, {} bytes, {} registry entries, stopped: {:?}, {} ms",
                    report.findings.len(),
                    report.files(),
                    report.bytes(),
                    report.findings.iter().map(|f| f.registry).sum::<u64>(),
                    report.stopped,
                    report.elapsed.as_millis()
                );
                let _ = tx.send(report);
                wake();
            })
            .expect("a thread for Analyze");
        Analyzing {
            progress,
            rx,
            labels,
            owners,
        }
    }

    /// Asks Analyze to stop; its report then comes with what it found so far.
    pub fn cancel(&self) {
        self.progress.cancel();
    }

    pub fn is_cancelled(&self) -> bool {
        self.progress.is_cancelled()
    }

    /// How far it is, from 0 to 1: the share of its items started.
    pub fn fraction(&self) -> f32 {
        match self.owners.get() {
            Some(o) if !o.is_empty() => (self.progress.items_started().saturating_sub(1) as f32
                / o.len() as f32)
                .clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    /// The row it is looking at.
    pub fn current(&self) -> Option<&str> {
        let owners = self.owners.get()?;
        let n = self.progress.items_started().checked_sub(1)?;
        owners
            .get(n)
            .and_then(|row| self.labels.get(*row))
            .map(String::as_str)
    }

    /// The folder entries looked at so far.
    pub fn entries(&self) -> u64 {
        self.progress.entries_seen()
    }

    /// The report, once (`None` while it runs).
    pub fn poll(&self) -> Option<Report> {
        self.rx.try_recv().ok()
    }
}

/// Analyze on this thread: each definition once (for the first row that names it), then each
/// row's sums.
fn run(
    selected: &[Selected],
    defs: &[Item],
    account: &Account,
    progress: Arc<Progress>,
    owners_out: &OnceLock<Vec<usize>>,
) -> Report {
    let started = Instant::now();
    let by_id: HashMap<&str, &Item> = defs.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut items: Vec<&Item> = Vec::new();
    let mut owners: Vec<usize> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (row, s) in selected.iter().enumerate() {
        for id in &s.defs {
            if let Some(item) = by_id.get(id.as_str())
                && seen.insert(id.as_str())
            {
                items.push(item);
                owners.push(row);
            }
        }
    }
    let _ = owners_out.set(owners.clone());
    let options = Options {
        protected: account.protected.clone(),
        limits: Limits::default(),
        progress: Some(progress),
    };
    let analysis = mcl_cleaners::analyze(&items, &account.env, &*account.registry, &options);
    let mut findings: Vec<Finding> = selected
        .iter()
        .map(|s| Finding {
            label: s.label.clone(),
            not_yet: s.defs.is_empty(),
            ..Finding::default()
        })
        .collect();
    for (report, row) in analysis.items.iter().zip(&owners) {
        let f = &mut findings[*row];
        f.files += report.files;
        f.bytes += report.bytes;
        f.registry += report
            .targets
            .iter()
            .filter(|t| matches!(t, Target::RegistryValue { .. } | Target::RegistryKey { .. }))
            .count() as u64;
    }
    Report {
        findings,
        stopped: analysis.stopped,
        elapsed: started.elapsed(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleaning::account::{memory_registry, test_env};
    use std::path::Path;

    /// Fixture definitions, leaked to live as long as the vendored ones do.
    fn defs(ini: &str) -> &'static [Item] {
        let p = mcl_cleaners::winapp2::parse("fixture.ini", ini);
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        Box::leak(p.items.into_boxed_slice())
    }

    fn loader(defs: &'static [Item]) -> Loader {
        Box::new(move || defs)
    }

    /// A test profile in a temporary folder, with `registry` as its registry list.
    fn account(root: &Path, registry: &str) -> Arc<Account> {
        let root = mcl_cleaners::real_path(root).unwrap();
        Arc::new(Account {
            env: test_env(&root),
            registry: Arc::new(memory_registry(registry)),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: Vec::new(),
        })
    }

    fn file(root: &Path, rel: &str, size: usize) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![b'x'; size]).unwrap();
    }

    /// Waits for a result, a few seconds at most; the thread ends on its own.
    fn wait<T>(mut poll: impl FnMut() -> Option<T>) -> T {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(t) = poll() {
                return t;
            }
            assert!(Instant::now() < until, "no result in time");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    const INI: &str = "\
[Alpha Logs *]\nLangSecRef=3024\nDetectFile=%ProgramFiles%\\Alpha\nFileKey1=%LocalAppData%\\Alpha|*.log\n\
[Beta Cache *]\nLangSecRef=3023\nDetect=HKCU\\Software\\Beta\nFileKey1=%AppData%\\Beta|*.tmp|RECURSE\nRegKey1=HKCU\\Software\\Beta|MRU\n\
[Gamma *]\nLangSecRef=3021\nDetectFile=%ProgramFiles%\\Gamma\nFileKey1=%LocalAppData%\\Gamma|*\n";

    #[test]
    fn detection_lists_the_found_applications() {
        let tmp = tempfile::tempdir().unwrap();
        // Alpha by its folder, Beta by its registry key; Gamma isn't installed.
        std::fs::create_dir_all(tmp.path().join(r"Program Files\Alpha")).unwrap();
        let acc = account(tmp.path(), "HKCU\\Software\\Beta\n");
        let (tx, woken) = mpsc::channel();
        let d = Detecting::start(loader(defs(INI)), acc, move || {
            let _ = tx.send(());
        });
        let rows = wait(|| d.poll());
        woken.recv_timeout(Duration::from_secs(5)).unwrap();
        let labels: Vec<String> = rows
            .iter()
            .map(|r| match r {
                Row::Group { name, .. } => format!("[{name}]"),
                Row::Item { label, .. } => label.clone(),
            })
            .collect();
        assert_eq!(
            labels,
            ["[Multimedia]", "Beta Cache", "[Utilities]", "Alpha Logs"]
        );
        // Taken once.
        assert!(d.poll().is_none());
    }

    #[test]
    fn analyze_reports_files_sizes_and_registry_per_row() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let local = r"Users\tester\AppData\Local";
        let roaming = r"Users\tester\AppData\Roaming";
        file(root, &format!(r"{local}\Alpha\a.log"), 100);
        file(root, &format!(r"{local}\Alpha\b.log"), 20);
        file(root, &format!(r"{local}\Alpha\keep.txt"), 7);
        file(root, &format!(r"{roaming}\Beta\x.tmp"), 3);
        file(root, &format!(r"{roaming}\Beta\sub\y.tmp"), 4);
        let acc = account(root, "HKCU\\Software\\Beta|MRU\n");
        let selected = vec![
            Selected {
                label: "Utilities - Alpha Logs".into(),
                defs: vec!["winapp2/Alpha Logs".into()],
            },
            Selected {
                label: "Multimedia - Beta Cache".into(),
                defs: vec!["winapp2/Beta Cache".into()],
            },
            // A second row naming the same definition: counted once, for the first row.
            Selected {
                label: "Again - Alpha".into(),
                defs: vec!["winapp2/Alpha Logs".into()],
            },
            Selected {
                label: "System - Clipboard".into(),
                defs: vec![],
            },
        ];
        let a = Analyzing::start(selected, loader(defs(INI)), acc, || {});
        let report = wait(|| a.poll());
        assert_eq!(report.stopped, None);
        let f = &report.findings;
        assert_eq!(f.len(), 4);
        assert_eq!((f[0].files, f[0].bytes, f[0].registry), (2, 120, 0));
        assert_eq!((f[1].files, f[1].bytes, f[1].registry), (2, 7, 1));
        assert_eq!((f[2].files, f[2].bytes), (0, 0));
        assert!(f[3].not_yet && !f[0].not_yet);
        assert_eq!((report.files(), report.bytes()), (4, 127));
        // Nothing changed on the disk.
        assert!(root.join(local).join(r"Alpha\a.log").exists());
        assert!(root.join(roaming).join(r"Beta\sub\y.tmp").exists());
    }

    #[test]
    fn analyze_shows_its_progress_and_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for i in 0..50 {
            file(root, &format!(r"Users\tester\AppData\Local\Gamma\f{i}"), 1);
        }
        let acc = account(root, "");
        let selected = vec![Selected {
            label: "Applications - Gamma".into(),
            defs: vec!["winapp2/Gamma".into()],
        }];
        // The definitions are handed over only once the test says so: the cancel comes first.
        let (open, gate) = mpsc::channel::<()>();
        let fixture = defs(INI);
        let a = Analyzing::start(
            selected,
            Box::new(move || {
                gate.recv().unwrap();
                fixture
            }),
            acc,
            || {},
        );
        assert_eq!(a.fraction(), 0.0);
        assert_eq!(a.current(), None);
        assert!(a.poll().is_none());
        a.cancel();
        assert!(a.is_cancelled());
        open.send(()).unwrap();
        let report = wait(|| a.poll());
        assert_eq!(report.stopped, Some(Stopped::Cancelled));
        assert_eq!(report.files(), 0);
        // Once its items were handed over, the row it was on is known.
        assert_eq!(a.current(), Some("Applications - Gamma"));
    }

    #[test]
    fn analyze_without_cancel_finishes_the_same_task() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for i in 0..50 {
            file(root, &format!(r"Users\tester\AppData\Local\Gamma\f{i}"), 2);
        }
        let a = Analyzing::start(
            vec![Selected {
                label: "Applications - Gamma".into(),
                defs: vec!["winapp2/Gamma".into()],
            }],
            loader(defs(INI)),
            account(root, ""),
            || {},
        );
        let report = wait(|| a.poll());
        assert_eq!(report.stopped, None);
        assert_eq!((report.files(), report.bytes()), (50, 100));
        assert!(a.entries() >= 50, "{}", a.entries());
    }
}
