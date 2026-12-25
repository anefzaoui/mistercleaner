//! The Registry section's work behind its page (#20): the scan on a thread of its own, the issues
//! it found with their ticks, and the list as text. The rules are in [`mcl_registry`], this PC is
//! read by `win32/leftovers.rs`. Nothing here changes the registry.
//!
//! The log gets counts and times, never a path, a key or a name.

pub mod demo;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side tells the others (#20)")
)]
pub mod fix;
pub mod place;
pub mod save;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use mcl_registry::{Check, Finding, Pc, Progress, Report};

use self::fix::Became;
use crate::tools::reading::{News, Reading, Stands};

/// The scans that haven't ended, those left behind among them.
static SCANS: AtomicUsize = AtomicUsize::new(0);

/// The count that a new thread is one of: `all`. Tests run at the same time in one program: each
/// thread of theirs counts alone, so that the others take no place from it.
fn counted_in(all: &'static AtomicUsize) -> &'static AtomicUsize {
    if cfg!(test) {
        Box::leak(Box::default())
    } else {
        all
    }
}

/// How often the page hears how far a scan is.
const EVERY: Duration = Duration::from_millis(50);

/// An issue in the list.
#[derive(Clone, Debug)]
pub struct Issue {
    pub finding: Finding,
    pub ticked: bool,
    /// Why the last fix left it.
    pub left: Option<&'static str>,
}

/// How the scan stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stand {
    /// Not scanned yet.
    #[default]
    Never,
    Scanning,
    Done,
    /// The person stopped it: what was found by then is listed.
    Stopped,
    /// Windows didn't answer in time.
    Late,
    /// It ended in a failure of ours, or couldn't start.
    Failed,
}

/// The scan and what it found.
#[derive(Default)]
pub struct Scan {
    pub stand: Stand,
    pub issues: Vec<Issue>,
    /// Places that couldn't be read whole.
    pub unread: usize,
    /// The checks of this scan and how far it is.
    checks: Vec<Check>,
    at: Option<Progress>,
    stop: Arc<AtomicBool>,
    reading: Option<Reading<Report, Progress>>,
}

impl Scan {
    /// Starts a scan of `checks` on `pc`; one that runs goes on.
    pub fn start(
        &mut self,
        pc: Box<dyn Pc + Send>,
        checks: Vec<Check>,
        wake: impl Fn() + Send + 'static,
    ) {
        if self.reading.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        *self = Scan {
            checks: checks.clone(),
            stop: stop.clone(),
            ..Scan::default()
        };
        let work = move |tell: &dyn Fn(News<Report, Progress>) -> bool| {
            let began = Instant::now();
            let mut told: Option<(Check, Instant)> = None;
            let report = mcl_registry::scan(&*pc, &checks, &mut |p| {
                let due = told.is_none_or(|(c, at)| c != p.check || at.elapsed() >= EVERY);
                if due {
                    told = Some((p.check, Instant::now()));
                }
                // Nobody listens any more: the page went on without this scan.
                (!due || tell(News::Detail(0, p))) && !stop.load(Ordering::SeqCst)
            });
            tracing::info!(
                "Registry: {} checks, {} issues, {} places not read, stopped: {}, {} ms",
                checks.len(),
                report.findings.len(),
                report.unread.len() + report.cut.len() + report.odd,
                report.stopped,
                began.elapsed().as_millis()
            );
            tell(News::Rows(report));
        };
        self.reading = Reading::start(counted_in(&SCANS), Instant::now(), work, wake);
        self.stand = match self.reading {
            Some(_) => Stand::Scanning,
            None => Stand::Failed,
        };
    }

    /// Asks a running scan to end; what it found by then comes with its end.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Takes in what a running scan has told by `now`; true when the issues changed.
    pub fn look(&mut self, now: Instant) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let (news, stands) = reading.look(now);
        let mut changed = false;
        for n in news {
            match n {
                News::Detail(_, p) => self.at = Some(p),
                News::Rows(report) => {
                    self.take(report);
                    changed = true;
                }
            }
        }
        if changed {
            // The report is all there is to come: a new scan needn't wait for the thread's end.
            self.reading = None;
        } else if stands != Stands::Reading {
            self.reading = None;
            self.stand = match stands {
                Stands::Late => Stand::Late,
                _ => Stand::Failed,
            };
        }
        changed
    }

    fn take(&mut self, report: Report) {
        self.unread = report.unread.len() + report.cut.len() + report.odd;
        self.stand = if report.stopped {
            Stand::Stopped
        } else {
            Stand::Done
        };
        self.issues = report
            .findings
            .into_iter()
            .map(|finding| Issue {
                ticked: finding.proven(),
                finding,
                left: None,
            })
            .collect();
    }

    /// The ticked issues.
    pub fn chosen(&self) -> Vec<Finding> {
        let ticked = self.issues.iter().filter(|i| i.ticked);
        ticked.map(|i| i.finding.clone()).collect()
    }

    /// Takes in what became of `finding`: what isn't there any more leaves the list, what was
    /// left stays in it with the reason, not ticked.
    pub fn became(&mut self, finding: &Finding, became: Became) {
        let left = match became {
            Became::Fixed | Became::Gone => {
                self.issues.retain(|i| i.finding != *finding);
                return;
            }
            Became::NotReached => return,
            Became::Partly => "Only a part of it was removed. Undo puts that back.",
            Became::Left(why) => why.text(),
        };
        for issue in self.issues.iter_mut().filter(|i| i.finding == *finding) {
            issue.ticked = false;
            issue.left = Some(left);
        }
    }

    /// How much of the scan is done, each check for the same share.
    pub fn fraction(&self) -> f32 {
        if matches!(self.stand, Stand::Done) {
            return 1.0;
        }
        let Some(at) = self.at else { return 0.0 };
        let Some(place) = self.checks.iter().position(|c| *c == at.check) else {
            return 0.0;
        };
        let part = if at.of == 0 {
            0.0
        } else {
            at.done as f32 / at.of as f32
        };
        (place as f32 + part) / self.checks.len() as f32
    }

    /// The check in work.
    pub fn current(&self) -> Option<Check> {
        self.at.map(|p| p.check)
    }

    pub fn ticked(&self) -> usize {
        self.issues.iter().filter(|i| i.ticked).count()
    }

    /// Whether there are issues and all are ticked.
    pub fn all_ticked(&self) -> bool {
        !self.issues.is_empty() && self.issues.iter().all(|i| i.ticked)
    }

    /// Ticks or unticks `ids`.
    pub fn tick(&mut self, ids: &[usize], on: bool) {
        for id in ids {
            if let Some(issue) = self.issues.get_mut(*id) {
                issue.ticked = on;
            }
        }
    }

    /// Ticks or unticks every issue.
    pub fn tick_all(&mut self, on: bool) {
        self.issues.iter_mut().for_each(|i| i.ticked = on);
    }

    /// Every issue of the same checks as `ids`.
    pub fn same_kind(&self, ids: &[usize]) -> Vec<usize> {
        let kinds: BTreeSet<Check> = ids
            .iter()
            .filter_map(|id| Some(self.issues.get(*id)?.finding.check))
            .collect();
        (0..self.issues.len())
            .filter(|id| kinds.contains(&self.issues[*id].finding.check))
            .collect()
    }
}

/// What an issue of `check` is called in the list.
pub fn problem(check: Check) -> &'static str {
    match check {
        Check::SharedDlls => "Missing Shared DLL",
        Check::FileExtensions => "Unused File Extension",
        Check::Applications => "Removed Application",
        Check::AppPaths => "Application Path",
        Check::Startup => "Run At Startup",
        Check::MuiCache => "MUI Cache",
    }
}

/// Why an entry of `check` is listed.
pub fn why(check: Check) -> &'static str {
    match check {
        Check::SharedDlls => "The file isn't there any more, only a count of its users.",
        Check::FileExtensions => "It only names a file type that isn't registered.",
        Check::Applications => "Its uninstaller and its folder aren't there any more.",
        Check::AppPaths => "The program it leads to isn't there any more.",
        Check::Startup => "The program it starts isn't there any more.",
        Check::MuiCache => "It keeps the name of a program that isn't there any more.",
    }
}

/// Whose an issue is; `account`: the one Mister Cleaner runs as.
pub fn whose(finding: &Finding, account: Option<&str>) -> String {
    if finding.everyones() {
        "Everyone".into()
    } else {
        account.unwrap_or("This account").to_owned()
    }
}

/// The PC a scan looks at: this one, or a made-up one (see [`demo`]). None: this system has no
/// registry.
pub fn pc() -> Option<Box<dyn Pc + Send>> {
    if demo::asked_for().is_some() {
        return Some(Box::new(demo::pc()));
    }
    #[cfg(windows)]
    return Some(Box::new(crate::win32::leftovers::ThisRegistry));
    #[cfg(not(windows))]
    None
}

#[cfg(test)]
mod tests;
