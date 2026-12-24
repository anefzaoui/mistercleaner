//! The check itself: Custom Clean's Analyze of the safe items, Startup's list and Windows'
//! protections, at once and each on a thread of its own. It only looks. The page asks it once a
//! frame how far it is and never waits for it.

use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use mcl_cleaners::Stopped;
use mcl_health::cards::{Files, Looked, Startup, Topic};
use mcl_health::protection::{Kind, Protection};

use super::demo;
use crate::appicons::Known;
use crate::cleaning::state::SafeItem;
use crate::cleaning::task::{Analyzing, Finding, Polled, Report, Selected};
use crate::cleaning::{Custom, Wake};
use crate::pages::tools::startup;
use crate::tools::reading::{News, Reading, Stands};

/// An item looked at, and what it holds.
#[derive(Clone, Debug)]
pub struct Item {
    pub topic: Topic,
    /// The program or part of Windows it belongs to.
    pub program: String,
    pub icon: Known,
    /// Named by the item alone.
    pub finding: Finding,
}

/// What a check gave.
pub struct Found {
    pub items: Vec<Item>,
    /// The Privacy and the Space card's sums, or why there are none.
    pub files: Looked<[Files; 2]>,
    pub startup: Looked<Startup>,
    /// One for each [`Kind`], in their order.
    pub protections: Vec<Protection>,
    /// Windows' build, for its own pages; 0 when it isn't known.
    pub build: u32,
}

impl Found {
    pub fn of(&self, topic: Topic) -> Looked<Files> {
        let i = usize::from(topic != Topic::Privacy);
        self.files
            .as_ref()
            .map(|f| f[i].clone())
            .map_err(Clone::clone)
    }
}

/// How far a check is, as the page draws it.
pub struct Progress {
    /// 0 to 1.
    pub fraction: f32,
    /// Each step, and how it stands.
    pub steps: [(&'static str, String); 3],
}

enum FilesStep {
    /// The installed programs are being looked for.
    Finding,
    Running(Analyzing, Vec<SafeItem>, [Files; 2]),
    Done(Vec<Item>, Looked<[Files; 2]>),
}

/// The readings of Windows' protections that haven't ended.
static THREADS: AtomicUsize = AtomicUsize::new(0);

/// How long one answer about the protections is waited for: the antivirus takes two questions to
/// Windows, which gives each 15 s.
const PATIENCE: Duration = Duration::from_secs(40);

pub struct Checking {
    files: FilesStep,
    startup: bool,
    asking: Option<Reading<u32, Protection>>,
    told: [Option<Protection>; 4],
    build: u32,
}

impl Checking {
    pub fn start(
        custom: &mut Custom,
        startup: &mut startup::State,
        wake: &Wake,
        ctx: &egui::Context,
    ) -> Checking {
        custom.find_apps(wake);
        startup.read_now(ctx);
        let woken = wake.clone();
        Checking {
            files: FilesStep::Finding,
            startup: true,
            asking: Reading::start(&THREADS, Instant::now(), ask, move || woken())
                .map(|r| r.waiting(PATIENCE)),
            told: [const { None }; 4],
            build: 0,
        }
    }

    /// Takes in what the threads have told by `now`; what was found, once all three are through.
    pub fn step(
        &mut self,
        custom: &mut Custom,
        startup: &mut startup::State,
        wake: &Wake,
        ctx: &egui::Context,
        now: Instant,
    ) -> Option<Found> {
        self.files_step(custom, wake);
        self.startup = startup.look(ctx);
        self.protections_step(now);
        if self.startup || self.asking.is_some() || !matches!(self.files, FilesStep::Done(..)) {
            return None;
        }
        let done = FilesStep::Done(Vec::new(), Err(String::new()));
        let FilesStep::Done(items, files) = std::mem::replace(&mut self.files, done) else {
            return None;
        };
        let told = std::mem::take(&mut self.told);
        Some(Found {
            items,
            files,
            startup: startup.told(),
            protections: Kind::ALL
                .into_iter()
                .zip(told)
                .map(|(kind, p)| p.unwrap_or_else(|| Protection::unanswered(kind)))
                .collect(),
            build: self.build,
        })
    }

    fn files_step(&mut self, custom: &mut Custom, wake: &Wake) {
        match &mut self.files {
            FilesStep::Finding if !custom.finding_apps() => {
                let (safe, sums) = pick(custom.safe(), custom.apps_failed());
                self.files = if safe.is_empty() {
                    FilesStep::Done(Vec::new(), Ok(sums))
                } else {
                    let selected = safe.iter().map(selected).collect();
                    FilesStep::Running(custom.analyze_only(selected, wake), safe, sums)
                };
            }
            FilesStep::Running(analyzing, safe, sums) => {
                let (items, files) = match analyzing.poll() {
                    Polled::Pending => return,
                    Polled::Ready(Ok(report)) => {
                        let safe = std::mem::take(safe);
                        let (items, sums) = sort_out(safe, report, sums.clone());
                        (items, Ok(sums))
                    }
                    Polled::Ready(Err(refused)) => {
                        tracing::warn!("Health Check: Analyze didn't run: {refused}");
                        let why = format!(
                            "Mister Cleaner can't make sure that it leaves its own files alone: {}.",
                            refused.0
                        );
                        (Vec::new(), Err(why))
                    }
                    Polled::Failed(why) => {
                        tracing::warn!("Health Check: Analyze ended without results ({why})");
                        let why = "Something went wrong inside Mister Cleaner; the log has the \
                                   details.";
                        (Vec::new(), Err(why.into()))
                    }
                };
                self.files = FilesStep::Done(items, files);
            }
            FilesStep::Finding | FilesStep::Done(..) => {}
        }
    }

    fn protections_step(&mut self, now: Instant) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        let (news, stands) = asking.look(now);
        for n in news {
            match n {
                News::Rows(build) => self.build = build,
                News::Detail(i, p) => {
                    if let Some(told) = self.told.get_mut(i) {
                        *told = Some(p);
                    }
                }
            }
        }
        if stands != Stands::Reading {
            self.asking = None;
        }
    }

    pub fn cancel(&self) {
        if let FilesStep::Running(analyzing, ..) = &self.files {
            analyzing.cancel();
        }
        // The other two only read a few settings: nobody listens to them any more.
    }

    pub fn progress(&self) -> Progress {
        Progress {
            fraction: self.fraction(),
            steps: self.steps(),
        }
    }

    /// The files take nearly all the time.
    fn fraction(&self) -> f32 {
        let files = match &self.files {
            FilesStep::Finding => 0.0,
            FilesStep::Running(a, ..) => a.fraction(),
            FilesStep::Done(..) => 1.0,
        };
        let protections = if self.asking.is_none() {
            1.0
        } else {
            self.answered() as f32 / 4.0
        };
        0.9 * files + 0.05 * f32::from(u8::from(!self.startup)) + 0.05 * protections
    }

    fn answered(&self) -> usize {
        self.told.iter().flatten().count()
    }

    fn steps(&self) -> [(&'static str, String); 3] {
        let files = match &self.files {
            FilesStep::Finding => "Looking for installed programs".into(),
            FilesStep::Running(a, ..) => match a.current() {
                Some(item) => item.to_string(),
                None => "Getting ready".into(),
            },
            FilesStep::Done(..) => "Done".into(),
        };
        let startup = if self.startup {
            "Reading the list"
        } else {
            "Done"
        };
        let protections = match self.asking {
            Some(_) => format!("{} of 4 answered", self.answered()),
            None => "Done".into(),
        };
        [
            ("Browser files and leftovers", files),
            ("Programs that start with Windows", startup.into()),
            ("Windows' protections", protections),
        ]
    }
}

/// The safe items to look at, and each card's sums before anything was looked at: what the
/// person unticked is only counted.
fn pick(safe: Vec<SafeItem>, no_programs: bool) -> (Vec<SafeItem>, [Files; 2]) {
    let mut sums = [(); 2].map(|()| Files {
        no_programs,
        ..Files::default()
    });
    let (ticked, unticked): (Vec<_>, Vec<_>) = safe.into_iter().partition(|i| i.ticked);
    for i in unticked {
        sums[usize::from(!i.browser)].unticked += 1;
    }
    (ticked, sums)
}

fn selected(i: &SafeItem) -> Selected {
    Selected {
        label: format!("{} - {}", i.group, i.label),
        defs: i.defs.clone(),
    }
}

/// Analyze's `report` of the items `safe`, one finding for each in their order, as rows and sums.
fn sort_out(safe: Vec<SafeItem>, report: Report, mut sums: [Files; 2]) -> (Vec<Item>, [Files; 2]) {
    let stopped = report.stopped.is_some_and(|s| s != Stopped::Cancelled);
    let mut items = Vec::new();
    for (i, mut finding) in safe.into_iter().zip(report.findings) {
        let sum = &mut sums[usize::from(!i.browser)];
        sum.items += 1;
        sum.files += finding.files;
        sum.bytes += finding.bytes;
        sum.registry += finding.registry;
        sum.skipped += finding.skipped;
        sum.cut_short |= finding.cut_short;
        finding.label = i.label;
        items.push(Item {
            topic: if i.browser {
                Topic::Privacy
            } else {
                Topic::Space
            },
            program: i.group,
            icon: i.icon,
            finding,
        });
    }
    // The account's folders that weren't looked at at all count as left out.
    for sum in &mut sums {
        sum.skipped += report.left_out.len() as u64;
        sum.cut_short |= stopped;
    }
    (items, sums)
}

/// Asks Windows about its protections, on a thread of its own: the quick ones first. The time
/// Windows last looked for updates can take longest, so its row is told without it before.
fn ask(tell: &dyn Fn(News<u32, Protection>) -> bool) {
    if demo::only_made_up() {
        tell(News::Rows(demo::BUILD));
        for (i, p) in demo::protections().into_iter().enumerate() {
            tell(News::Detail(i, p));
        }
        return;
    }
    #[cfg(windows)]
    ask_windows(tell);
}

#[cfg(windows)]
fn ask_windows(tell: &dyn Fn(News<u32, Protection>) -> bool) {
    use mcl_health::protection as judge;
    use mcl_sysinfo::os::{OsSystem, View};
    use mcl_sysinfo::os_more;
    let sys = crate::win32::OsWin;
    let reg = |key: &str, value: &str| sys.reg(View::Native, key, value);
    let told = |p: Protection| {
        let place = Kind::ALL.iter().position(|k| *k == p.kind);
        tell(News::Detail(place.unwrap_or_default(), p))
    };
    let build = sys.version().2;
    let set = judge::update_settings(&reg, build);
    let quick = tell(News::Rows(build))
        && told(judge::uac(&judge::uac_settings(&reg)))
        && told(judge::updates(&set, build, sys.now(), None));
    if !quick {
        return;
    }
    let others = sys
        .wmi(judge::FIREWALLS.0, judge::FIREWALLS.1)
        .map(|rows| judge::firewall_programs(&rows));
    let profiles = os_more::firewall(&sys);
    let service = sys.service_running("mpssvc");
    if !told(judge::firewall(&profiles, service, &others)) {
        return;
    }
    let products = os_more::read_antivirus(&sys);
    let defender = os_more::read_defender(&sys);
    // Asked after its list: an empty one of a Security Center that hasn't started says nothing.
    let center = sys.service_running("wscsvc");
    if !told(judge::antivirus(&products, &defender, center, sys.now())) {
        return;
    }
    if let Ok(times) = os_more::read_updates(&sys) {
        told(judge::updates(&set, build, sys.now(), Some(&times)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn safe(browser: bool, label: &str, ticked: bool) -> SafeItem {
        SafeItem {
            group: if browser {
                "Example Browser"
            } else {
                "Windows"
            }
            .into(),
            label: label.into(),
            browser,
            ticked,
            icon: Known::default(),
            defs: vec![label.into()],
        }
    }

    #[test]
    fn what_was_unticked_is_counted_and_not_looked_at() {
        let all = vec![
            safe(true, "a", true),
            safe(true, "b", false),
            safe(false, "c", false),
            safe(false, "d", false),
        ];
        let (picked, sums) = pick(all, false);
        assert_eq!(picked.len(), 1);
        assert_eq!(selected(&picked[0]).label, "Example Browser - a");
        assert_eq!((sums[0].unticked, sums[1].unticked), (1, 2));
    }

    /// Two ways to the same number: each card's sum is its own rows'.
    #[test]
    fn each_finding_goes_to_its_card() {
        let finding = |files, skipped| Finding {
            files,
            bytes: files * 10,
            skipped,
            ..Finding::default()
        };
        let picked = vec![
            safe(true, "a", true),
            safe(false, "b", true),
            safe(false, "c", true),
        ];
        let report = Report {
            findings: vec![finding(1, 0), finding(2, 3), finding(4, 0)],
            ..Report::default()
        };
        let (items, sums) = sort_out(picked, report.clone(), Default::default());
        assert_eq!((sums[0].files, sums[1].files), (1, 6));
        assert_eq!((sums[0].bytes, sums[1].bytes), (10, 60));
        assert_eq!((sums[0].skipped, sums[1].skipped), (0, 3));
        for (n, topic) in [Topic::Privacy, Topic::Space].into_iter().enumerate() {
            let of = items.iter().filter(|i| i.topic == topic);
            assert_eq!(of.map(|i| i.finding.files).sum::<u64>(), sums[n].files);
        }
        // What wasn't looked at makes no card whole.
        let less = Report {
            left_out: vec!["Documents"],
            stopped: Some(Stopped::Time),
            ..report
        };
        let (_, sums) = sort_out(vec![], less, Default::default());
        assert!(sums.iter().all(|s| s.skipped == 1 && s.cut_short));
    }
}
