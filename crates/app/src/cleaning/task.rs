//! Custom Clean's work in the background: finding the installed applications, and Analyze. Each
//! runs on a thread of its own; the window looks at it once per frame and never waits for it.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, WINDOWS_TAB_HEADINGS};
use mcl_cleaners::steps::{self, Reading, Step};
use mcl_cleaners::{Item, Limits, NotProtected, Options, Progress, Stopped, Target};

use super::account::Account;
use super::catalog::{self, Row};
use super::icons;

/// Gives the definitions, on the background thread: reading them all takes a moment.
pub type Loader = Box<dyn FnOnce() -> &'static [Item] + Send>;

/// What a background task has for the window this frame.
#[derive(Debug)]
pub enum Polled<T> {
    /// Still working.
    Pending,
    Ready(T),
    /// It failed (a panic inside it, or its thread ended without an answer): the reason, for the
    /// log. The window says so in its own words and lets the person try again.
    Failed(String),
}

/// Runs `work` on a thread of its own. A panic inside it is caught and answered as a failure,
/// so the window never waits for an answer that can't come; `wake` is called either way.
fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
    wake: impl Fn() + Send + 'static,
) -> mpsc::Receiver<Result<T, String>> {
    let (tx, rx) = mpsc::channel();
    let what = name.to_string();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // Detection and Analyze walk folders that can sit on a removable or optical drive:
            // one with no media fails quietly, never with Windows' "No Disk" box (#101).
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            // Caught as the crash reports know (caught.rs): a failure here, no report.
            let answer = crate::caught::catch(work).map_err(|payload| panic_text(payload.as_ref()));
            if let Err(why) = &answer {
                tracing::error!("Custom Clean: {what} failed: a panic ({why})");
            }
            let _ = tx.send(answer);
            wake();
        });
    if let Err(e) = spawned {
        // The closure, and the sender in it, are gone: the receiver reads as ended.
        tracing::error!("Custom Clean: no thread for {name}: {e}");
    }
    rx
}

/// A panic's message, when it has one.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

/// This frame's answer from a task's channel. An ended channel is a failure, never "not yet".
fn poll_answer<T>(rx: &mpsc::Receiver<Result<T, String>>) -> Polled<T> {
    match rx.try_recv() {
        Ok(Ok(t)) => Polled::Ready(t),
        Ok(Err(why)) => Polled::Failed(why),
        Err(mpsc::TryRecvError::Empty) => Polled::Pending,
        Err(mpsc::TryRecvError::Disconnected) => {
            let why = "its thread ended without an answer".to_string();
            tracing::error!("Custom Clean: a background task failed: {why}");
            Polled::Failed(why)
        }
    }
}

/// Finding which applications are installed: the Applications tab's rows, once done.
pub struct Detecting {
    rx: mpsc::Receiver<Result<Vec<Row>, String>>,
}

impl Detecting {
    /// Starts looking; `wake` is called once the rows are ready (to draw the window again).
    pub fn start(
        defs: Loader,
        account: Arc<Account>,
        wake: impl Fn() + Send + 'static,
    ) -> Detecting {
        let rx = spawn(
            "mcl-detect",
            move || {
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
                let mut rows = catalog::app_rows(
                    PAGE_ITEMS,
                    APP_GROUPS,
                    WINDOWS_TAB_HEADINGS,
                    defs,
                    &found,
                    account.windows,
                );
                // Each application's icon: what was found of it, on this thread too.
                let installed = icons::installed(&account);
                icons::applications(&mut rows, defs, &account, &installed);
                tracing::info!(
                    "Custom Clean: {} of {} definitions' applications found, {} rows, in {} ms",
                    found.iter().filter(|f| **f).count(),
                    defs.len(),
                    rows.len(),
                    started.elapsed().as_millis()
                );
                rows
            },
            wake,
        );
        Detecting { rx }
    }

    /// The rows once they are ready (then the task is over: drop it), or its failure.
    pub fn poll(&self) -> Polled<Vec<Row>> {
        poll_answer(&self.rx)
    }
}

/// A ticked row, to analyze.
#[derive(Clone, Debug)]
pub struct Selected {
    /// What the results call it: "Firefox - Cookies".
    pub label: String,
    /// Its definitions, by id; none when it needs Mister Cleaner's own code.
    pub defs: Vec<String>,
    /// How it is read when it is more than files and registry values.
    pub step: Option<Step>,
}

/// What Analyze found for one row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finding {
    pub label: String,
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    /// What it had to leave out, so its numbers may be short: folders or files it couldn't read
    /// (no access, gone meanwhile), links it never follows, Mister Cleaner's own folders, folders
    /// too deep, and paths it couldn't use (an unknown variable). The person's own exclusions
    /// aren't counted: leaving those out is what they asked for.
    pub skipped: u64,
    /// The row needs Mister Cleaner's own code, which isn't written yet: nothing was looked at.
    pub not_yet: bool,
    /// Analyze stopped before it was through with this row: there may be more.
    pub cut_short: bool,
    /// What was read of a row that is more than files and registry values. Its act isn't there
    /// ([`crate::abilities::CLEAN_STEPS`]), so its numbers aren't in the report's sums.
    pub step: Option<(Step, Reading)>,
}

impl Finding {
    /// Whether a clean could take what was found.
    fn counts(&self) -> bool {
        self.step.is_none() || crate::abilities::CLEAN_STEPS
    }
}

/// Analyze's results, one finding per selected row, in their order.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    /// Why it stopped early: a limit, or a cancel.
    pub stopped: Option<Stopped>,
    pub elapsed: Duration,
    /// The account's folders that weren't looked at ([`Account::left_out`]).
    pub left_out: Vec<&'static str>,
}

impl Report {
    pub fn files(&self) -> u64 {
        self.findings
            .iter()
            .filter(|f| f.counts())
            .map(|f| f.files)
            .sum()
    }

    pub fn bytes(&self) -> u64 {
        self.findings
            .iter()
            .filter(|f| f.counts())
            .map(|f| f.bytes)
            .sum()
    }
}

/// Analyze, running.
pub struct Analyzing {
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Result<Result<Report, NotProtected>, String>>,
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
        let owners = Arc::new(OnceLock::new());
        let labels = selected.iter().map(|s| s.label.clone()).collect();
        let (p, o) = (progress.clone(), owners.clone());
        let rx = spawn(
            "mcl-analyze",
            move || {
                let report = run(&selected, defs(), &account, p, &o)?;
                tracing::info!(
                    "Analyze: {} items, {} files, {} bytes, {} registry entries, stopped: {:?}, {} ms",
                    report.findings.len(),
                    report.files(),
                    report.bytes(),
                    report.findings.iter().map(|f| f.registry).sum::<u64>(),
                    report.stopped,
                    report.elapsed.as_millis()
                );
                Ok(report)
            },
            wake,
        );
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

    /// The report once it is ready (then the task is over: drop it), or its failure.
    pub fn poll(&self) -> Polled<Result<Report, NotProtected>> {
        poll_answer(&self.rx)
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
) -> Result<Report, NotProtected> {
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
        limits: Limits::default(),
        progress: Some(progress.clone()),
        now: None,
    };
    let analysis = mcl_cleaners::analyze(
        &items,
        &account.env,
        &*account.registry,
        account.protected.as_ref().map_err(Clone::clone)?,
        &options,
    )?;
    let mut findings: Vec<Finding> = selected
        .iter()
        .map(|s| Finding {
            label: s.label.clone(),
            not_yet: s.defs.is_empty() && s.step.is_none(),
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
        let s = report.skipped;
        f.skipped += s.unreadable
            + s.reparse_points
            + s.protected
            + s.too_deep
            + report.unresolved.len() as u64;
        // Its numbers count for the first row that names it; that it isn't finished holds for each.
        if report.cut_short {
            for (f, s) in findings.iter_mut().zip(selected) {
                f.cut_short |= s.defs.contains(&report.item);
            }
        }
    }
    let system = account.system();
    for (f, s) in findings.iter_mut().zip(selected) {
        let Some(step) = s.step else { continue };
        if progress.is_cancelled() {
            f.cut_short = true;
            continue;
        }
        let read = steps::read(step, &account.env, &*account.registry, &*system, &progress);
        f.step = Some((step, read));
        if let Reading::Found {
            files,
            bytes,
            entries,
            ..
        } = read
        {
            (f.files, f.bytes, f.registry) = (files, bytes, entries);
        }
        f.cut_short = progress.is_cancelled();
    }
    let cancelled = progress.is_cancelled().then_some(Stopped::Cancelled);
    Ok(Report {
        findings,
        stopped: analysis.stopped.or(cancelled),
        elapsed: started.elapsed(),
        left_out: account.left_out.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleaning::account::{memory_registry, protect, test_env};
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
            protected: protect(&root.join("Mister Cleaner")),
            own: false,
            left_out: Vec::new(),
        })
    }

    fn file(root: &Path, rel: &str, size: usize) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![b'x'; size]).unwrap();
    }

    /// The answer when ready; a failure fails the test.
    fn ready<T>(p: Polled<T>) -> Option<T> {
        match p {
            Polled::Pending => None,
            Polled::Ready(t) => Some(t),
            Polled::Failed(why) => panic!("the task failed: {why}"),
        }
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

    /// A loader that notes whether its thread's drive errors are quiet (the loader runs first
    /// thing on the task's own thread), then gives `defs`.
    #[cfg(windows)]
    fn noting_loader(defs: &'static [Item], quiet: mpsc::Sender<bool>) -> Loader {
        Box::new(move || {
            let _ = quiet.send(crate::win32::thread_errors_are_quiet());
            defs
        })
    }

    /// Detection's thread walks folders that can be on a drive with no media: it fails such a
    /// call quietly, never with Windows' "No Disk" box (#101).
    #[cfg(windows)]
    #[test]
    fn detections_thread_fails_a_drive_without_media_quietly() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, quiet) = mpsc::channel();
        let d = Detecting::start(noting_loader(defs(INI), tx), account(tmp.path(), ""), || {});
        assert!(quiet.recv_timeout(Duration::from_secs(30)).unwrap());
        wait(|| ready(d.poll()));
    }

    /// Analyze's thread too (#101).
    #[cfg(windows)]
    #[test]
    fn analyzes_thread_fails_a_drive_without_media_quietly() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, quiet) = mpsc::channel();
        let a = Analyzing::start(
            vec![Selected {
                label: "Utilities - Alpha Logs".into(),
                defs: vec!["winapp2/Alpha Logs".into()],
                step: None,
            }],
            noting_loader(defs(INI), tx),
            account(tmp.path(), ""),
            || {},
        );
        assert!(quiet.recv_timeout(Duration::from_secs(30)).unwrap());
        wait(|| ready(a.poll())).unwrap();
    }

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
        let rows = wait(|| ready(d.poll()));
        woken.recv_timeout(Duration::from_secs(30)).unwrap();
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
        // Taken once: the task is over, and its ended channel never reads as "not yet".
        assert!(matches!(d.poll(), Polled::Failed(_)));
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
                step: None,
            },
            Selected {
                label: "Multimedia - Beta Cache".into(),
                defs: vec!["winapp2/Beta Cache".into()],
                step: None,
            },
            // A second row naming the same definition: counted once, for the first row.
            Selected {
                label: "Again - Alpha".into(),
                defs: vec!["winapp2/Alpha Logs".into()],
                step: None,
            },
            Selected {
                label: "Advanced - Wipe Free Space".into(),
                defs: vec![],
                step: None,
            },
        ];
        let a = Analyzing::start(selected, loader(defs(INI)), acc, || {});
        let report = wait(|| ready(a.poll())).unwrap();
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

    /// Asked for by its id (a saved setting's, an older version's), an item that isn't offered
    /// isn't analyzed (#149); the same browser's Session, beside it, is.
    #[test]
    fn an_item_not_offered_cannot_be_asked_for_by_its_id() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = r"Users\tester\AppData\Roaming\Mozilla\Firefox\Profiles\p";
        file(
            tmp.path(),
            &format!(r"{profile}\bookmarkbackups\a.jsonlz4"),
            9,
        );
        file(tmp.path(), &format!(r"{profile}\sessionstore.jsonlz4"), 4);
        let selected = ["backup", "session"]
            .map(|option| Selected {
                label: format!("Firefox - {option}"),
                defs: vec![format!("bleachbit/firefox/{option}")],
                step: None,
            })
            .to_vec();
        let a = Analyzing::start(
            selected,
            Box::new(|| &mcl_cleaners::definitions().items[..]),
            account(tmp.path(), ""),
            || {},
        );
        let f = wait(|| ready(a.poll())).unwrap().findings;
        assert_eq!((f[0].files, f[0].bytes), (0, 0));
        assert_eq!((f[1].files, f[1].bytes), (1, 4));
    }

    #[test]
    fn analyze_shows_its_progress_and_stops_when_cancelled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for i in 0..50 {
            file(root, &format!(r"Users\tester\AppData\Local\Gamma\f{i}"), 1);
        }
        let acc = account(root, "");
        // The last row shares the first one's definition, as Internet Explorer's "Recently Typed
        // URLs" does with its "History".
        let selected = ["Applications - Gamma", "Again - Gamma"]
            .map(|label| Selected {
                label: label.into(),
                defs: vec!["winapp2/Gamma".into()],
                step: None,
            })
            .to_vec();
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
        assert!(matches!(a.poll(), Polled::Pending));
        a.cancel();
        assert!(a.is_cancelled());
        open.send(()).unwrap();
        let report = wait(|| ready(a.poll())).unwrap();
        assert_eq!(report.stopped, Some(Stopped::Cancelled));
        // Neither row was finished, also the one whose numbers count for the other.
        let cut: Vec<bool> = report.findings.iter().map(|f| f.cut_short).collect();
        assert_eq!(cut, [true, true]);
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
                step: None,
            }],
            loader(defs(INI)),
            account(root, ""),
            || {},
        );
        let report = wait(|| ready(a.poll())).unwrap();
        assert_eq!(report.stopped, None);
        assert_eq!((report.files(), report.bytes()), (50, 100));
        assert!(a.entries() >= 50, "{}", a.entries());
    }

    #[test]
    fn a_panic_in_detection_is_a_failure_not_a_wait() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, woken) = mpsc::channel();
        let d = Detecting::start(
            Box::new(|| panic!("injected: detection")),
            account(tmp.path(), ""),
            move || {
                let _ = tx.send(());
            },
        );
        woken.recv_timeout(Duration::from_secs(30)).unwrap();
        match d.poll() {
            Polled::Failed(why) => assert!(why.contains("injected: detection"), "{why}"),
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn a_panic_in_analyze_is_a_failure_not_a_wait() {
        let tmp = tempfile::tempdir().unwrap();
        let (tx, woken) = mpsc::channel();
        let a = Analyzing::start(
            vec![Selected {
                label: "Applications - Gamma".into(),
                defs: vec!["winapp2/Gamma".into()],
                step: None,
            }],
            Box::new(|| panic!("injected: analyze")),
            account(tmp.path(), ""),
            move || {
                let _ = tx.send(());
            },
        );
        woken.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(matches!(a.poll(), Polled::Failed(_)));
    }

    #[test]
    fn a_channel_whose_thread_ended_without_answer_is_a_failure() {
        let (tx, rx) = mpsc::channel::<Result<u8, String>>();
        assert!(matches!(poll_answer(&rx), Polled::Pending));
        drop(tx);
        assert!(matches!(poll_answer(&rx), Polled::Failed(_)));
    }

    /// Own folders that can't be told: Analyze fails, with nothing looked at, never unprotected.
    #[test]
    fn without_its_own_folders_analyze_does_not_run() {
        let tmp = tempfile::tempdir().unwrap();
        file(tmp.path(), r"Users\tester\AppData\Local\Gamma\a", 5);
        let ini = "[Gamma *]\nLangSecRef=3021\nFileKey1=%LocalAppData%\\Gamma|*\n";
        let mut acc = Arc::into_inner(account(tmp.path(), "")).unwrap();
        acc.protected = protect(Path::new("not a full path"));
        let a = Analyzing::start(
            vec![Selected {
                label: "Applications - Gamma".into(),
                defs: vec!["winapp2/Gamma".into()],
                step: None,
            }],
            loader(defs(ini)),
            Arc::new(acc),
            || {},
        );
        let refused = wait(|| ready(a.poll())).unwrap_err();
        assert!(refused.0.contains("not a full path"), "{refused}");
    }

    #[test]
    fn what_analyze_left_out_is_counted_per_row() {
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        let local = root.join(r"Users\tester\AppData\Local");
        file(&root, r"Users\tester\AppData\Local\Gamma\a", 5);
        file(&root, r"Users\tester\AppData\Local\Gamma\own\b", 6);
        let ini = "[Gamma *]\nLangSecRef=3021\nDetectFile=%ProgramFiles%\\Gamma\n\
                   FileKey1=%LocalAppData%\\Gamma|*|RECURSE\n\
                   [Unknown Place *]\nLangSecRef=3021\nDetectFile=%ProgramFiles%\\U\n\
                   FileKey1=%NoSuchVariable%\\U|*\n";
        // Mister Cleaner's own folder inside an item's folder: left out, and counted.
        let acc = Arc::new(Account {
            env: test_env(&root),
            registry: Arc::new(memory_registry("")),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: protect(&local.join(r"Gamma\own")),
            own: false,
            left_out: Vec::new(),
        });
        let a = Analyzing::start(
            vec![
                Selected {
                    label: "Applications - Gamma".into(),
                    defs: vec!["winapp2/Gamma".into()],
                    step: None,
                },
                Selected {
                    label: "Applications - Unknown Place".into(),
                    defs: vec!["winapp2/Unknown Place".into()],
                    step: None,
                },
            ],
            loader(defs(ini)),
            acc,
            || {},
        );
        let report = wait(|| ready(a.poll())).unwrap();
        let f = &report.findings;
        assert_eq!((f[0].files, f[0].bytes), (1, 5));
        assert_eq!(f[0].skipped, 1);
        // A path it couldn't use: nothing found, and not taken for "empty".
        assert_eq!((f[1].files, f[1].skipped), (0, 1));
    }

    /// The rows that are more than files and registry values are read, from the test profile alone;
    /// nothing can clean them yet, so the sums leave them out.
    #[test]
    fn a_step_is_read_and_not_summed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        file(root, r"Users\tester\AppData\Local\Gamma\a", 5);
        file(root, r"Windows.old\Windows\explorer.exe", 700);
        std::fs::write(
            root.join("system.txt"),
            "recycle-bin = 3 4000\nclipboard = yes\nnetwork-passwords = 2\n",
        )
        .unwrap();
        let mut selected = vec![Selected {
            label: "Applications - Gamma".into(),
            defs: vec!["winapp2/Gamma".into()],
            step: None,
        }];
        selected.extend(Step::ALL.map(|step| Selected {
            label: step.item().into(),
            defs: Vec::new(),
            step: Some(step),
        }));
        let start = |open: mpsc::Receiver<()>| {
            let fixture = defs(INI);
            Analyzing::start(
                selected.clone(),
                Box::new(move || {
                    open.recv().unwrap();
                    fixture
                }),
                account(root, ""),
                || {},
            )
        };
        let (open, gate) = mpsc::channel();
        let a = start(gate);
        open.send(()).unwrap();
        let report = wait(|| ready(a.poll())).unwrap();
        assert_eq!((report.files(), report.bytes()), (1, 5));
        let of = |step: Step| {
            let mut all = report.findings.iter();
            all.find(|f| f.label == step.item()).unwrap()
        };
        assert!(report.findings.iter().all(|f| !f.not_yet && !f.cut_short));
        assert_eq!(
            (of(Step::RecycleBin).files, of(Step::RecycleBin).bytes),
            (3, 4000)
        );
        assert_eq!(
            (of(Step::OldWindows).files, of(Step::OldWindows).bytes),
            (1, 700)
        );
        assert_eq!(of(Step::NetworkPasswords).registry, 2);
        assert_eq!(
            of(Step::Clipboard).step,
            Some((Step::Clipboard, Reading::There))
        );
        assert_eq!(
            of(Step::DnsCache).step,
            Some((Step::DnsCache, Reading::Unknown))
        );

        // Cancelled first: none is read, and each says that it isn't finished.
        let (open, gate) = mpsc::channel();
        let a = start(gate);
        a.cancel();
        open.send(()).unwrap();
        let report = wait(|| ready(a.poll())).unwrap();
        assert_eq!(report.stopped, Some(Stopped::Cancelled));
        for f in &report.findings[1..] {
            assert!(f.cut_short && f.step.is_none(), "{f:?}");
        }
    }
}
