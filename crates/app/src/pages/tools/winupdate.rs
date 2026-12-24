//! Tools > Windows Update (#80): what Windows itself offers this PC, what is hidden, what it has
//! installed, and its history. The reference has no such page: it follows Mister Cleaner's own
//! design.
//!
//! Opening the page reads a few registry values (policies, the service) and asks Windows Update
//! nothing. "Check for updates" goes online; nothing else here does. The Installed and History tabs
//! read what is on this PC, when they are first opened.
//!
//! The acts are written, with their question and a result for each update, but stay off
//! ([`is_on`]): their buttons are drawn off with the reason, and what starts one asks again.

use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui::{Color32, Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_winupdate::acts::{Act, Became, Plan, Report};
use mcl_winupdate::codes::{self, Cause};
use mcl_winupdate::history::{Entry, History};
use mcl_winupdate::standing::Standing;
use mcl_winupdate::update::{Answer, Fail, Group, Update, What};

use crate::appicons::{Kind, Known};
use crate::list::{Command, SortKey};
use crate::pages::custom::{count_text, px, size_text};
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::pages::{bottom_bar, heading};
use crate::text::{self, UI};
use crate::theme;
use crate::widgets as w;

mod demo;
mod job;

use job::{Job, Look};

#[cfg(windows)]
use crate::win32::winupdate::acts::is_on;
/// Only Windows has these acts.
#[cfg(not(windows))]
fn is_on(_: Act) -> bool {
    false
}

// The acts' buttons are drawn off. An act goes on with its runs in test machines (REVIEW.md, System
// changes), and with the text of tools/release/README.txt.
const _: () = assert!(
    !crate::abilities::INSTALL_UPDATES
        && !crate::abilities::HIDE_UPDATES
        && !crate::abilities::REMOVE_UPDATES,
    "no act of Windows Update was run in a test machine yet"
);

/// Whether to stop.
type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// Does a plan: whether without a restore point, who hears how far it is, whether to stop.
type Change = fn(&Plan, bool, &dyn Fn(usize, u8), Stop) -> Report;

/// Where the page's facts come from, and what does its acts: this PC, or made-up ones.
#[derive(Clone, Copy)]
struct Source {
    standing: fn() -> Standing,
    search: fn(What, Stop) -> Result<Answer, Fail>,
    history: fn(Stop) -> Result<History, Fail>,
    change: Change,
}

impl Source {
    fn this_pc() -> Source {
        #[cfg(windows)]
        {
            use crate::win32::winupdate as real;
            Source {
                standing: real::standing,
                search: |what, stop| real::search(what, stop),
                history: |stop| real::history(stop),
                change: |plan, without, tell, stop| real::acts::change(plan, without, tell, stop),
            }
        }
        // Only Windows has Windows Update.
        #[cfg(not(windows))]
        Source {
            standing: Standing::default,
            search: |_, _| Err(Fail::NoAgent),
            history: |_| Err(Fail::NoAgent),
            change: |_, _, _, _| Report::Refused("This system has no Windows Update."),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Offered,
    Hidden,
    Installed,
    History,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Offered, Tab::Hidden, Tab::Installed, Tab::History];

    fn label(self) -> &'static str {
        match self {
            Tab::Offered => "Offered",
            Tab::Hidden => "Hidden",
            Tab::Installed => "Installed",
            Tab::History => "History",
        }
    }

    /// The acts on its rows, each with its button.
    fn acts(self) -> &'static [Act] {
        match self {
            Tab::Offered => &[Act::Install, Act::Hide],
            Tab::Hidden => &[Act::Unhide],
            Tab::Installed => &[Act::Remove, Act::RollBack],
            Tab::History => &[],
        }
    }
}

/// Something Windows Update is asked for, as far as it is.
enum Asked<T> {
    Not,
    Going(Job<Result<T, Fail>>),
    Have(T),
    Failed(Fail),
    /// It didn't end when it was asked to: its thread is left behind.
    LetGo,
    /// Not asked: too many questions never came back.
    Full,
    /// Our own fault.
    Broken,
}

impl<T: Send + 'static> Asked<T> {
    fn start(
        ctx: &egui::Context,
        threads: &'static AtomicUsize,
        ask: impl FnOnce(Stop) -> Result<T, Fail> + Send + 'static,
    ) -> Asked<T> {
        let ctx = ctx.clone();
        Job::start(threads, ask, move || ctx.request_repaint()).map_or(Asked::Full, Asked::Going)
    }

    /// Takes in an answer that has come, or lets go of a question that was stopped and hasn't ended
    /// after `patience`; true when something changed.
    fn look(&mut self, patience: Duration) -> bool {
        let Asked::Going(job) = self else {
            return false;
        };
        *self = match job.look() {
            Look::Going if job.is_lost(patience) => Asked::LetGo,
            Look::Going => return false,
            Look::Done(Ok(answer)) => Asked::Have(answer),
            Look::Done(Err(why)) => Asked::Failed(why),
            Look::Broken => Asked::Broken,
        };
        true
    }
}

impl<T> Asked<T> {
    fn job(&self) -> Option<&Job<Result<T, Fail>>> {
        match self {
            Asked::Going(job) => Some(job),
            _ => None,
        }
    }
}

/// An act, from its question to its end.
enum Acting {
    No,
    Asking {
        plan: Plan,
        /// Why there is no restore point: then it is asked whether to go on without one.
        no_point: Option<String>,
        scroll: f32,
    },
    Going {
        plan: Plan,
        job: Job<Report>,
        /// The update being done, by its place, and how far it is.
        at: Arc<Mutex<(usize, u8)>>,
    },
    /// It didn't end when it was asked to. The lists go on; no other act starts beside it.
    Left {
        plan: Plan,
        job: Job<Report>,
    },
}

impl Acting {
    fn asking(plan: Plan) -> Acting {
        Acting::Asking {
            plan,
            no_point: None,
            scroll: 0.0,
        }
    }
}

/// Longer than the reader itself waits for Windows to let a stopped question go.
const PATIENCE: Duration = Duration::from_secs(30);

/// The page's state across frames.
pub struct State {
    source: Source,
    /// Whether an act may be started; a test says yes, with a made-up system behind it.
    on: fn(Act) -> bool,
    /// The threads its questions and acts have, those left behind among them.
    threads: &'static AtomicUsize,
    /// How long a stopped question may still take before it is let go of.
    patience: Duration,
    tab: Tab,
    standing: Standing,
    /// The last frame the page was drawn in.
    seen: Option<u64>,
    offered: Asked<Answer>,
    installed: Asked<Answer>,
    history: Asked<History>,
    views: [View; 4],
    acting: Acting,
    /// What the last act came to, in words, and each update's own result by its id.
    last: Option<String>,
    results: HashMap<String, String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            source: demo::SOURCE,
            on: is_on,
            threads: job::threads(),
            patience: PATIENCE,
            tab: Tab::default(),
            standing: Standing::default(),
            seen: None,
            offered: Asked::Not,
            installed: Asked::Not,
            history: Asked::Not,
            views: Default::default(),
            acting: Acting::No,
            last: None,
            results: HashMap::new(),
        }
    }
}

impl State {
    /// The page is drawn now: reads the policies on each visit, takes in the answers, and asks for
    /// the tab's own list when it is one that stays on this PC.
    fn update(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let first = self.seen.is_none();
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        self.seen = Some(frame);
        if first {
            match demo::asked_for() {
                Some(which) => {
                    self.standing = (self.source.standing)();
                    demo::show(self, &which);
                    self.lay_all();
                }
                None => self.source = Source::this_pc(),
            }
        }
        if opened && !first || first && demo::asked_for().is_none() {
            self.standing = (self.source.standing)();
        }

        if self.offered.look(self.patience) {
            self.lay(Tab::Offered);
            self.lay(Tab::Hidden);
        }
        if self.installed.look(self.patience) {
            self.lay(Tab::Installed);
        }
        if self.history.look(self.patience) {
            self.lay(Tab::History);
        }
        self.look_at_act();

        let again = ui.input(|i| i.key_pressed(Key::F5));
        let not_asked = match self.tab {
            // Only the button asks for these: that goes online.
            Tab::Offered | Tab::Hidden => false,
            Tab::Installed => matches!(self.installed, Asked::Not) || again,
            Tab::History => matches!(self.history, Asked::Not) || again,
        };
        if not_asked && !self.is_busy() {
            self.ask(ui.ctx());
        }
        if self.is_busy() {
            // The seconds go on without anything else to wake the window.
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
    }

    /// Asks Windows Update for what the open tab shows. For Offered and Hidden this goes online.
    fn ask(&mut self, ctx: &egui::Context) {
        self.last = None;
        self.results.clear();
        let source = self.source;
        match self.tab {
            Tab::Offered | Tab::Hidden => {
                self.offered = Asked::start(ctx, self.threads, move |s| {
                    (source.search)(What::Offered, s)
                });
                self.lay(Tab::Offered);
                self.lay(Tab::Hidden);
            }
            Tab::Installed => {
                self.installed = Asked::start(ctx, self.threads, move |s| {
                    (source.search)(What::Installed, s)
                });
                self.lay(Tab::Installed);
            }
            Tab::History => {
                self.history = Asked::start(ctx, self.threads, move |s| (source.history)(s));
                self.lay(Tab::History);
            }
        }
    }

    /// Whether a question or an act is going on.
    fn is_busy(&self) -> bool {
        self.offered.job().is_some()
            || self.installed.job().is_some()
            || self.history.job().is_some()
            || matches!(self.acting, Acting::Going { .. })
    }

    fn stop(&self) {
        if let Some(job) = self.offered.job().or(self.installed.job()) {
            job.stop();
        }
        if let Some(job) = self.history.job() {
            job.stop();
        }
        if let Acting::Going { job, .. } = &self.acting {
            job.stop();
        }
    }

    fn is_stopping(&self) -> bool {
        let act = match &self.acting {
            Acting::Going { job, .. } => job.is_stopping(),
            _ => false,
        };
        let search = self.offered.job().or(self.installed.job());
        act || search.is_some_and(Job::is_stopping)
            || self.history.job().is_some_and(Job::is_stopping)
    }

    fn lay_all(&mut self) {
        for tab in Tab::ALL {
            self.lay(tab);
        }
    }

    /// Works out a tab's rows from what is known now.
    fn lay(&mut self, tab: Tab) {
        let updates = |of: &Asked<Answer>, hidden: Option<bool>| match of {
            Asked::Have(a) => {
                let all = a.updates.iter();
                let these = all.filter(|u| hidden.is_none_or(|h| u.hidden == h));
                these.cloned().map(Row::update).collect()
            }
            _ => Vec::new(),
        };
        let rows = match tab {
            Tab::Offered => updates(&self.offered, Some(false)),
            Tab::Hidden => updates(&self.offered, Some(true)),
            Tab::Installed => updates(&self.installed, None),
            Tab::History => match &self.history {
                Asked::Have(h) => h.entries.iter().cloned().map(Row::past).collect(),
                _ => Vec::new(),
            },
        };
        self.views[tab as usize].lay(rows, &self.results);
    }

    /// The updates selected in the open tab, in the order of its list.
    fn chosen(&self) -> Vec<Update> {
        let view = &self.views[self.tab as usize];
        let chosen = view.table.list.sel.ids_in(&view.ids);
        let rows = chosen.iter().filter_map(|id| view.row(*id));
        rows.filter_map(|r| match &r.what {
            Of::Update(u) => Some((**u).clone()),
            Of::Past(_) => None,
        })
        .collect()
    }

    /// Asks the person about `act` on the chosen updates.
    fn ask_about(&mut self, act: Act) {
        let free = matches!(self.acting, Acting::No);
        if (self.on)(act) && free && !self.is_busy() {
            self.acting = Acting::asking(Plan::new(act, &self.chosen()));
        }
    }

    /// Starts what the person said yes to.
    fn go(&mut self, ctx: &egui::Context, plan: Plan, without_point: bool) {
        // Asked here too, and once more where the act itself is.
        if !(self.on)(plan.act) {
            return;
        }
        // One at a time, one that was left behind too.
        if matches!(self.acting, Acting::Going { .. } | Acting::Left { .. }) {
            return;
        }
        let at = Arc::new(Mutex::new((0, 0)));
        let (change, told, wake) = (self.source.change, at.clone(), ctx.clone());
        let does = plan.clone();
        let started = Job::start(
            self.threads,
            move |stop| {
                let tell = |i: usize, percent: u8| {
                    *told.lock().unwrap_or_else(|e| e.into_inner()) = (i, percent);
                };
                change(&does, without_point, &tell, stop)
            },
            move || wake.request_repaint(),
        );
        match started {
            Some(job) => self.acting = Acting::Going { plan, job, at },
            None => self.last = Some("It couldn't be started. Nothing was changed.".into()),
        }
    }

    fn look_at_act(&mut self) {
        let (Acting::Going { job, .. } | Acting::Left { job, .. }) = &self.acting else {
            return;
        };
        let look = job.look();
        let lost = job.is_lost(self.patience);
        if look == Look::Going && !lost {
            return;
        }
        let (plan, job) = match std::mem::replace(&mut self.acting, Acting::No) {
            Acting::Going { plan, job, .. } => {
                if look == Look::Going {
                    self.last = Some(
                        "Windows is still at it and didn't stop when asked. No other change \
                         starts until it ends."
                            .into(),
                    );
                }
                (plan, job)
            }
            Acting::Left { plan, job } => (plan, job),
            other => {
                self.acting = other;
                return;
            }
        };
        if look == Look::Going {
            self.acting = Acting::Left { plan, job };
            return;
        }
        match look {
            Look::Done(report) => self.ended(&plan, report),
            _ => {
                self.last = Some(
                    "Something went wrong inside Mister Cleaner. The History tab says what \
                     Windows did."
                        .into(),
                );
            }
        }
    }

    /// Takes in how an act ended: a sentence for all, and each update's own result in its row.
    fn ended(&mut self, plan: &Plan, report: Report) {
        match report {
            Report::Refused(why) => self.last = Some(why.into()),
            Report::NoRestorePoint(why) => {
                self.acting = Acting::Asking {
                    plan: plan.clone(),
                    no_point: Some(why),
                    scroll: 0.0,
                };
            }
            Report::Ran(all) => {
                self.last = Some(sum(plan.act, &all));
                for (u, became) in plan.takes.iter().zip(&all) {
                    let words = became.words(plan.act);
                    self.results.insert(u.id.guid.clone(), words);
                }
                self.lay_all();
            }
        }
    }

    /// The line under the title: what the open tab shows, or what goes on.
    fn summary(&self) -> String {
        if let Acting::Going { plan, at, job } = &self.acting {
            let (i, percent) = *at.lock().unwrap_or_else(|e| e.into_inner());
            let stopping = if job.is_stopping() { ", stopping" } else { "" };
            let title = plan.takes.get(i).map_or("", |u| u.title.as_str());
            return format!(
                "{} of {}, {percent} %{stopping}: {title}",
                i + 1,
                plan.takes.len()
            );
        }
        if let Some(last) = &self.last {
            return last.clone();
        }
        let answer = match self.tab {
            Tab::Offered | Tab::Hidden => &self.offered,
            Tab::Installed => &self.installed,
            Tab::History => {
                return match &self.history {
                    Asked::Have(h) => past_text(h),
                    _ => "What Windows Update did on this PC before.".into(),
                };
            }
        };
        match (answer, self.tab) {
            (Asked::Have(a), tab) => {
                let shown = self.views[tab as usize].rows.len();
                answer_text(a, shown, tab)
            }
            (_, Tab::Installed) => "The updates Windows Update knows to be installed.".into(),
            _ => "The updates and drivers Windows itself offers this PC.".into(),
        }
    }

    /// What is said in place of the rows; none when there are rows.
    fn message(&self) -> Option<String> {
        if !self.views[self.tab as usize].rows.is_empty() {
            return None;
        }
        let going = |lasted: Duration, stopping: bool, what: &str| match stopping {
            true => "Stopping…".to_owned(),
            false => format!("{what} {}", lasted_text(lasted)),
        };
        fn of<T>(
            asked: &Asked<T>,
            none: &str,
            not: &str,
            going: impl Fn(&Job<Result<T, Fail>>) -> String,
        ) -> String {
            match asked {
                Asked::Not => not.into(),
                Asked::Going(job) => going(job),
                Asked::Have(_) => none.into(),
                Asked::Failed(why) => fail_text(*why),
                Asked::LetGo => "Windows Update didn't answer, and didn't stop when asked. Mister \
                                 Cleaner let go of the question; you can ask again."
                    .into(),
                Asked::Full => "Windows Update hasn't answered the earlier questions, so no more \
                                are asked. Restart Mister Cleaner to ask again."
                    .into(),
                Asked::Broken => {
                    "Something went wrong inside Mister Cleaner. Its log says what.".into()
                }
            }
        }
        let ask = "Nothing was asked yet. \"Check for updates\" asks the update service over the \
                   internet.";
        let search = "Asking the update service. This can take some minutes.";
        let waits = "This is read once the check that goes on now has ended.";
        let read = "Reading what Windows Update has on this PC.";
        Some(match self.tab {
            Tab::Offered => of(&self.offered, "Windows offers nothing.", ask, |j| {
                going(j.lasted(), j.is_stopping(), search)
            }),
            Tab::Hidden => of(&self.offered, "No update is hidden.", ask, |j| {
                going(j.lasted(), j.is_stopping(), search)
            }),
            Tab::Installed => of(
                &self.installed,
                "Windows Update knows of no installed update.",
                waits,
                |j| going(j.lasted(), j.is_stopping(), read),
            ),
            Tab::History => of(&self.history, "The history is empty.", waits, |j| {
                going(j.lasted(), j.is_stopping(), read)
            }),
        })
    }

    /// What stands above the tabs: how this PC is set up, and what an answer lacks.
    fn notices(&self) -> Vec<String> {
        let mut out = self.standing.notices();
        let answer = match self.tab {
            Tab::Offered | Tab::Hidden => &self.offered,
            Tab::Installed => &self.installed,
            Tab::History => return out,
        };
        if let Asked::Have(a) = answer {
            let managed = a.service.as_ref().is_some_and(|s| s.managed);
            if managed && self.standing.server.is_none() && !self.standing.by_service {
                out.insert(
                    0,
                    "This PC is managed: its updates come from an organisation's own server."
                        .into(),
                );
            }
            if a.restart_waits {
                out.push("Windows waits for a restart to finish earlier updates.".into());
            }
            if let Some(code) = a.partly {
                out.push(format!(
                    "Not everything answered, so updates may be missing. {}",
                    codes::words(code)
                ));
            }
        }
        out
    }
}

/// "12 seconds", "3 min 5 s".
fn lasted_text(d: Duration) -> String {
    let s = d.as_secs();
    match s {
        1 => "1 second".into(),
        0..60 => format!("{s} seconds"),
        _ => format!("{} min {} s", s / 60, s % 60),
    }
}

/// Why there is no answer, and what to do.
fn fail_text(why: Fail) -> String {
    match why {
        Fail::Stopped => "Stopped. Nothing was changed.".into(),
        Fail::NoAgent => {
            "This Windows has no Windows Update Agent, so nothing can be asked.".into()
        }
        Fail::Code(code) => {
            let words = codes::words(code);
            match codes::cause(code) {
                Cause::Offline | Cause::Server | Cause::Busy if !words.contains("again") => {
                    format!("{words} Try again later.")
                }
                Cause::ServiceOff => format!(
                    "{words} Turn it on in Windows' Services (Windows Update) to use this page."
                ),
                _ => words,
            }
        }
    }
}

fn updates_text(n: usize) -> String {
    match n {
        1 => "1 update".into(),
        n => format!("{} updates", count_text(n as u64)),
    }
}

/// "6 updates, up to 5.7 GB. Source: Microsoft Update."
fn answer_text(a: &Answer, shown: usize, tab: Tab) -> String {
    let mut s = updates_text(shown);
    if tab == Tab::Offered {
        let sizes = a
            .updates
            .iter()
            .filter(|u| !u.hidden)
            .filter_map(|u| u.size);
        let total = sizes.fold(0u64, |a, b| a.saturating_add(b));
        if total > 0 {
            s += &format!(", up to {} to download", size_text(total));
        }
    }
    if a.unread > 0 {
        s += &format!(". {} more couldn't be read", count_text(a.unread as u64));
    }
    if let Some(service) = &a.service {
        s += &format!(". Source: {}", service.name);
    }
    s + "."
}

fn past_text(h: &History) -> String {
    let mut s = match h.entries.len() {
        1 => "1 entry".to_owned(),
        n => format!("{} entries", count_text(n as u64)),
    };
    if h.failed() > 0 {
        s += &format!(", {} failed", count_text(h.failed() as u64));
    }
    if h.unread > 0 {
        s += &format!(". {} more couldn't be shown", count_text(h.unread as u64));
    }
    s + "."
}

/// What an act came to: "2 done, 1 failed. Windows has to restart to finish."
fn sum(act: Act, all: &[Became]) -> String {
    let count = |f: fn(&Became) -> bool| all.iter().filter(|b| f(b)).count();
    let parts = [
        (count(|b| matches!(b, Became::Done { .. })), "done"),
        (
            count(|b| matches!(b, Became::DoneWithErrors { .. })),
            "done with errors",
        ),
        (count(|b| matches!(b, Became::Failed(_))), "failed"),
        (count(|b| matches!(b, Became::Stopped)), "stopped"),
        (count(|b| matches!(b, Became::NotTried(_))), "not done"),
    ];
    let said: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{n} {what}"))
        .collect();
    let restart = all.iter().any(|b| {
        matches!(
            b,
            Became::Done { restart: true } | Became::DoneWithErrors { restart: true, .. }
        )
    });
    let after = if restart {
        " Windows has to restart to finish."
    } else {
        ""
    };
    format!("{}: {}.{after}", act.label(), said.join(", "))
}

const UPDATES: [Col; 6] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Update", 260.0)
    },
    Col {
        right: true,
        ..Col::new("Size", 90.0)
    },
    Col::new("Date", 80.0),
    Col::new("Driver Version", 110.0),
    Col::new("Maker", 130.0),
    Col::new("Restart", 80.0),
];

/// The same after an act: what became of each stands beside its name.
const WITH_RESULTS: [Col; 7] = [
    UPDATES[0],
    Col::new("Result", 260.0),
    UPDATES[1],
    UPDATES[2],
    UPDATES[3],
    UPDATES[4],
    UPDATES[5],
];

const PAST: [Col; 5] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Update", 260.0)
    },
    Col::new("Kind", 120.0),
    Col::new("Action", 80.0),
    Col::new("Result", 190.0),
    Col::new("Date", 120.0),
];

/// What a row is.
enum Of {
    Update(Box<Update>),
    Past(Entry),
}

struct Row {
    what: Of,
    icon: Known,
    result: Option<String>,
}

/// The number under which no row's own lies: those are the groups' headings.
const FIRST_ROW: usize = 100;

impl Row {
    fn update(u: Update) -> Row {
        let device = u.driver.as_ref().and_then(|d| d.devices.first());
        let instance = device.map(|d| d.instance.clone());
        Row {
            icon: icon(&u.title, instance.filter(|i| !i.is_empty())),
            what: Of::Update(Box::new(u)),
            result: None,
        }
    }

    fn past(e: Entry) -> Row {
        Row {
            icon: icon(&e.title, None),
            what: Of::Past(e),
            result: None,
        }
    }

    /// What it is known by from one answer to the next.
    fn key(&self, place: usize) -> String {
        match &self.what {
            Of::Update(u) => u.id.guid.clone(),
            Of::Past(_) => format!("past {place}"),
        }
    }

    fn title(&self) -> &str {
        match &self.what {
            Of::Update(u) => &u.title,
            Of::Past(e) => &e.title,
        }
    }

    fn cell(&self, col: usize) -> String {
        match &self.what {
            Of::Update(u) => update_cell(u, col),
            Of::Past(e) => match col {
                0 => e.title.clone(),
                1 => e.class.label().into(),
                2 => e.did.label().into(),
                3 => e.result(),
                _ => day(&e.when),
            },
        }
    }

    fn sort(&self, col: usize) -> SortKey {
        let when = |w: &Option<(i64, String)>| match w {
            Some((unix, _)) => SortKey::Num(*unix as f64),
            None => SortKey::Missing,
        };
        match (&self.what, col) {
            (Of::Update(u), 1) => u.size.map_or(SortKey::Missing, |n| SortKey::Num(n as f64)),
            (Of::Update(u), 2) => when(&u.published),
            (Of::Update(u), 3) => match u.driver_version() {
                // Each part at one length, so 1.9 comes before 1.10.
                Some(v) => {
                    let parts: Vec<String> = v.split('.').map(|p| format!("{p:0>10}")).collect();
                    SortKey::text(&parts.join("."))
                }
                None => SortKey::Missing,
            },
            (Of::Past(e), 4) => when(&e.when),
            _ => match self.cell(col) {
                s if s.is_empty() => SortKey::Missing,
                s => SortKey::text(&s),
            },
        }
    }
}

/// A driver shows its device's own icon; an update the one Windows gives its update packages, from
/// Windows' own tool for them.
fn icon(name: &str, device: Option<String>) -> Known {
    Known {
        name: name.into(),
        kind: Kind::SystemTool,
        exe: device
            .is_none()
            .then(|| r"%SystemRoot%\System32\wusa.exe".into()),
        device,
        ..Known::default()
    }
}

fn day(when: &Option<(i64, String)>) -> String {
    let day = when.as_ref().map(|(_, day)| day.clone());
    day.unwrap_or_else(|| "Not given".into())
}

fn update_cell(u: &Update, col: usize) -> String {
    let not_given = || "Not given".to_owned();
    match col {
        0 => u.title.clone(),
        1 => u.size.map_or_else(not_given, size_text),
        2 => day(&u.published),
        3 | 4 if u.driver.is_none() => String::new(),
        3 => u.driver_version().map_or_else(not_given, str::to_owned),
        4 => {
            let maker = u.driver.as_ref().and_then(|d| d.maker());
            maker.map_or_else(not_given, str::to_owned)
        }
        _ => u.restart.label().into(),
    }
}

/// What else there is to say of an update, under its row.
fn update_note(u: &Update) -> String {
    let mut out = vec![u.class.label().to_owned()];
    if let Some(s) = &u.severity {
        out[0] += &format!(", rated {s} by Microsoft");
    }
    if !u.kbs.is_empty() {
        out.push(u.kb_text());
    }
    if let Some(n) = u.size {
        out.push(format!(
            "Up to {} to download; Windows usually takes less",
            size_text(n)
        ));
    }
    if let Some(d) = &u.driver {
        if let Some(date) = &d.date {
            out.push(format!("The driver's own date: {date}"));
        }
        let adds = d.is_addition();
        let devices: Vec<String> = d
            .devices
            .iter()
            .map(|d| match &d.version {
                Some(v) if !adds => format!("{} (has version {v} now)", d.name),
                _ => d.name.clone(),
            })
            .collect();
        match (devices.is_empty(), &d.model) {
            (false, _) => out.push(format!("For {}", devices.join(", "))),
            (true, Some(model)) => out.push(format!("For {model}, not found on this PC now")),
            (true, None) => {}
        }
    }
    if u.downloaded && !u.installed {
        out.push("Downloaded already".into());
    }
    if u.restart_waits {
        out.push("Waits for a restart".into());
    }
    out.join(". ") + "."
}

/// A tab's list: its rows, their headings, and the table's own state.
#[derive(Default)]
struct View {
    rows: Vec<Row>,
    /// Each row's number, by its key: the same after a new answer, so the selection stays.
    numbers: HashMap<String, usize>,
    /// Headings and rows as the table takes them, and each number's row.
    ids: Vec<usize>,
    levels: Vec<u8>,
    places: HashMap<usize, usize>,
    /// How many each group has, and their downloads together.
    groups: HashMap<Group, (usize, u64)>,
    /// The Result column shows.
    results: bool,
    table: table::State,
}

impl View {
    fn lay(&mut self, mut rows: Vec<Row>, results: &HashMap<String, String>) {
        let group = |r: &Row| match &r.what {
            Of::Update(u) => Some(u.group()),
            Of::Past(_) => None,
        };
        // By group, then by name; the history stays as Windows gives it.
        rows.sort_by_cached_key(|r| match group(r) {
            Some(g) => (Some(g), r.title().to_lowercase()),
            None => (None, String::new()),
        });
        (self.ids, self.levels) = (Vec::new(), Vec::new());
        self.places.clear();
        self.groups.clear();
        self.results = false;
        let mut last = None;
        for (place, row) in rows.iter_mut().enumerate() {
            let key = row.key(place);
            let next = FIRST_ROW + self.numbers.len();
            row.result = results.get(&key).cloned();
            self.results |= row.result.is_some();
            let id = *self.numbers.entry(key).or_insert(next);
            if let Of::Update(u) = &row.what {
                let g = u.group();
                if last != Some(g) {
                    last = Some(g);
                    self.ids.push(g as usize);
                    self.levels.push(0);
                }
                let of = self.groups.entry(g).or_default();
                *of = (of.0 + 1, of.1.saturating_add(u.size.unwrap_or(0)));
                self.levels.push(1);
            }
            self.ids.push(id);
            self.places.insert(id, place);
        }
        self.rows = rows;
        self.table.changed();
    }

    fn row(&self, id: usize) -> Option<&Row> {
        self.rows.get(*self.places.get(&id)?)
    }

    fn cols(&self, tab: Tab) -> &'static [Col] {
        match (tab, self.results) {
            (Tab::History, _) => &PAST,
            (_, true) => &WITH_RESULTS,
            (_, false) => &UPDATES,
        }
    }

    /// The row's own column for the table's `col`; none for the result.
    fn own(&self, col: usize) -> Option<usize> {
        match (self.results, col) {
            (true, 1) => None,
            (true, 2..) => Some(col - 1),
            _ => Some(col),
        }
    }

    /// "Drivers: 2 updates, 92 MB".
    fn heading(&self, id: usize) -> String {
        let Some(g) = Group::ALL.into_iter().find(|g| *g as usize == id) else {
            return String::new();
        };
        let (n, bytes) = self.groups.get(&g).copied().unwrap_or_default();
        let size = match bytes {
            0 => String::new(),
            n => format!(", {}", size_text(n)),
        };
        format!("{}: {}{size}", g.label(), updates_text(n))
    }
}

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        match (self.row(id), self.own(col)) {
            (None, _) => self.heading(id),
            (Some(row), None) => row.result.clone().unwrap_or_default(),
            (Some(row), Some(col)) => row.cell(col),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.row(id), self.own(col)) {
            (None, _) => SortKey::Missing,
            (Some(row), None) => match &row.result {
                Some(s) => SortKey::text(s),
                None => SortKey::Missing,
            },
            (Some(row), Some(col)) => row.sort(col),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(row) = self.row(id) else {
            return self.heading(id);
        };
        let titles: &[Col] = match row.what {
            Of::Update(_) => &UPDATES,
            Of::Past(_) => &PAST,
        };
        let mut s = row.title().to_owned();
        if let Some(result) = &row.result {
            s += &format!(", result: {result}");
        }
        for (col, of) in titles.iter().enumerate().skip(1) {
            let cell = row.cell(col);
            if !cell.is_empty() {
                s += &format!(", {}: {cell}", of.title.to_lowercase());
            }
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|r| &r.icon)
    }

    fn note(&self, id: usize) -> Option<String> {
        match &self.row(id)?.what {
            Of::Update(u) => Some(update_note(u)),
            Of::Past(e) => e.why(),
        }
    }
}

/// Why the acts' buttons are off.
const OFF: &str = "This page only shows updates for now. Installing, hiding and removing them come \
                   once they were tried on every Windows it runs on.";

const LINE: f32 = 16.0;
const TAB: (f32, f32) = (110.0, 30.0);

/// Draws the page in `r`, right of the sub-page list.
pub fn winupdate(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let t = theme::get();
    heading(ui, r, "Windows Update", "");
    let (left, right) = (r.min.x + 16.0, r.max.x - 16.0);
    let width = right - left;
    let mut y = r.min.y + 38.0;
    // The summary on one line; the notices whole.
    let (summary, _) = table::fit(ui, &st.summary(), width);
    line(ui, "summary", pos2(left, y), &summary, t.text_dim);
    y += LINE + 6.0;
    for (i, notice) in st.notices().iter().enumerate() {
        for (n, part) in wrap(ui, notice, width).iter().enumerate() {
            line(ui, &format!("notice {i} {n}"), pos2(left, y), part, t.text);
            y += LINE;
        }
        y += 3.0;
    }
    y += 5.0;

    let bar = bottom_bar(ui, r);
    let foot = if st.tab.acts().is_empty() || st.tab.acts().iter().all(|a| (st.on)(*a)) {
        Vec::new()
    } else {
        wrap(ui, OFF, width)
    };
    let foot_y = bar.min.y - LINE * foot.len() as f32;
    for (i, part) in foot.iter().enumerate() {
        let at = pos2(left, foot_y + LINE * i as f32);
        line(ui, &format!("off {i}"), at, part, t.text_dim);
    }

    let frame = Rect::from_min_max(pos2(left, y), pos2(right, foot_y - 6.0));
    px_rect(ui, frame, t.panel_border);
    px_rect(ui, frame.shrink(1.0), t.content_bg);
    let picked = tabs(ui, frame, &mut st.tab);
    let area = Rect::from_min_max(
        frame.min + vec2(1.0, TAB.1 + 2.0),
        frame.max - vec2(1.0, 1.0),
    );
    list(ui, area, st, picked);
    buttons(ui, bar, left, right, st);
    question(ui, st);
}

/// The open tab's list, or what is said in its place.
fn list(ui: &mut Ui, area: Rect, st: &mut State, picked: bool) {
    let message = st.message();
    let tab = st.tab;
    let view = &mut st.views[tab as usize];
    // A sentence too long for the table's one line is drawn here, in lines.
    let whole = message.as_deref().unwrap_or_default();
    let lines = wrap(ui, whole, area.width() - 32.0);
    let one = lines.len() == 1;
    let ids = std::mem::take(&mut view.ids);
    let levels = std::mem::take(&mut view.levels);
    let table = Table {
        id: Id::unique(("tools-winupdate", tab.label())),
        label: tab.label(),
        area,
        head_h: 28.0,
        row_h: 20.0,
        cols: view.cols(tab),
        ids: &ids,
        levels: &levels,
        message: one.then_some(whole),
        menu: &[Command::Copy],
        take_keys: picked,
        dev: "winupdate",
    };
    // The table borrows the rows while it has its own state.
    let mut own = std::mem::take(&mut view.table);
    table::show(ui, &table, view, &mut own);
    (view.table, view.ids, view.levels) = (own, ids, levels);
    if !one {
        let ink = theme::get().panel_dim;
        for (i, part) in lines.iter().enumerate() {
            let at = area.min + vec2(12.0, 36.0 + LINE * i as f32);
            line(ui, &format!("message {i}"), at, part, ink);
        }
    }
}

/// The bottom bar: the question to Windows Update at the left, the acts at the right.
fn buttons(ui: &mut Ui, bar: Rect, left: f32, right: f32, st: &mut State) {
    let button =
        |x: f32, width: f32| Rect::from_min_size(pos2(x, bar.min.y + 6.0), vec2(width, 30.0));
    let busy = st.is_busy();
    if busy {
        let on = !st.is_stopping();
        if w::button(ui, button(left, 150.0), "Stop", false, on).clicked() {
            st.stop();
        }
    } else {
        let label = match st.tab {
            Tab::Offered | Tab::Hidden => "Check for updates",
            Tab::Installed | Tab::History => "Read again",
        };
        if w::button(ui, button(left, 150.0), label, true, true).clicked() {
            st.ask(ui.ctx());
        }
    }

    let chosen = st.chosen();
    if st.tab != Tab::History {
        let page = match &chosen[..] {
            [one] => one.support_page().map(str::to_owned),
            _ => None,
        };
        let at = button(left + 158.0, 150.0);
        let there = page.is_some();
        if w::button(ui, at, "Microsoft's page", false, there).clicked()
            && let Some(page) = page
        {
            open(page);
        }
    }

    let mut x = right;
    for act in st.tab.acts().iter().rev() {
        x -= 120.0;
        let free = matches!(st.acting, Acting::No);
        let on = (st.on)(*act) && free && !busy && !chosen.is_empty();
        if w::button(ui, button(x, 120.0), act.label(), false, on).clicked() {
            st.ask_about(*act);
        }
        x -= 8.0;
    }
}

/// Opens Microsoft's page about an update as the desktop's own user, beside the window.
fn open(page: String) {
    #[cfg(windows)]
    {
        let started = std::thread::Builder::new()
            .name("mcl-winupdate-page".into())
            .spawn(move || {
                if let Err(e) = crate::win32::open_as_desktop(page.as_ref()) {
                    tracing::warn!("Windows Update: a page wasn't opened ({e})");
                }
            });
        if let Err(e) = started {
            tracing::warn!("Windows Update: no thread to open a page: {e}");
        }
    }
    #[cfg(not(windows))]
    drop(page);
}

/// The question before an act, while it is open.
fn question(ui: &Ui, st: &mut State) {
    let Acting::Asking {
        plan,
        no_point,
        scroll,
    } = &mut st.acting
    else {
        return;
    };
    let (title, button, said) = match no_point {
        None => (plan.title(), plan.button(), plan.question(&size_text)),
        Some(why) => (
            "Go on without a restore point?".to_owned(),
            "Go on without it".to_owned(),
            vec![
                format!("Windows made no restore point: {why}."),
                "Nothing was changed yet. Without a restore point the way back is Windows' own: \
                 removing an update, or rolling a driver back. That doesn't work for every update."
                    .to_owned(),
            ],
        ),
    };
    let all = said.join("\n");
    let asked = Dialog {
        id: Id::unique("winupdate-question"),
        title: &title,
        description: &all,
        button: &button,
        on: !plan.is_empty(),
    };
    let pressed = dialog::show(ui, &asked, scroll, &mut Plain(&said));
    let Some(pressed) = pressed else { return };
    let (plan, without) = (plan.clone(), no_point.is_some());
    st.acting = Acting::No;
    match pressed {
        Pressed::Do => st.go(ui.ctx(), plan, without),
        Pressed::Cancel if without => {
            st.last = Some("Cancelled. Nothing was changed.".into());
        }
        Pressed::Cancel => {}
    }
}

/// A line of text on the page, for screen readers too.
fn line(ui: &Ui, id: &str, at: Pos2, words: &str, ink: Color32) {
    let r = text::draw(ui, at, words, UI, ink, theme::get().content_bg);
    ui.interact(r, Id::unique(("winupdate-line", id)), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, words));
}

/// The tabs over the list; true when one was picked.
fn tabs(ui: &mut Ui, frame: Rect, tab: &mut Tab) -> bool {
    let t = theme::get();
    let before = *tab;
    let rect = |i: usize| {
        let x = frame.left() + 1.0 + TAB.0 * i as f32;
        Rect::from_min_size(pos2(x, frame.top() + 1.0), vec2(TAB.0, TAB.1))
    };
    let mut rings = [false; 4];
    for (i, of) in Tab::ALL.into_iter().enumerate() {
        let resp = ui.interact(rect(i), Id::unique(("winupdate-tab", i)), Sense::click());
        if resp.clicked() {
            *tab = of;
        }
        let on = *tab == of;
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, on, of.label()));
        rings[i] = resp.has_focus();
    }
    for (i, of) in Tab::ALL.into_iter().enumerate() {
        let r = rect(i);
        let on = *tab == of;
        let bg = if on { t.content_bg } else { t.tab_off };
        px_rect(ui, r, bg);
        if on {
            px(ui, r.left(), r.top(), r.width(), 2.0, t.tab_line);
        } else {
            px(ui, r.right() - 1.0, r.top(), 1.0, r.height(), t.content_bg);
        }
        text::draw_centered(
            ui,
            r.center().x,
            r.top() + 8.0,
            of.label(),
            UI,
            t.tab_text,
            bg,
        );
        if rings[i] {
            crate::list::focus_mark(ui, r.shrink(3.0), t.tab_text);
        }
    }
    // Right of the tabs, and the line under them all.
    let end = rect(Tab::ALL.len() - 1).right();
    let rest = frame.right() - 1.0 - end;
    px(ui, end, frame.top() + 1.0, rest, TAB.1, t.tab_off);
    let under = frame.top() + 1.0 + TAB.1;
    px(ui, frame.left(), under, frame.width(), 1.0, t.panel_border);
    *tab != before
}

#[cfg(test)]
mod tests;
