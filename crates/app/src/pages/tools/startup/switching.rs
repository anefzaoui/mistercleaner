//! Startup's Enable, Disable and Undo (#22): from the selected rows to what would change, the
//! question, the change and what came of it. The engine works in a session of its own thread
//! ([`crate::own_changes`]), opened for one order and dropped after it; this never waits for it.
//!
//! Only the account's own entries are switched here. The whole computer's need an administrator's
//! rights, which this process neither has nor takes.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui::Context;
use mcl_changes::{
    Action, BatchKind, BatchReport, BatchView, Change, Exclusions, Found, Outcome, Preview, Status,
    StepView, UndoError,
};

use crate::own_changes::{
    self, Act, After, Agreed, Closed, Failure, News, PARTLY, Refused, Session, Undid, Watch,
};
use crate::tools::plain::plain;
use crate::tools::startup::Entry;
use crate::tools::startup::switch::{Cant, Now, Whose, said_about, switch, wants};

/// How long until a session is asked for again while another page has one.
const AGAIN: Duration = Duration::from_millis(500);

const COMPUTERS: &str = "This entry starts for everyone on this computer. Switching it needs an administrator's rights, which comes in a later version.";
pub const NOTHING_SELECTED: &str = "Select an entry to switch it on or off.";
const BUSY: &str = "Another page of Mister Cleaner is at work. This goes on by itself after it.";
const CUT: &str = "Mister Cleaner was stopped in the middle of the last switch.";
const NO_SWITCH: &str = "There is no switch to undo.";
const OPEN: &str = "It isn't known yet whether the last switch, or its undo, will hold: Windows couldn't put it on the disk, so a restart may take it back. Look at the list. Undo puts the old record back.";
/// The same after [`was_cut`]'s words, which have said the rest: both have to fit beside the list.
const CUT_OPEN: &str = "Windows couldn't put it on the disk, so a restart may take it back.";
const NOTHING_LEFT: &str = "There is nothing left to undo of the last switch. Look at the list.";
const KEPT: &str = "Only Windows' record of whether an entry is on is written, as Task Manager does. The entry itself isn't touched. Undo puts the old record back.";
const STAY: &str = "These stay as they are:";
const CHANGED: &str =
    "it changed since the list was read, so it isn't switched. The list is read again.";
const UNREAD_BACK: &str = "what it starts can't be read whole now, so it isn't undone and stays switched as it is. Undo works again once it can be read; until then, Task Manager can switch it.";
const UNREAD_NOW: &str = "what it starts couldn't be read whole right before the switch, so nobody could tell if it changed.";
const STALE: &str = "Nothing was changed: what is selected became something else while the question was open. The list is read again.";

/// Gives a page its session; a test gives one over a made-up Windows.
type Open = Box<dyn Fn(&Context) -> Result<Session, Refused>>;

/// What is asked of the engine.
enum Want {
    /// What can be undone.
    Look,
    Switch(Switch),
    Undo(u64),
}

/// One entry to switch.
struct One {
    entry: Entry,
    change: Change,
    /// What it was as the question was made.
    now: Now,
}

/// The entries to switch, and what is said of those that can't be.
struct Switch {
    on: bool,
    all: Vec<One>,
    /// Selected entries that stay as they are, and why.
    not: Vec<String>,
}

impl Switch {
    /// As the journal names it.
    fn title(&self) -> String {
        let what = if self.on { "switch on" } else { "switch off" };
        match self.all.as_slice() {
            [one] => format!("{TITLE}{what} {}", one.entry.name),
            all => format!("{TITLE}{what} {} entries", all.len()),
        }
    }

    fn changes(&self) -> Vec<Change> {
        self.all.iter().map(|o| o.change.clone()).collect()
    }
}

const TITLE: &str = "Startup: ";

/// What a yes starts.
enum Yes {
    Switch {
        on: bool,
        preview: Box<Preview>,
    },
    Undo {
        batch: u64,
    },
    /// In a picture: nothing.
    Nothing,
}

/// The question, while it is shown.
pub struct Asking {
    title: &'static str,
    button: &'static str,
    yes: Yes,
    /// The entries' names by the numbers of their changes, and what each was.
    names: Names,
    agreed: Agreed,
    /// What the box says, a paragraph each.
    pub lines: Vec<String>,
    pub scroll: f32,
}

impl Asking {
    pub fn title(&self) -> &'static str {
        self.title
    }

    pub fn button(&self) -> &'static str {
        self.button
    }
}

/// The question's title and its button.
fn asks(on: bool) -> (&'static str, &'static str) {
    if on {
        ("Start these with Windows?", "Switch on")
    } else {
        ("Stop these from starting with Windows?", "Switch off")
    }
}

type Names = Vec<(u32, String)>;

fn name(names: &Names, n: u32) -> &str {
    let found = names.iter().find(|(of, _)| *of == n);
    found.map_or("", |(_, name)| name)
}

enum Step {
    Idle,
    /// Another page has the session: asked for again then.
    Waiting(Want, Instant),
    Opening(Want),
    /// What the entries are now is looked up.
    Looking(Switch),
    /// What the changes that are to be undone are about now.
    LookingBack(u64, Vec<(u32, Change)>),
    Previewing(Switch),
    Asking(Box<Asking>),
    Running(bool, Names),
    Undoing(u64, Names),
}

/// The switching's state across frames.
pub struct Switching {
    open: Open,
    watch: Watch,
    /// Why nothing can be switched by this Mister Cleaner.
    closed: Option<&'static str>,
    session: Option<Session>,
    step: Step,
    /// The last switch that stands: its batch, and what it did.
    undo: Option<(u64, String)>,
    /// Switches that something else has changed since: they stay, and the ones before can be undone.
    passed: Vec<u64>,
    /// Why it isn't known what can be undone.
    unclear: Option<String>,
    /// What came of the last order.
    said: Option<String>,
    /// What came of an earlier switch that was open until this order: said after the order's own words,
    /// as no later opening tells it again.
    settled: Option<String>,
    /// The list is older than what was seen since.
    old: bool,
    /// An order failed under way: what stands is looked up again.
    unsure: bool,
}

impl Default for Switching {
    fn default() -> Switching {
        // Pictures show the page as it will be. No test opens this PC's journal ([`open`]).
        let looks = cfg!(test) || crate::tools::demo::asked_for().is_some();
        Switching {
            closed: own_changes::closed(Act::SwitchStartup)
                .filter(|_| !looks)
                .map(shut),
            ..Switching::with(Box::new(open), Arc::new(this_pcs))
        }
    }
}

/// What a change is about on this PC.
#[cfg(windows)]
fn this_pcs(change: &Change) -> Now {
    crate::tools::startup::switch::look(&crate::win32::programs::ThisPc, change)
}

/// Only Windows has these entries.
#[cfg(not(windows))]
fn this_pcs(_: &Change) -> Now {
    Now::Unread
}

#[cfg(all(windows, not(test)))]
fn open(ctx: &Context) -> Result<Session, Refused> {
    // What is made up is only looked at.
    if crate::tools::demo::asked_for().is_some() {
        return Err(Refused::NoThread);
    }
    let ctx = ctx.clone();
    own_changes::open(Act::SwitchStartup, move || ctx.request_repaint())
}

/// Only Windows has these records, and no test opens this PC's own journal.
#[cfg(not(all(windows, not(test))))]
fn open(_: &Context) -> Result<Session, Refused> {
    Err(Refused::NoThread)
}

/// What the selected entries give for one of the two buttons.
fn wanted(selected: &[&Entry], on: bool, windows: Option<(u32, u32)>, now: SystemTime) -> Switch {
    let mut out = Switch {
        on,
        all: Vec::new(),
        not: Vec::new(),
    };
    for e in selected {
        // An unknown Windows may be 7, which such a record means nothing to.
        let change = windows.ok_or(Cant::Version);
        match change.and_then(|v| switch(e, on, now, v)) {
            Ok((Whose::Account, change)) => out.all.push(One {
                entry: (*e).clone(),
                change,
                now: Now::Unread,
            }),
            Ok((Whose::Computer, _)) => out.not.push(format!("{}: {COMPUTERS}", e.name)),
            Err(why) => out.not.push(format!("{}: {}", e.name, why.why())),
        }
    }
    out
}

impl Switching {
    pub fn with(open: Open, watch: Watch) -> Switching {
        Switching {
            open,
            watch,
            closed: None,
            session: None,
            step: Step::Idle,
            undo: None,
            passed: Vec::new(),
            unclear: None,
            said: None,
            settled: None,
            old: false,
            unsure: false,
        }
    }

    /// Nothing is asked of the engine, so the buttons can be used. The last session may still be ending:
    /// an order of that moment waits for it.
    pub fn idle(&self) -> bool {
        matches!(self.step, Step::Idle)
    }

    /// Why the button that switches `selected` on or off can't be pressed; none when it can.
    pub fn off(
        &self,
        selected: &[&Entry],
        on: bool,
        windows: Option<(u32, u32)>,
    ) -> Option<String> {
        if let Some(why) = self.closed {
            return Some(why.into());
        }
        if !self.idle() {
            return Some("Mister Cleaner is at work.".into());
        }
        if selected.is_empty() {
            return Some(NOTHING_SELECTED.into());
        }
        let wanted = wanted(selected, on, windows, SystemTime::UNIX_EPOCH);
        if !wanted.all.is_empty() {
            return None;
        }
        // One entry's reason needs no name: it is the selected one.
        match (selected, wanted.not.first()) {
            ([e], Some(why)) => why.strip_prefix(&format!("{}: ", e.name)).map(Into::into),
            _ => Some("None of the selected entries can be switched that way.".into()),
        }
    }

    /// What can be undone, in words.
    pub fn undoable(&self) -> Option<&str> {
        self.undo.as_ref().map(|(_, what)| what.as_str())
    }

    /// Why it isn't known what can be undone, while that is so.
    pub fn unclear(&self) -> Option<&str> {
        let open = self.closed.is_none() && self.undo.is_none();
        self.unclear.as_deref().filter(|_| open)
    }

    /// Why Undo can't be pressed; none when it can.
    pub fn no_undo(&self) -> Option<&str> {
        match (self.closed, &self.undo) {
            (Some(why), _) => Some(why),
            _ if !self.idle() => Some("Mister Cleaner is at work."),
            (None, None) => Some(self.unclear().unwrap_or(NO_SWITCH)),
            (None, Some(_)) => None,
        }
    }

    /// What there is to say: what came of the last order, or what is waited for.
    pub fn said(&self) -> Option<&str> {
        match &self.step {
            // Not asked by the person: what was said before still holds.
            Step::Waiting(Want::Look, _) => self.said.as_deref(),
            Step::Waiting(..) => Some(BUSY),
            Step::Running(true, _) => Some("Switching on…"),
            Step::Running(false, _) => Some("Switching off…"),
            Step::Undoing(..) => Some("Undoing…"),
            _ => self.said.as_deref(),
        }
    }

    #[cfg(test)]
    pub fn shows_a_question(&self) -> bool {
        matches!(self.step, Step::Asking(_))
    }

    pub fn asking(&mut self) -> Option<&mut Asking> {
        match &mut self.step {
            Step::Asking(a) => Some(a),
            _ => None,
        }
    }

    /// For a picture: the question about `name`, or what is said after its switch.
    pub fn made_up(&mut self, e: &Entry, asking: bool) {
        let name = &e.name;
        if asking {
            let (title, button) = asks(false);
            let about = said_about(e.place, &e.command);
            self.step = Step::Asking(Box::new(Asking {
                title,
                button,
                yes: Yes::Nothing,
                names: Vec::new(),
                agreed: Vec::new(),
                lines: vec![format!("{name}: switched off. {about}"), KEPT.into()],
                scroll: 0.0,
            }));
        } else {
            self.undo = Some((0, format!("switch off {name}")));
            self.said = Some(format!("{name} is switched off."));
        }
    }

    /// For a picture: what is said when Windows couldn't put the switch of `e` on the disk.
    pub fn made_up_open(&mut self, e: &Entry) {
        self.undo = Some((0, format!("switch off {}", e.name)));
        self.said = Some(may_be(&e.name, "off", false));
    }

    /// Looks up what can be undone, once the page opens.
    pub fn look(&mut self, ctx: &Context) {
        if self.idle() && self.closed.is_none() {
            self.start(ctx, Want::Look);
        }
    }

    /// The page's list is read again: so is what can be undone, if it couldn't be told before.
    pub fn look_again(&mut self, ctx: &Context) {
        if self.unclear().is_some() {
            self.look(ctx);
        }
    }

    /// For a picture: the page as a Mister Cleaner that may not switch shows it.
    pub fn close(&mut self) {
        self.closed = Some(shut(Closed::NotYet));
    }

    /// Enable or Disable: what the entries are now comes next, then the preview and the question.
    pub fn press(
        &mut self,
        ctx: &Context,
        selected: &[&Entry],
        on: bool,
        windows: Option<(u32, u32)>,
    ) {
        let wanted = wanted(selected, on, windows, SystemTime::now());
        if self.idle() && self.closed.is_none() && !wanted.all.is_empty() {
            self.said = None;
            self.start(ctx, Want::Switch(wanted));
        }
    }

    /// Undo: it asks too, as the entry may be another one by now.
    pub fn press_undo(&mut self, ctx: &Context) {
        if let (true, None, Some((batch, _))) = (self.idle(), self.closed, &self.undo) {
            let batch = *batch;
            self.said = None;
            self.start(ctx, Want::Undo(batch));
        }
    }

    /// The answer to the question.
    pub fn answer(&mut self, yes: bool) {
        let Step::Asking(asking) = std::mem::replace(&mut self.step, Step::Idle) else {
            return;
        };
        let Asking {
            yes: what,
            names,
            agreed,
            ..
        } = *asking;
        let Some(session) = self.session.as_mut().filter(|_| yes) else {
            return self.end(None);
        };
        let (sent, next) = match what {
            Yes::Switch { on, preview } => (
                session.run(*preview, agreed, &self.watch),
                Step::Running(on, names),
            ),
            Yes::Undo { batch } => (
                session.undo(batch, agreed, &self.watch),
                Step::Undoing(batch, names),
            ),
            Yes::Nothing => return self.end(None),
        };
        self.sent(sent, next);
    }

    /// An order was given: `next` is waited for, or it is said why not.
    fn sent(&mut self, sent: Result<(), Refused>, next: Step) {
        match sent {
            Ok(()) => self.step = next,
            Err(r) => self.end(Some(refused(r))),
        }
    }

    fn start(&mut self, ctx: &Context, want: Want) {
        match (self.open)(ctx) {
            Ok(session) => {
                self.session = Some(session);
                self.step = Step::Opening(want);
            }
            Err(Refused::Busy) => {
                self.step = Step::Waiting(want, Instant::now() + AGAIN);
                ctx.request_repaint_after(AGAIN);
            }
            // What can be undone isn't asked by the person: only Undo says why.
            Err(r) if matches!(want, Want::Look) => {
                self.unclear = Some(not_looked_up(&r.into()));
                self.looked_up();
            }
            Err(r) => self.end(Some(refused(r))),
        }
    }

    /// What can be undone is known, or can't be: what was said before stays.
    fn looked_up(&mut self) {
        let said = self.said.take();
        self.end(said);
    }

    /// The order is done with, and the session with it.
    fn end(&mut self, said: Option<String>) {
        self.session = None;
        self.step = Step::Idle;
        let all: Vec<String> = said.into_iter().chain(self.settled.take()).collect();
        self.said = (!all.is_empty()).then(|| all.join(" "));
    }

    /// Takes in what the session told. True when something may have changed: the list is to be
    /// read again.
    pub fn update(&mut self, ctx: &Context) -> bool {
        if let Step::Waiting(_, again) = &self.step {
            let left = again.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                ctx.request_repaint_after(left);
                return false;
            }
            if let Step::Waiting(want, _) = std::mem::replace(&mut self.step, Step::Idle) {
                self.start(ctx, want);
            }
        }
        while let Some(news) = self.session.as_mut().and_then(Session::look) {
            self.news(news);
        }
        if self.idle() && std::mem::take(&mut self.unsure) {
            self.start(ctx, Want::Look);
        }
        std::mem::take(&mut self.old)
    }

    fn news(&mut self, news: News) {
        let step = std::mem::replace(&mut self.step, Step::Idle);
        let at_work = matches!(step, Step::Running(..) | Step::Undoing(..));
        self.old |= at_work;
        self.unsure |= at_work && matches!(news, News::Failed(_) | News::Ended);
        match (news, step) {
            (News::Opened(recovery, batches), Step::Opening(want)) => {
                self.undo = last(&batches, &self.passed);
                self.unclear = None;
                let cut = |b: &&BatchView| {
                    recovery.interrupted.contains(&b.id) && b.title.starts_with(TITLE)
                };
                let undo = self.undo.as_ref().map(|(id, _)| *id);
                let cut = batches.iter().rev().find(cut);
                let looks = matches!(want, Want::Look);
                // The switch that was cut is told by its own words, and the one to undo by its undo.
                let mut told = recovery.interrupted.clone();
                told.extend(match want {
                    Want::Undo(id) => Some(id),
                    _ => None,
                });
                let settled = settled(&recovery.found, &batches, &told);
                self.old |= settled.is_some();
                let stands =
                    still_open(cut.map(|b| b.id), undo, &open_ones(&batches, &self.passed));
                let cut = cut.map(|b| was_cut(b, undo));
                if !looks {
                    self.settled = settled.clone();
                }
                self.order(want, &batches);
                // What was said before of a switch that is settled now holds no more.
                if looks && (cut.is_some() || settled.is_some() || self.said.is_none()) {
                    let all: Vec<String> = cut.into_iter().chain(settled).chain(stands).collect();
                    self.said = (!all.is_empty()).then(|| all.join(" "));
                }
            }
            (News::Looked(now), Step::Looking(wanted)) => self.looked(now, wanted),
            (News::Looked(now), Step::LookingBack(batch, steps)) => {
                self.ask_back(batch, steps, now);
            }
            (News::Previewed(preview), Step::Previewing(wanted)) => self.ask(preview, wanted),
            (News::Stale(changed), Step::Running(_, names)) => {
                self.end(Some(stale(&changed, &names)));
            }
            (News::Ran(report, after, batches), Step::Running(on, names)) => {
                self.undo = last(&batches, &self.passed);
                let made = batches.iter().find(|b| Some(b.id) == report.batch);
                let partly: Vec<u32> = made
                    .into_iter()
                    .flat_map(|b| b.steps.values())
                    .filter(|s| s.status == PARTLY)
                    .map(|s| s.seq)
                    .collect();
                self.end(Some(ran(&report, &after, &partly, on, &names)));
            }
            (News::Undone(all, batches), Step::Undoing(id, names)) => {
                if batches.iter().any(|b| b.id == id && stays(b, &all)) {
                    self.passed.push(id);
                }
                self.undo = last(&batches, &self.passed);
                let steps = batches.iter().filter(|b| b.id == id);
                let steps = steps.flat_map(|b| b.steps.values());
                let open: Vec<u32> = steps.filter(|s| unsettled(s)).map(|s| s.seq).collect();
                self.end(Some(undone(&all, &open, &names)));
            }
            (News::Failed(f), Step::Opening(want)) => {
                self.unclear = Some(not_looked_up(&f));
                match want {
                    Want::Look => self.looked_up(),
                    _ => self.end(Some(failed(f))),
                }
            }
            (News::Failed(f), _) => self.end(Some(failed(f))),
            (News::Ended, Step::Idle) => self.session = None,
            (News::Ended, _) => self.end(Some("Mister Cleaner couldn't finish this.".into())),
            // Nothing else is ordered at that time.
            (_, step) => self.step = step,
        }
    }

    /// The session is open: what it was opened for.
    fn order(&mut self, want: Want, batches: &[BatchView]) {
        let Some(session) = &self.session else {
            return;
        };
        let (changes, next) = match want {
            Want::Look => return self.looked_up(),
            Want::Switch(w) => (w.changes(), Step::Looking(w)),
            Want::Undo(id) => {
                let batch = batches.iter().find(|b| b.id == id);
                let steps = batch.map(own_changes::standing).unwrap_or_default();
                // Its last undo reached the disk only now, as the engine opened.
                if steps.is_empty() {
                    self.old = true;
                    return self.end(Some(NOTHING_LEFT.into()));
                }
                let changes = steps.iter().map(|(_, c)| c.clone()).collect();
                (changes, Step::LookingBack(id, steps))
            }
        };
        let sent = session.look_at(changes, &self.watch);
        self.sent(sent, next);
    }

    /// What the entries are now: the ones that are still as the list has them are previewed.
    fn looked(&mut self, now: Vec<Now>, mut wanted: Switch) {
        let mut all = Vec::new();
        for (one, now) in wanted.all.into_iter().zip(now) {
            let name = &one.entry.name;
            if now == Now::Unread {
                wanted.not.push(format!("{name}: {}", Cant::Unread.why()));
            } else if !now.is(&one.entry) {
                wanted.not.push(format!("{name}: {CHANGED}"));
                self.old = true;
            } else if now.on() == Some(wanted.on) {
                // Something else switched it since the list was read.
                wanted.not.push(format!("{name}: {}", Cant::Already.why()));
                self.old = true;
            } else {
                all.push(One { now, ..one });
            }
        }
        wanted.all = all;
        if wanted.all.is_empty() {
            return self.end(Some(wanted.not.join(" ")));
        }
        let Some(session) = &self.session else {
            return;
        };
        let (title, changes) = (wanted.title(), wanted.changes());
        let sent = session.preview(&title, BatchKind::Tweak, changes, Exclusions::default());
        self.sent(sent, Step::Previewing(wanted));
    }

    fn ask(&mut self, preview: Box<Preview>, wanted: Switch) {
        let to = if wanted.on { "on" } else { "off" };
        let mut lines = Vec::new();
        let mut left = Vec::new();
        let (mut names, mut agreed) = (Names::new(), Agreed::new());
        for (n, (item, one)) in (1..).zip(preview.items().iter().zip(wanted.all)) {
            let name = one.entry.name;
            let about = match &one.now {
                Now::There(seen) => seen.about.as_str(),
                _ => "",
            };
            match &item.action {
                Action::Apply => lines.push(format!("{name}: switched {to}. {about}")),
                Action::AlreadyDone => left.push(format!("{name}: already so.")),
                Action::Missing => left.push(format!("{name}: no longer there.")),
                Action::Refused(why) => left.push(format!("{name}: not switched, {why}.")),
                Action::Unreadable(why) => {
                    left.push(format!("{name}: not switched, it can't be read ({why})."))
                }
            }
            names.push((n, name));
            agreed.push((n, one.now));
        }
        left.extend(wanted.not);
        let on = wanted.on;
        let yes = Yes::Switch { on, preview };
        self.question(asks(on), yes, names, agreed, lines, left, KEPT);
    }

    /// The question before an undo: the entries as they are now, not as they were then.
    fn ask_back(&mut self, batch: u64, steps: Vec<(u32, Change)>, now: Vec<Now>) {
        let mut lines = Vec::new();
        let mut left = Vec::new();
        let (mut names, mut agreed) = (Names::new(), Agreed::new());
        for ((n, change), now) in steps.into_iter().zip(now) {
            let back = if wants(&change) == Some(false) {
                "on"
            } else {
                "off"
            };
            let written = match &change {
                Change::SetValue { name, .. } => plain(name),
                _ => String::new(),
            };
            let name = match &now {
                Now::There(seen) => {
                    lines.push(format!(
                        "{}: switched {back} again. {}",
                        seen.name, seen.about
                    ));
                    seen.name.clone()
                }
                Now::Gone => {
                    lines.push(format!(
                        "{written}: this entry is gone. Only Windows' record under its name goes back to what it was."
                    ));
                    written
                }
                Now::Unread => {
                    left.push(format!("{written}: {UNREAD_BACK}"));
                    continue;
                }
            };
            names.push((n, name));
            agreed.push((n, now));
        }
        let asks = ("Undo the last switch?", "Undo");
        let kept =
            "Look at what each entry starts now: another program may have taken its name since.";
        self.question(asks, Yes::Undo { batch }, names, agreed, lines, left, kept);
    }

    #[expect(clippy::too_many_arguments, reason = "the parts of one box")]
    fn question(
        &mut self,
        (title, button): (&'static str, &'static str),
        yes: Yes,
        names: Names,
        agreed: Agreed,
        mut lines: Vec<String>,
        mut left: Vec<String>,
        kept: &str,
    ) {
        if lines.is_empty() {
            return self.end(Some(left.join(" ")).filter(|s| !s.is_empty()));
        }
        if !left.is_empty() {
            lines.push(STAY.into());
            lines.append(&mut left);
        }
        lines.push(kept.into());
        self.step = Step::Asking(Box::new(Asking {
            title,
            button,
            yes,
            names,
            agreed,
            lines,
            scroll: 0.0,
        }));
    }
}

/// Nothing was written, because of these entries: they are something else now, or can't be told.
fn stale(changed: &[(u32, Now)], names: &Names) -> String {
    let of = |unread: bool| -> Vec<&str> {
        let these = changed
            .iter()
            .filter(|(_, now)| (*now == Now::Unread) == unread);
        these.map(|(n, _)| name(names, *n)).collect()
    };
    let (other, unread) = (of(false), of(true));
    let mut said = match other.as_slice() {
        [] => vec!["Nothing was changed.".to_string()],
        some => vec![format!("{STALE} It is about: {}.", some.join(", "))],
    };
    said.extend(unread.iter().map(|n| format!("{n}: {UNREAD_NOW}")));
    said.join(" ")
}

/// Windows couldn't put the change, or its undo, on the disk, not even as the engine opened again.
fn unsettled(s: &StepView) -> bool {
    matches!(s.status, Status::Pending | Status::Undoing)
}

/// Startup's switches that Windows couldn't put on the disk, but for those in `passed`: something
/// else has written over them since.
fn open_ones<'a>(batches: &'a [BatchView], passed: &[u64]) -> Vec<(u64, &'a str)> {
    let ours = batches.iter().filter(|b| !passed.contains(&b.id));
    let open = ours.filter(|b| b.steps.values().any(unsettled));
    open.filter_map(|b| Some((b.id, b.title.strip_prefix(TITLE)?)))
        .collect()
}

/// What is said as the page opens of every one of the [`open_ones`]:
/// the one that is told anyway (it was `cut`, else Undo takes it back: `undo`), and the others.
fn still_open(cut: Option<u64>, undo: Option<u64>, open: &[(u64, &str)]) -> Vec<String> {
    let told = cut.or(undo);
    let mut said = Vec::new();
    if open.iter().any(|(id, _)| Some(*id) == told) {
        said.push(if cut.is_some() { CUT_OPEN } else { OPEN }.to_string());
    }
    let others: Vec<&str> = open
        .iter()
        .filter(|(id, _)| Some(*id) != told)
        .map(|(_, what)| *what)
        .collect();
    match others.as_slice() {
        [] => {}
        [what] => said.push(format!(
            "Another switch, or its undo, may not hold after a restart: {}.",
            cut_short(what)
        )),
        all => said.push(format!(
            "{} other switches, or their undos, may not hold after a restart.",
            all.len()
        )),
    }
    said
}

/// What is said of the switches, and undos, that Windows couldn't put on the disk before and that the
/// engine settled as it opened, but for those `told` otherwise. It `found` each only this once. A whole
/// switch is spoken of only when all its entries stand so, also those that were settled before.
fn settled(found: &[(u64, u32, Found)], batches: &[BatchView], told: &[u64]) -> Option<String> {
    let ours = batches.iter().filter(|b| !told.contains(&b.id));
    let ours = ours.filter_map(|b| {
        let steps = found
            .iter()
            .filter(|(id, _, f)| *id == b.id && *f != Found::Purged);
        let steps: Vec<&Found> = steps.map(|(_, _, f)| f).collect();
        let what = b.title.strip_prefix(TITLE)?;
        (!steps.is_empty()).then_some((what, steps, b))
    });
    let ours: Vec<_> = ours.collect();
    let (what, steps, batch) = match ours.as_slice() {
        [] => return None,
        [(what, steps, batch)] => (cut_short(what), steps, batch),
        all => {
            return Some(format!(
                "Windows couldn't put {} switches, or their undos, on the disk at first. It is known now which hold: look at the list.",
                all.len()
            ));
        }
    };
    let stand = |fits: fn(&Status) -> bool| batch.steps.values().all(|s| fits(&s.status));
    let on = stand(|s| *s == Status::Done);
    // Undone, or never made: either way the record is the one from before.
    let off = stand(|s| matches!(s, Status::Undone | Status::Failed { partial: false }));
    let all = |f: Found| steps.iter().all(|s| **s == f);
    Some(if on && all(Found::Applied) {
        format!("It is on the disk now and holds: {what}.")
    } else if off && all(Found::Undone) {
        format!("Its undo is on the disk now and holds: {what}.")
    } else if off && all(Found::NotApplied) {
        // Taken back by a restart, or never written: nobody knows which.
        format!("This switch doesn't hold, the record is as it was before it: {what}.")
    } else if on && all(Found::NotUndone) {
        format!("Its undo didn't hold, so this switch stands: {what}.")
    } else {
        // Something else wrote it, it couldn't be read, or its entries don't stand alike.
        format!("This switch, or its undo, may not hold as it was made: {what}. Look at the list.")
    })
}

/// A switch's name as it fits beside the list.
fn cut_short(what: &str) -> String {
    const MOST: usize = 60;
    match what.char_indices().nth(MOST) {
        Some((at, _)) => format!("{}…", what[..at].trim_end()),
        None => what.into(),
    }
}

/// What is said of a switch that Mister Cleaner's end cut. `undo`: the switch that Undo takes back.
fn was_cut(batch: &BatchView, undo: Option<u64>) -> String {
    let stands = undo == Some(batch.id);
    let unknown = |s: &StepView| matches!(s.status, Status::Unknown(_));
    let unknown = batch.steps.values().any(unknown);
    let mut said = vec![CUT];
    // Written, or cut before that: only the disk could tell, and it said no.
    let made = |s: &StepView| s.status == Status::Done || s.status == PARTLY;
    if stands && batch.steps.values().any(made) {
        said.push("What it had already switched can be undone.");
    } else if stands {
        said.push(
            "It may have switched something: look at the list. Undo puts the old record back.",
        );
    }
    if unknown {
        said.push(
            "The record of an entry is neither its old one nor the switch's: look at the list.",
        );
    }
    if !stands && !unknown {
        said.push("Nothing was switched.");
    }
    said.join(" ")
}

/// What became of an entry right after its record was written.
fn became(now: &Now) -> &'static str {
    match now {
        Now::There(_) => "became another entry at that very moment",
        Now::Gone => "went away at that very moment",
        Now::Unread => "couldn't be read whole right after its switch",
    }
}

/// One entry by its name, several by how many they are.
fn some(which: &[u32], names: &Names) -> String {
    match which {
        [one] => name(names, *one).to_string(),
        all => format!("{} entries", all.len()),
    }
}

/// Windows couldn't put the switch of `who`, one entry or `several`, on the disk.
fn may_be(who: &str, state: &str, several: bool) -> String {
    let (its, one) = if several {
        ("their records", "the old ones")
    } else {
        ("its record", "the old one")
    };
    format!(
        "{who} may be switched {state} or not: Windows couldn't put {its} on the disk, so a restart may bring {one} back. Look at the list again with F5. Undo puts {one} back."
    )
}

/// What came of a switch. An entry is said to be switched only when its record, read again as
/// Windows reads it, says so. `partly`: the changes that failed and left something behind.
fn ran(
    report: &BatchReport,
    after: &[(u32, After)],
    partly: &[u32],
    on: bool,
    names: &Names,
) -> String {
    let state = if on { "on" } else { "off" };
    let mut said = Vec::new();
    if let Outcome::Halted { error, .. } = &report.outcome {
        said.push(format!("Windows refused a change: {error}."));
    }
    let good: Vec<u32> = after
        .iter()
        .filter(|(_, a)| *a == After::AsAsked)
        .map(|(n, _)| *n)
        .collect();
    match good.as_slice() {
        [] if report.done.is_empty() && report.unknown.is_empty() && partly.is_empty() => {
            said.push("Nothing was changed.".into())
        }
        [] => {}
        [one] => said.push(format!("{} is switched {state}.", name(names, *one))),
        all => said.push(format!("{} entries are switched {state}.", all.len())),
    }
    for (n, after) in after {
        let name = name(names, *n);
        said.push(match after {
            After::AsAsked => continue,
            After::NotShown => format!(
                "{name}: Windows' record is written, but read again it doesn't say switched {state}."
            ),
            After::TakenBack(now) => {
                format!("{name} {}, so its switch was taken back.", became(now))
            }
            After::Unsettled => continue,
            After::Left(now, UndoError::NotOnDisk(_)) => format!(
                "{name} {}, so its switch was taken back, but Windows couldn't put that on the disk: a restart may bring the switch back. Undo tries again.",
                became(now)
            ),
            After::Left(now, why) => format!(
                "{name} {}, and its switch couldn't be taken back ({why}). Look at what it starts now.",
                became(now)
            ),
        });
    }
    // One sentence for all: what the disk doesn't take is all in one file.
    let open = |(_, a): &&(u32, After)| *a == After::Unsettled;
    let open: Vec<u32> = after.iter().filter(open).map(|(n, _)| *n).collect();
    if !open.is_empty() {
        said.push(may_be(&some(&open, names), state, open.len() > 1));
    }
    for n in partly {
        said.push(format!(
            "{} may be switched {state} or not: look at the list. Undo puts its old record back.",
            name(names, *n)
        ));
    }
    for (n, _) in &report.skipped {
        said.push(format!(
            "{} was changed by something else meanwhile, so it stays as it is.",
            name(names, *n)
        ));
    }
    said.join(" ")
}

/// Whether all that still stands of `batch` was switched by something else since, as its undo told:
/// asked again it would say the same.
fn stays(batch: &BatchView, told: &[(u32, Undid)]) -> bool {
    let theirs = |u: &Undid| {
        matches!(
            u,
            Undid::Failed(UndoError::Drifted(_) | UndoError::Conflict { .. })
        )
    };
    let changed = |n: u32| told.iter().any(|(of, u)| *of == n && theirs(u));
    let left = own_changes::standing(batch);
    !left.is_empty() && left.iter().all(|(n, _)| changed(*n))
}

/// The last switch that still stands, but for those in `passed`, and what it did.
fn last(batches: &[BatchView], passed: &[u64]) -> Option<(u64, String)> {
    let stands = |b: &&BatchView| !passed.contains(&b.id) && !own_changes::standing(b).is_empty();
    let ours = |b: &BatchView| Some((b.id, b.title.strip_prefix(TITLE)?.to_string()));
    batches.iter().rev().filter(stands).find_map(ours)
}

/// What came of an undo. `open`: the changes whose undo Windows couldn't put on the disk.
fn undone(all: &[(u32, Undid)], open: &[u32], names: &Names) -> String {
    let mut said = match all.iter().filter(|(_, u)| *u == Undid::Done).count() {
        0 => Vec::new(),
        1 => vec!["Undone: the entry is as it was.".to_string()],
        n => vec![format!("Undone: {n} entries are as they were.")],
    };
    for (n, undid) in all {
        let name = name(names, *n);
        said.push(match undid {
            Undid::Done => continue,
            Undid::Gone => {
                format!("{name}: undone. The entry itself is gone, so nothing starts.")
            }
            Undid::NotShown => format!(
                "{name}: Windows' old record is back, but read again it doesn't say what it said before."
            ),
            Undid::Replaced(Now::There(now)) => format!(
                "{name} became another entry while it was undone, and the old record holds for that one now. \
                 {}. To stop it, select it and press Disable.",
                now.about
            ),
            Undid::Replaced(Now::Gone) => {
                format!("{name} went away while it was undone. Look at the list.")
            }
            Undid::Replaced(Now::Unread) => format!(
                "{name}: Windows' old record is back, but what it starts couldn't be read whole right after. Look at the list."
            ),
            Undid::Stale(Now::There(_)) => format!(
                "{name} became another entry while the question was open, so it isn't undone."
            ),
            Undid::Stale(Now::Gone) => {
                format!("{name} went away while the question was open, so it isn't undone.")
            }
            Undid::Stale(Now::Unread) => format!("{name}: {UNREAD_BACK}"),
            // A later switch of the same entry stands, which something else changed since.
            Undid::Failed(UndoError::Drifted(_) | UndoError::Conflict { .. }) => {
                format!("{name} was switched by something else since, so it stays as it is now.")
            }
            Undid::Failed(UndoError::NotOnDisk(_)) => continue,
            Undid::Failed(why) => format!("{name}: not undone: {why}."),
        });
    }
    if !open.is_empty() {
        said.push(format!(
            "{}: Windows' old record is back, but couldn't be put on the disk: a restart may bring the switch back. Undo tries again.",
            some(open, names)
        ));
    }
    said.join(" ")
}

const RAISED: &str =
    "Mister Cleaner was started as administrator. Start it normally to switch your own entries.";

/// Why the buttons are off, whatever is selected.
fn shut(why: Closed) -> &'static str {
    match why {
        Closed::NotYet => "Switching an entry comes in a later version.",
        Closed::NotHere => "This test build switches entries only in a test machine.",
        Closed::Raised => RAISED,
    }
}

fn refused(r: Refused) -> String {
    match r {
        Refused::Busy => BUSY,
        Refused::NotAllowed => "Mister Cleaner doesn't make this change. Nothing was changed.",
        Refused::Closed(why) => shut(why),
        Refused::NoThread => "Mister Cleaner couldn't start this. Nothing was changed.",
    }
    .into()
}

/// Why it isn't known what can be undone.
fn not_looked_up(f: &Failure) -> String {
    match f {
        Failure::InUse => {
            "Another Mister Cleaner is making a change, so what can be undone isn't known yet. F5 looks again.".into()
        }
        Failure::Raised => RAISED.into(),
        Failure::Refused(Refused::Closed(why)) => shut(*why).into(),
        Failure::Refused(_) => "What can be undone couldn't be looked up. F5 looks again.".into(),
        Failure::Insecure(why) => format!(
            "The folder for undoing changes isn't safe to use, so nothing can be undone from here: {why}"
        ),
        Failure::Damaged(why) => format!(
            "The record of earlier changes is damaged, so nothing can be undone from here: {why}"
        ),
        Failure::Other(why) => {
            format!("What can be undone couldn't be looked up. F5 looks again. {why}")
        }
    }
}

fn failed(f: Failure) -> String {
    match f {
        Failure::InUse => {
            "Another Mister Cleaner is making a change. Try again when it is done.".into()
        }
        Failure::Raised => RAISED.into(),
        Failure::Refused(r) => refused(r),
        Failure::Insecure(why) => {
            format!(
                "The folder for undoing changes isn't safe to use, so nothing was changed: {why}"
            )
        }
        Failure::Damaged(why) => {
            format!("The record of earlier changes is damaged, so nothing was changed: {why}")
        }
        Failure::Other(why) => why,
    }
}

#[cfg(test)]
pub(super) mod tests;
