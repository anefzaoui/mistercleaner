//! Custom Clean's work in the background: finding the installed applications, and Analyze. Each
//! runs on a thread of its own; the window looks at it once per frame and never waits for it.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS};
use mcl_cleaners::{Item, Limits, Options, Progress, Stopped, Target};

use super::account::Account;
use super::catalog::{self, Row};

/// Gives the definitions, on the background thread: reading them all takes a moment.
pub type Loader = Box<dyn FnOnce() -> &'static [Item] + Send>;

/// The vendored definitions, read once.
pub fn vendored() -> Loader {
    Box::new(|| &mcl_cleaners::definitions().items[..])
}

/// Finding which applications are installed: the Applications tab's rows, once done.
pub struct Detecting {
    rx: mpsc::Receiver<Vec<Row>>,
}

impl Detecting {
    /// Starts looking; `wake` is called once the rows are ready (to draw the window again).
    pub fn start(defs: Loader, account: Arc<Account>, wake: impl Fn() + Send + 'static) -> Detecting {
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
                let rows = catalog::app_rows(PAGE_ITEMS, APP_GROUPS, defs, &found, account.windows);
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
            Some(o) if !o.is_empty() => {
                (self.progress.items_started().saturating_sub(1) as f32 / o.len() as f32)
                    .clamp(0.0, 1.0)
            }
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
