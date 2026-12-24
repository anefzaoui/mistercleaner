//! Fixing the ticked issues, on the page (#20): the question with the backup file, the issues one
//! by one or all at once, and what was done, with its Undo. The work is a
//! [`Fixer`]'s; without one, as in every build people get, Fix stays off.

use egui::accesskit::{Role, Toggled};
use egui::{Id, Rect, Sense, Ui, pos2, vec2};
use mcl_changes::RegTree;
use mcl_registry::{Entry, Finding};

use super::super::custom::{Clean, TICK, lines, plural, px};
use super::super::dialog::{self, Dialog, LINE, Plain, Pressed, UNDER};
#[cfg(any(test, debug_assertions, feature = "dev"))]
use crate::cleaning::clean::DELETING_FOR_GOOD;
use crate::list;
use crate::registry::fix::{
    Became, Ended, Fixed, Fixer, News, NoFile, Order, PutBack, in_the_file, name, short,
};
use crate::registry::{problem, whose, why};
use crate::text::{self, Style, UI};
use crate::theme;

/// Where the words start, right of what they are about.
const WORDS: f32 = 84.0;
const SAVE: &str = "Save a backup file first";

/// The page's side of a fix.
#[derive(Default)]
pub struct Fix {
    fixer: Option<Box<dyn Fixer>>,
    /// The last order's number.
    orders: u64,
    under_way: Option<(u64, Doing)>,
    walk: Option<Walk>,
    /// What the last fix or undo did, until the next.
    said: Option<Said>,
    /// The earlier fixes, in the panel of the issues.
    pub past: Clean,
}

/// The order under way, and what its answer is for.
enum Doing {
    Look,
    /// Then these are fixed.
    BackUp(Vec<usize>),
    Fix(Vec<usize>),
    Undo,
}

/// The chosen issues on their way from the question to the result.
#[derive(Default)]
struct Walk {
    entries: Vec<Finding>,
    /// What became of each; none: not dealt with yet.
    became: Vec<Option<Became>>,
    /// How many of the ticked ones are everyone's.
    everyones: usize,
    step: Step,
    /// The issue shown.
    at: usize,
    save: bool,
    /// The backup file's name; written once `saved`.
    file: String,
    saved: bool,
    /// The fixes made so far, the first first.
    runs: Vec<u64>,
    ended: Option<Ended>,
    /// Closed while an order was under way: nothing more is ordered.
    closed: bool,
    account: Option<String>,
    scroll: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Step {
    /// Nothing is shown: the entries are looked at, or all are being fixed.
    #[default]
    Away,
    /// "Fix 9 registry issues?"
    Ask,
    /// "Issue 1 of 9".
    Each,
    /// There is no backup file; these were to be fixed.
    NoFile(Vec<usize>, NoFile),
}

/// What is told above the list.
#[derive(Default)]
struct Said {
    line: String,
    /// The fixes Undo puts back.
    runs: Vec<u64>,
    /// The backup file that was written.
    file: Option<String>,
    /// What an undo left out, in a box until it is closed.
    out: Vec<String>,
    scroll: f32,
}

/// What the page has to do after a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// These issues came to this.
    Became(Vec<(Finding, Became)>),
    Scan,
}

// A person's program has no `Fixer`, so the button is off and starts nothing: only the made-up PC's
// fixes in test builds.
const _: () = assert!(
    !crate::abilities::FIX_REGISTRY,
    "nothing fixes a person's registry yet"
);

/// What a person reads while [`crate::abilities::FIX_REGISTRY`] is off.
const OFF: &str = "Fixing isn't available yet.";

impl Fix {
    #[cfg(any(test, debug_assertions, feature = "dev"))]
    pub fn new(fixer: Box<dyn Fixer>) -> Fix {
        Fix {
            past: Clean::fixes(fixer.past(), DELETING_FOR_GOOD),
            fixer: Some(fixer),
            ..Fix::default()
        }
    }

    /// The PC the fixes are made on, when it isn't this one: a scan has to look there too.
    pub fn pc(&self) -> Option<Box<dyn mcl_registry::Pc + Send>> {
        self.fixer.as_ref()?.pc()
    }

    /// Whether this copy may change anything: a made-up PC always, this one when the act is there
    /// for people. Asked by each step that orders a change, not only for the button.
    fn allowed(&self) -> bool {
        crate::abilities::FIX_REGISTRY || self.pc().is_some()
    }

    /// Why the ticked issues can't be fixed; none: they can.
    pub fn off(&self, chosen: &[Finding]) -> Option<&'static str> {
        let Some(fixer) = &self.fixer else {
            return Some(OFF);
        };
        if !self.allowed() {
            return Some(OFF);
        }
        if let Some(why) = fixer.off() {
            return Some(why);
        }
        if self.busy() || chosen.is_empty() {
            return Some("");
        }
        let everyones = chosen.iter().all(Finding::everyones);
        everyones.then_some("Everyone's issues need administrator rights: not possible yet.")
    }

    pub fn busy(&self) -> bool {
        self.under_way.is_some() || self.walk.is_some() || self.past.at_work()
    }

    /// Whether all are being fixed, or put back: the bar shows it, and the scan's button stops it.
    pub fn at_work(&self) -> bool {
        let away = self.walk.as_ref().is_none_or(|w| w.step == Step::Away);
        away && self.under_way.is_some()
    }

    pub fn can_stop(&self) -> bool {
        self.at_work() && matches!(self.under_way, Some((_, Doing::Fix(_))))
    }

    pub fn stop(&mut self) {
        if let (Some(fixer), Some((order, _))) = (&mut self.fixer, &self.under_way) {
            fixer.stop(*order);
        }
    }

    pub fn fraction(&self) -> Option<f32> {
        match &self.under_way {
            Some((_, Doing::Fix(which))) if self.at_work() => {
                let done = self.fixer.as_ref()?.progress();
                Some(done as f32 / which.len().max(1) as f32)
            }
            _ => None,
        }
    }

    /// The line above the list; none: the scan's.
    pub fn line(&self) -> Option<String> {
        if self.at_work() {
            return Some(match &self.under_way {
                Some((_, Doing::Fix(which))) => {
                    let done = self.fixer.as_ref().map_or(0, |f| f.progress());
                    let at = (done + 1).min(which.len());
                    format!(
                        "Fixing {at} of {}...",
                        plural(which.len() as u64, "issue", "issues")
                    )
                }
                Some((_, Doing::BackUp(_))) => "Saving the backup file...".into(),
                Some((_, Doing::Undo)) => "Putting back...".into(),
                _ => "Looking at the ticked issues again...".into(),
            });
        }
        self.said.as_ref().map(|s| s.line.clone())
    }

    pub fn can_undo(&self) -> bool {
        !self.busy() && self.said.as_ref().is_some_and(|s| !s.runs.is_empty())
    }

    /// A new scan has its own words.
    pub fn forget(&mut self) {
        self.said = None;
    }

    fn order(&mut self, doing: Doing, give: impl FnOnce(&mut dyn Fixer, u64)) {
        if let Some(fixer) = &mut self.fixer {
            self.orders += 1;
            self.under_way = Some((self.orders, doing));
            give(fixer.as_mut(), self.orders);
        }
    }

    /// The first step: the ticked issues are looked at again.
    pub fn start(&mut self, chosen: Vec<Finding>, account: Option<String>) {
        if self.off(&chosen).is_some() {
            return;
        }
        let (order, everyones) = Order::of(chosen);
        self.said = None;
        self.walk = Some(Walk {
            entries: order.entries().to_vec(),
            became: vec![None; order.entries().len()],
            everyones,
            save: true,
            account,
            ..Walk::default()
        });
        self.order(Doing::Look, |f, n| f.look(n, order));
    }

    pub fn undo(&mut self) {
        if !self.can_undo() {
            return;
        }
        if !self.allowed() {
            self.said.get_or_insert_default().line = OFF.into();
            return;
        }
        if let Some(said) = &self.said {
            let runs = said.runs.clone();
            self.order(Doing::Undo, |f, n| f.undo(n, runs));
        }
    }

    /// Fixes these issues of the walk, after the backup file when one is wanted.
    fn fix(&mut self, which: Vec<usize>, without_file: bool) {
        if !self.allowed() {
            self.end();
            self.said.get_or_insert_default().line = OFF.into();
            return;
        }
        let Some(walk) = &mut self.walk else { return };
        if without_file {
            walk.save = false;
        }
        if walk.save && !walk.saved {
            // The file has every issue that can be fixed, also of those fixed later.
            let all = walk.order(&walk.open());
            self.order(Doing::BackUp(which), |f, n| f.back_up(n, all));
        } else {
            let order = walk.order(&which);
            self.order(Doing::Fix(which), |f, n| f.fix(n, order));
        }
    }

    /// Takes in what the fixer told.
    pub fn look(&mut self) -> Option<Then> {
        let undoing = self.past.at_work();
        self.past.hear();
        if undoing && !self.past.at_work() {
            // The line's Undo may be about what is back already.
            self.said = None;
        }
        let (order, news) = self.fixer.as_mut()?.news()?;
        if self.under_way.as_ref().is_none_or(|(n, _)| *n != order) {
            tracing::warn!("Registry: an answer nobody waits for");
            return None;
        }
        let (_, doing) = self.under_way.take()?;
        match (doing, news) {
            (Doing::Look, News::Looked { entries, file }) => {
                let walk = self.walk.as_mut()?;
                walk.file = file;
                let left: Vec<(Finding, Became)> = std::iter::zip(&walk.entries, &entries)
                    .filter_map(|(f, b)| Some((f.clone(), (*b)?)))
                    .collect();
                walk.became = entries;
                walk.became.resize(walk.entries.len(), None);
                if walk.open().is_empty() {
                    self.end();
                } else {
                    walk.step = Step::Ask;
                }
                (!left.is_empty()).then_some(Then::Became(left))
            }
            (Doing::BackUp(which), News::BackedUp(file)) => {
                let walk = self.walk.as_mut()?;
                match file {
                    Ok(file) => {
                        walk.file = file;
                        walk.saved = true;
                        match walk.closed {
                            true => self.end(),
                            false => self.fix(which, false),
                        }
                    }
                    Err(_) if walk.closed => self.end(),
                    Err(why) => walk.step = Step::NoFile(which, why),
                }
                None
            }
            (Doing::Fix(which), News::Fixed(fixed)) => Some(self.fixed(&which, fixed)),
            (Doing::Undo, News::PutBack(put_back)) => {
                self.put_back(&put_back);
                None
            }
            (_, News::Failed(failed)) => {
                // What was fixed before it can still be undone.
                if self.walk.is_some() {
                    self.end();
                }
                let said = self.said.get_or_insert_default();
                said.line = failed.text(!said.runs.is_empty()).into();
                None
            }
            _ => {
                tracing::error!("Registry: an answer to another order");
                self.end();
                None
            }
        }
    }

    fn fixed(&mut self, which: &[usize], fixed: Fixed) -> Then {
        let mut told = Vec::new();
        if let Some(walk) = &mut self.walk {
            if fixed.can_undo() {
                walk.runs.push(fixed.run);
                self.past.ask_past();
            }
            walk.ended = fixed.ended;
            for (i, became) in which.iter().zip(&fixed.became) {
                told.push((walk.entries[*i].clone(), *became));
                if *became != Became::NotReached {
                    walk.became[*i] = Some(*became);
                }
            }
            let open = walk.open();
            // The next one that isn't dealt with, from the start again after the last.
            let next = open.iter().find(|i| **i > walk.at).or(open.first());
            match next {
                Some(next) if walk.step == Step::Each && walk.ended.is_none() => {
                    walk.at = *next;
                    walk.scroll = 0.0;
                }
                _ => self.end(),
            }
        }
        Then::Became(told)
    }

    /// The walk is over: its result.
    fn end(&mut self) {
        self.said = self.walk.take().and_then(|walk| {
            let line = walk.result()?;
            Some(Said {
                line,
                runs: walk.runs,
                file: walk.saved.then_some(walk.file),
                ..Said::default()
            })
        });
    }

    fn put_back(&mut self, put_back: &PutBack) {
        self.past.ask_past();
        let Said { file, runs, .. } = self.said.take().unwrap_or_default();
        // The line keeps its Undo while that can still do something; what is back stays back.
        let again = put_back.out.iter().any(|(_, why)| why.again_may_do());
        let back = plural(put_back.back as u64, "entry", "entries");
        let out = plural(put_back.out.len() as u64, "stays", "stay");
        let mut line = format!("{back} put back");
        if !put_back.out.is_empty() {
            line += &format!(", {out} out");
        }
        line += ". Scan again for a list that is up to date.";
        let mut words: Vec<String> = put_back
            .out
            .iter()
            .map(|(name, why)| format!("{}: {}", short(name), why.text()))
            .collect();
        if !words.is_empty() {
            words.push(in_the_file(file.as_deref()));
        }
        self.said = Some(Said {
            line,
            runs: if again { runs } else { Vec::new() },
            file,
            out: words,
            ..Said::default()
        });
    }

    /// Draws the box that is open, if one is.
    pub fn show(&mut self, ui: &Ui) -> Option<Then> {
        if let Some(said) = self.said.as_mut().filter(|s| !s.out.is_empty()) {
            let words = said.out.join("\n");
            let n = said.out.len() - 1;
            let title = format!(
                "{} put back",
                match n {
                    1 => "1 entry wasn't".to_owned(),
                    n => format!("{n} entries weren't"),
                }
            );
            let dialog = Dialog {
                id: Id::unique("registry-stays-out"),
                title: &title,
                description: &words,
                button: "Scan again",
                on: true,
            };
            let mut closed = Closed(Plain(&said.out));
            let pressed = dialog::show(ui, &dialog, &mut said.scroll, &mut closed)?;
            said.out.clear();
            return (pressed == Pressed::Do).then_some(Then::Scan);
        }
        let waits = self.under_way.is_some();
        let walk = self.walk.as_mut()?;
        match walk.step.clone() {
            Step::Away => {}
            Step::Ask => match walk.ask(ui)? {
                Pressed::Do => {
                    walk.step = Step::Each;
                    walk.at = walk.open().first().copied().unwrap_or(0);
                    walk.scroll = 0.0;
                }
                Pressed::Cancel => self.walk = None,
            },
            Step::Each => match walk.each(ui, waits)? {
                Pick::One => {
                    let at = walk.at;
                    self.fix(vec![at], false);
                }
                Pick::All => {
                    let all = walk.open();
                    walk.step = Step::Away;
                    self.fix(all, false);
                }
                Pick::Close if waits => {
                    walk.step = Step::Away;
                    walk.closed = true;
                    self.stop();
                }
                Pick::Close => self.end(),
            },
            Step::NoFile(which, why) => {
                let words = [
                    why.text().to_owned(),
                    "Undo works without that file: Mister Cleaner keeps its own copy of what it removes.".to_owned(),
                ];
                let dialog = Dialog {
                    id: Id::unique("registry-no-file"),
                    title: "Fix without a backup file?",
                    description: &words.join("\n"),
                    button: "Fix without it",
                    on: true,
                };
                match dialog::show(ui, &dialog, &mut walk.scroll, &mut Plain(&words))? {
                    Pressed::Do => {
                        walk.step = if which.len() == 1 && walk.entries.len() > 1 {
                            Step::Each
                        } else {
                            Step::Away
                        };
                        self.fix(which, true);
                    }
                    Pressed::Cancel => self.end(),
                }
            }
        }
        None
    }
}

/// What the person picked beside an issue.
enum Pick {
    One,
    All,
    Close,
}

impl Walk {
    /// The issues that nothing became of yet.
    fn open(&self) -> Vec<usize> {
        let all = self.became.iter().enumerate();
        all.filter(|(_, b)| b.is_none()).map(|(i, _)| i).collect()
    }

    fn order(&self, which: &[usize]) -> Order {
        Order::of(which.iter().map(|i| self.entries[*i].clone())).0
    }

    /// What was done, in a line. None: nothing was, and nobody asked for more.
    fn result(&self) -> Option<String> {
        let count = |is: fn(Became) -> bool| {
            self.became.iter().flatten().filter(|b| is(**b)).count() as u64
        };
        let fixed = count(|b| b == Became::Fixed);
        let partly = count(|b| b == Became::Partly);
        let gone = count(|b| b == Became::Gone);
        let left = count(|b| matches!(b, Became::Left(_)));
        if fixed + partly + gone + left == 0 && self.ended.is_none() && !self.saved {
            return None;
        }
        let mut line = match fixed {
            0 => "Nothing was fixed".to_owned(),
            _ => format!("{} fixed", plural(fixed, "issue", "issues")),
        };
        for (n, what) in [
            (partly, "removed only in part"),
            (gone, "already gone"),
            (left, "left, not ticked any more"),
        ] {
            if n > 0 {
                line += &format!(", {n} {what}");
            }
        }
        line += ".";
        line += match self.ended {
            None => "",
            Some(Ended::Stopped) => " You stopped it.",
            Some(Ended::NoCopy) => " It ended early: what Undo needs couldn't be saved.",
            Some(Ended::Engine) => " It ended early; the log has the details.",
        };
        if self.saved {
            line += &format!(" Backup: {}", self.file);
        }
        Some(line)
    }

    fn ask(&mut self, ui: &Ui) -> Option<Pressed> {
        let open = self.open();
        let n = open.len() as u64;
        let title = format!("Fix {}?", plural(n, "registry issue", "registry issues"));
        let mut words = vec![
            format!("The file is {} in your Documents. Windows' Registry Editor can read it.", self.file),
            "Undo works without that file too: Mister Cleaner keeps its own copy of what it removes.".to_owned(),
        ];
        if self.order(&open).tells_programs() {
            words.push("The copies name programs you ran. The file goes wherever your Documents go, a cloud too.".into());
        }
        if self.everyones > 0 {
            let n = self.everyones as u64;
            words.push(format!(
                "Stays: {} everyone's on this PC. Fixing them needs administrator rights, which can't be asked for yet.",
                plural(n, "issue is", "issues are")
            ));
        }
        // What went since the scan isn't in the list any more either.
        let done = || self.became.iter().flatten();
        let gone = done().filter(|b| **b == Became::Gone).count() as u64;
        let left = done().count() as u64 - gone;
        if left > 0 {
            words.push(format!(
                "Left out: {} that can't be fixed now. The list says why.",
                plural(left, "issue", "issues")
            ));
        }
        if gone > 0 {
            words.push(format!(
                "Gone since the scan: {}.",
                plural(gone, "issue", "issues")
            ));
        }
        let said = format!("{SAVE}\n{}", words.join("\n"));
        let dialog = Dialog {
            id: Id::unique("registry-fix"),
            title: &title,
            description: &said,
            button: "Continue",
            on: true,
        };
        let mut asked = Ask {
            save: &mut self.save,
            words: &words,
        };
        dialog::show(ui, &dialog, &mut self.scroll, &mut asked)
    }

    fn each(&mut self, ui: &Ui, waits: bool) -> Option<Pick> {
        let open = self.open();
        let all = self.entries.len();
        let finding = &self.entries[self.at];
        let title = format!("Issue {} of {all}", self.at + 1);
        let state = match self.became[self.at] {
            None => what_it_does(&finding.entry),
            Some(Became::Fixed) => "It is fixed.".into(),
            Some(Became::Gone) => "It was already gone.".into(),
            Some(Became::Partly) => "Only a part of it was removed. Undo puts that back.".into(),
            Some(Became::NotReached) => String::new(),
            Some(Became::Left(why)) => format!("It was left. {}", why.text()),
        };
        let mut because = why(finding.check).to_owned();
        if let Some(doubt) = finding.doubt {
            because += " Not ticked at first: ";
            because += doubt.reason();
        }
        let rows = vec![
            ("Problem", problem(finding.check).to_owned()),
            ("Entry", short(&name(&finding.entry))),
            ("Data", short(&finding.data)),
            ("User", whose(finding, self.account.as_deref())),
            ("Why", because),
            ("Fix", state),
        ];
        let said: Vec<String> = rows.iter().map(|(l, w)| format!("{l}: {w}")).collect();
        let button = match (all, open.len()) {
            (1, _) => "Fix this issue".to_owned(),
            (_, n) if n == all => format!("Fix all {n} issues"),
            (_, 1) => "Fix the one left".to_owned(),
            (_, n) => format!("Fix the {n} left"),
        };
        let dialog = Dialog {
            id: Id::unique("registry-each"),
            title: &title,
            description: &said.join("\n"),
            button: &button,
            on: !waits,
        };
        let mut shown = Each {
            rows: &rows,
            links: (all > 1).then_some([
                self.at > 0,
                self.at + 1 < all,
                self.became[self.at].is_none() && !waits,
            ]),
            clicked: None,
        };
        let pressed = dialog::show(ui, &dialog, &mut self.scroll, &mut shown);
        match (pressed, shown.clicked) {
            (Some(Pressed::Do), _) => return Some(Pick::All),
            (Some(Pressed::Cancel), _) => return Some(Pick::Close),
            (None, Some(2)) => return Some(Pick::One),
            (None, Some(n)) => {
                self.at = if n == 0 { self.at - 1 } else { self.at + 1 };
                self.scroll = 0.0;
                ui.ctx().request_repaint();
            }
            (None, None) => {}
        }
        None
    }
}

/// What a fix removes, in words.
fn what_it_does(entry: &Entry) -> String {
    fn count(tree: &RegTree) -> (u64, u64) {
        let mut all = (tree.values.len() as u64, tree.subkeys.len() as u64);
        for sub in &tree.subkeys {
            let (values, keys) = count(sub);
            all = (all.0 + values, all.1 + keys);
        }
        all
    }
    match entry {
        Entry::Value { .. } => "Removes this value; its key stays.".into(),
        Entry::Key { tree, .. } => {
            let (values, keys) = count(tree);
            let mut text = format!(
                "Removes this key with its {}",
                plural(values, "value", "values")
            );
            if keys > 0 {
                text += &format!(" and the {} in it", plural(keys, "key", "keys"));
            }
            text + "."
        }
    }
}

/// Words of a box that has nothing left to cancel.
struct Closed<'a>(Plain<'a>);

impl dialog::Words for Closed<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        self.0.height(ui, width)
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        self.0.draw(ui, at)
    }

    fn cancel(&self) -> &'static str {
        "Close"
    }
}

/// The question's words, under the tick for the backup file.
struct Ask<'a> {
    save: &'a mut bool,
    words: &'a [String],
}

impl dialog::Words for Ask<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        LINE + UNDER + Plain(self.words).height(ui, width)
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let (x, y) = (at.min.x, at.min.y);
        let row = Rect::from_min_size(at.min, vec2(20.0 + text::width(ui, SAVE, UI), LINE));
        let resp = ui.interact(row, save_id(), Sense::click());
        if resp.clicked() {
            *self.save = !*self.save;
        }
        let on = *self.save;
        resp.widget_info(|| egui::WidgetInfo::selected(Role::CheckBox, true, on, SAVE));
        ui.ctx()
            .accesskit_node_builder(resp.id, |b| b.set_toggled(Toggled::from(on)));
        px(ui, x, y + 2.0, 12.0, 12.0, t.panel_dim);
        px(ui, x + 1.0, y + 3.0, 10.0, 10.0, t.box_fill);
        if on {
            for &(dx, dy, len) in TICK {
                px(ui, x + 3.0 + dx, y + 5.0 + dy, len, 1.0, t.tick);
            }
        }
        text::draw(ui, pos2(x + 20.0, y), SAVE, UI, t.text, t.content_bg);
        let mark = row.expand2(vec2(3.0, 1.0));
        let focus = resp.has_focus();
        if focus && list::keyboard_in_use(ui.ctx()) {
            list::focus_mark(ui, mark, t.text);
        }
        let under = Rect::from_min_max(pos2(x, y + LINE + UNDER), at.max);
        Plain(self.words).draw(ui, under);
        focus.then_some(mark)
    }

    fn start(&self) -> Option<Id> {
        Some(save_id())
    }
}

fn save_id() -> Id {
    Id::unique("registry-fix-save")
}

const LINKS: [&str; 3] = ["Previous", "Next", "Fix this issue"];

/// One issue: the way to the others and its own fix, then what there is to know of it.
struct Each<'a> {
    rows: &'a [(&'static str, String)],
    /// Which of [`LINKS`] can be pressed; none: this is the only issue.
    links: Option<[bool; 3]>,
    clicked: Option<usize>,
}

impl Each<'_> {
    fn broken(&self, ui: &Ui, width: f32) -> Vec<Vec<String>> {
        let fits = |s: &str| text::width(ui, s, UI) <= width - WORDS;
        self.rows.iter().map(|(_, w)| lines(w, fits)).collect()
    }
}

impl dialog::Words for Each<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        let rows = self.broken(ui, width);
        let links = self.links.map_or(0.0, |_| LINE + UNDER);
        links
            + rows
                .iter()
                .map(|r| r.len() as f32 * LINE + UNDER)
                .sum::<f32>()
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        let (mut x, mut y) = (at.min.x, at.min.y);
        let mut keys = None;
        if let Some(on) = self.links {
            for (n, label) in LINKS.iter().enumerate() {
                let id = Id::unique("registry-each").with(("link", n));
                let (r, clicked, focus) = link(ui, pos2(x, y), id, label, on[n]);
                if clicked {
                    self.clicked = Some(n);
                }
                if focus {
                    keys = Some(r);
                }
                x = r.max.x + 16.0;
            }
            y += LINE + UNDER;
        }
        let x = at.min.x;
        for (n, broken) in self.broken(ui, at.width()).into_iter().enumerate() {
            let (label, words) = &self.rows[n];
            let size = vec2(at.width(), broken.len().max(1) as f32 * LINE);
            let place = Rect::from_min_size(pos2(x, y), size);
            let id = Id::unique("registry-each").with(("said", n));
            dialog::paragraph(ui, id, place, &format!("{label}: {words}"));
            text::draw(ui, pos2(x, y), label, UI, t.panel_dim, t.content_bg);
            for line in broken {
                text::draw(ui, pos2(x + WORDS, y), &line, UI, t.text, t.content_bg);
                y += LINE;
            }
            y += UNDER;
        }
        keys
    }

    fn cancel(&self) -> &'static str {
        "Close"
    }
}

/// A small button among words, at `at`: its place, whether it was clicked, and whether it has the
/// keys.
pub fn link(ui: &Ui, at: egui::Pos2, id: Id, label: &str, on: bool) -> (Rect, bool, bool) {
    let t = theme::get();
    let r = Rect::from_min_size(at, vec2(text::width(ui, label, UI), LINE));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, on, label));
    let style = Style {
        underline: on,
        ..UI
    };
    let color = if on { t.group_text } else { t.panel_dim };
    text::draw(ui, at, label, style, color, t.content_bg);
    if on && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
        list::focus_mark(ui, r.expand(2.0), t.text);
    }
    (r, on && resp.clicked(), resp.has_focus())
}

#[cfg(any(test, debug_assertions, feature = "dev"))]
impl Fix {
    /// Brings the page to the made-up state `which`, for pictures.
    pub fn show_state(&mut self, which: &str, chosen: Vec<Finding>, on: &mut dyn FnMut(Then)) {
        let mut settle = |fix: &mut Fix| {
            for _ in 0..200 {
                if let Some(then) = fix.look() {
                    on(then);
                }
            }
        };
        self.start(chosen, Some("someone".into()));
        settle(self);
        if which == "fix" {
            return;
        }
        if let Some(walk) = &mut self.walk {
            walk.step = Step::Each;
        }
        if which == "fix-each" {
            return;
        }
        let all = self.walk.as_ref().map(Walk::open).unwrap_or_default();
        if let Some(walk) = &mut self.walk {
            walk.step = Step::Away;
        }
        self.fix(all, false);
        settle(self);
        if which == "undone" {
            self.undo();
            settle(self);
        }
    }
}
