//! Removing apps from Debloat > Apps (#30), step by step: the apps ticked, the question, the
//! removal, its result, and putting one back. Drawn under the list, and in its place for the
//! results.

use std::collections::BTreeSet;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_debloat::apps::{App, LeftStore, Size, left_store};

use super::question::{self, Answer, Question};
use super::removed::{COLS, Just, List, What};
use super::work::{
    self, Asked, At, Closed, Failure, Fate, Make, News, NotBack, Order, Past, Worker, family,
};
use super::{Row, View, apps_text, demo, line, words};
use crate::appicons::{Kind, Known};
use crate::list::Command;
use crate::own_changes::door;
use crate::pages::dialog::press;
use crate::pages::heading;
use crate::pages::table::{self, Table, wrap};
use crate::theme;
use crate::widgets as w;

/// How long until the place for changes is looked at again while another page has it.
const AGAIN: Duration = Duration::from_millis(500);

/// How long a removal waits for that place after the yes, and putting back after its click: neither
/// is to begin long after the person said so.
const PATIENCE: Duration = Duration::from_secs(10);

// `words::WAITS_SHORTLY` says them.
const _: () = assert!(PATIENCE.as_secs() == 10);

/// How removing works here: closed and why, who does it, and who opens the Store.
pub struct Way {
    pub closed: Option<Closed>,
    pub make: Make,
    /// Whether no page of this Mister Cleaner is at work on the account's own.
    pub free: Box<dyn Fn() -> bool>,
    pub open: fn(&str),
}

impl Way {
    /// On this PC, or with the made-up apps.
    pub fn now() -> Way {
        if let Some(way) = demo::way() {
            return way;
        }
        // A test gives its own: none reaches the engine, also where the tests run in a virtual
        // machine.
        if cfg!(test) {
            return Way {
                closed: Some(Closed::NotYet),
                make: std::sync::Arc::new(|| Err(Failure::Closed(Closed::NotYet))),
                free: Box::new(|| true),
                open: |_| {},
            };
        }
        Way {
            closed: work::closed(),
            make: work::this_pc(),
            free: Box::new(door::free),
            open: open_store,
        }
    }
}

/// Opens the Microsoft Store at `page`, on a thread of its own.
fn open_store(page: &str) {
    #[cfg(windows)]
    {
        let page = std::ffi::OsString::from(page);
        let spawned = std::thread::Builder::new()
            .name("open the Store".into())
            .spawn(move || {
                if let Err(e) = crate::win32::open_as_desktop(&page) {
                    tracing::warn!("the Microsoft Store wasn't opened ({e})");
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("no thread to open the Microsoft Store ({e})");
        }
    }
    #[cfg(not(windows))]
    let _ = page;
}

/// What is under way.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Doing {
    #[default]
    Nothing,
    Looking,
    Asking(usize),
    Removing(usize),
    /// Putting back the app of this name, and how it is known that the Store doesn't have it any more.
    PuttingBack(String, Option<LeftStore>),
}

/// The order that was given last: kept, as another page may have to be waited for.
struct Given {
    order: Order,
    since: Instant,
    /// It waits: another page was at work, and the place is looked at again then.
    again: Option<Instant>,
}

pub struct Removing {
    closed: Option<Closed>,
    free: Box<dyn Fn() -> bool>,
    given: Option<Given>,
    /// [`PATIENCE`]; a test has its own.
    pub(super) patience: Duration,
    open: fn(&str),
    worker: Worker,
    doing: Doing,
    /// The journal was looked at, on this visit to the results.
    looked: bool,
    /// Another page was at work when it was to be looked at: again then.
    look_at: Option<Instant>,
    /// It was read, and whether it has something to tell by itself wasn't looked at yet.
    untold: bool,
    /// The list of apps is to be read again.
    again: bool,
    /// The full names of the ticked apps.
    ticked: BTreeSet<String>,
    question: Option<Question>,
    /// What the last removal did.
    just: Vec<Just>,
    past: Vec<Past>,
    /// The results are shown in place of the list.
    results: bool,
    table: table::State,
    /// The rows selected in the results: a new selection ends the note about the last one.
    picked: Vec<usize>,
    /// What the last order or tick has to say.
    note: Option<String>,
    /// What an earlier removal left open was said, or its result seen: once is enough.
    told: bool,
    /// How many of the pictures' steps are done ([`Removing::play`]).
    played: u8,
}

impl Removing {
    pub fn new(way: Way) -> Removing {
        Removing {
            closed: way.closed,
            free: way.free,
            given: None,
            patience: PATIENCE,
            open: way.open,
            worker: Worker::new(way.make),
            doing: Doing::Nothing,
            looked: false,
            look_at: None,
            untold: false,
            again: false,
            ticked: BTreeSet::new(),
            question: None,
            just: Vec::new(),
            past: Vec::new(),
            results: false,
            table: table::State::default(),
            picked: Vec::new(),
            note: None,
            told: false,
            played: 0,
        }
    }

    pub fn ticked(&self) -> &BTreeSet<String> {
        &self.ticked
    }

    /// Apps can be ticked in a list of `other` than the person's own account, or not.
    pub fn boxes(&self, other: bool) -> bool {
        self.closed.is_none() && !other
    }

    /// The results are shown, not the list.
    pub fn shows_results(&self) -> bool {
        self.results
    }

    /// The pictures' steps, one a frame: ticks some made-up apps, asks, says yes, and so on. What it
    /// does goes through the same doors as a click.
    pub fn play(&mut self, ctx: &egui::Context, step: &str, apps: &[App]) {
        const TICKED: [&str; 7] = [
            "Weather",
            "Paint",
            "To Do",
            "Clock",
            "Night Lamp",
            "Power Automate",
            "HEIF Image Extensions",
        ];
        const LEFT: [&str; 3] = ["Calculator", "OneNote for Windows 10", "Paint 3D"];
        if step == "cut" {
            return;
        }
        if self.closed.is_some() || self.doing != Doing::Nothing || self.played > 3 {
            return;
        }
        match (self.played, step) {
            (0, _) => {
                let names = match step {
                    "left" => &LEFT[..],
                    _ => &TICKED[..],
                };
                let ticked = apps.iter().filter(|a| names.contains(&a.name()));
                let ticked = ticked.map(|a| a.package.full_name.clone());
                self.ticked = ticked.collect();
            }
            (_, "ticked") => return,
            (1, _) => self.ask(ctx, apps),
            (_, "question" | "left") => return,
            (2, _) => {
                let Some(q) = self.question.take() else {
                    return;
                };
                self.remove(ctx, q.all());
            }
            (3, "notback") => {
                let at = self.past.iter().find(|p| p.info.name == "Rain Radio");
                if let Some(p) = at.cloned() {
                    let family = p.info.family.unwrap_or_default();
                    self.put_back(ctx, p.at, p.info.name, &family);
                }
            }
            (3, "again") => {
                let list = List::new(&self.just, &self.past, &|_| false, &when, &icon_of);
                let mut rows = list.ids.iter().filter_map(|id| list.entry(*id));
                if let Some(row) = rows.find(|e| e.what == What::GoneAgain) {
                    self.table.list.sel.set(row.id);
                }
            }
            _ => {}
        }
        self.played += 1;
        ctx.request_repaint();
    }

    /// Only apps that are there and can go stay ticked.
    pub fn keep(&mut self, there: impl Fn(&str) -> bool) {
        self.ticked.retain(|name| there(name));
    }

    /// Whether an order can be given now.
    fn still(&self) -> bool {
        self.doing == Doing::Nothing
    }

    /// Whether the page may begin or say something by itself. Behind a question it does neither: a
    /// look would be in the way of the yes, and what is said would go unseen.
    fn by_itself(&self) -> bool {
        self.still() && self.question.is_none()
    }

    /// For tests: nothing is under way or waited for, and the journal was read.
    #[cfg(test)]
    pub fn at_rest(&self) -> bool {
        self.still() && self.looked && self.look_at.is_none()
    }

    /// For tests: a look at the journal begins now, whatever else is open.
    #[cfg(test)]
    pub fn look_now(&mut self, ctx: &egui::Context) {
        assert!(self.worker.start(ctx, Order::Look), "nothing is under way");
        self.doing = Doing::Looking;
    }

    /// What the list told of its boxes and keys: `rows` are the rows shown.
    pub fn list_said(&mut self, view: &View, out: &crate::list::Output) {
        if !self.still() && self.doing != Doing::Looking {
            return;
        }
        if let Some(row) = out.box_clicked.and_then(|id| view.row(id)) {
            self.note = None;
            self.tick(&[row], None);
        }
        if let Some(ids) = &out.space {
            let rows: Vec<&Row> = ids.iter().filter_map(|id| view.row(*id)).collect();
            self.note = None;
            self.tick(&rows, None);
        }
        let Some((command, ids)) = &out.command else {
            return;
        };
        let picked: Vec<&Row> = ids.iter().filter_map(|id| view.row(*id)).collect();
        // A heading that is selected means its group.
        let groups: BTreeSet<usize> = (picked.iter().map(|r| r.app.group as usize))
            .chain(ids.iter().copied().filter(|id| view.row(*id).is_none()))
            .collect();
        let whole = || {
            let rows = view.rows.iter();
            rows.filter(|r| groups.contains(&(r.app.group as usize)))
                .collect::<Vec<_>>()
        };
        let (rows, on) = match command {
            Command::Check => (picked, true),
            Command::Uncheck => (picked, false),
            Command::CheckGroup => (whole(), true),
            Command::UncheckGroup => (whole(), false),
            // Not in this list's menu, and copying is the list's own.
            Command::Copy
            | Command::ShowFiles
            | Command::Undo
            | Command::DeleteForGood
            | Command::CheckAll
            | Command::CheckKind
            | Command::UncheckAll
            | Command::UncheckKind
            | Command::SaveText => return,
        };
        self.note = None;
        self.tick(&rows, Some(on));
    }

    /// Ticks or unticks `rows`; without `on`, all that can be ticked unless they are already. An
    /// app that isn't from the Store, or may not be, or left it, is ticked only by itself.
    fn tick(&mut self, rows: &[&Row], on: Option<bool>) {
        let can: Vec<&&Row> = rows.iter().filter(|r| r.app.removable().is_ok()).collect();
        let alone = can.len() == 1 && rows.len() == 1;
        let takes = |r: &Row| alone || r.app.in_store();
        let name = |r: &Row| r.app.package.full_name.clone();
        let on = on.unwrap_or_else(|| {
            let mut all = can.iter().filter(|r| takes(r));
            !all.all(|r| self.ticked.contains(&name(r)))
        });
        if !on {
            for r in can {
                self.ticked.remove(&name(r));
            }
            return;
        }
        let mut left = 0;
        for r in can {
            if takes(r) {
                self.ticked.insert(name(r));
            } else if !self.ticked.contains(&name(r)) {
                left += 1;
            }
        }
        if left > 0 {
            self.note = Some(words::not_ticked(left));
        }
    }

    /// Takes in what the orders brought. Whether the list of apps is to be read again.
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        other: bool,
        icons: &dyn Fn(&App) -> Known,
    ) -> bool {
        self.go_on(ctx);
        if self.boxes(other)
            && !self.looked
            && self.by_itself()
            && self.may_look(ctx)
            && self.worker.start(ctx, Order::Look)
        {
            (self.looked, self.doing) = (true, Doing::Looking);
        }
        let again = std::mem::take(&mut self.again);
        let again = self.news(ctx, icons) || again;
        // Nobody need open the results to hear of a removal that was cut.
        if self.untold && !self.told && !self.results && self.note.is_none() && self.by_itself() {
            self.note = words::unfinished(&self.past, now());
            self.told = true;
        }
        again
    }

    /// Whether the journal can be looked at now; asked again later while another page is at work.
    fn may_look(&mut self, ctx: &egui::Context) -> bool {
        let Some(at) = self.look_at else { return true };
        if !self.time_and_place(ctx, at) {
            return false;
        }
        self.look_at = None;
        true
    }

    /// Whether it is time to try what waits until `at`, and the place is free. Else the window comes
    /// back to it by itself.
    fn time_and_place(&mut self, ctx: &egui::Context, at: Instant) -> bool {
        let left = at.saturating_duration_since(Instant::now());
        let go = left.is_zero() && (self.free)();
        if !go {
            ctx.request_repaint_after(if left.is_zero() { AGAIN } else { left });
        }
        go
    }

    /// The order that waits for another page: tried again once that is done, or given up.
    fn go_on(&mut self, ctx: &egui::Context) {
        let Some(given) = &self.given else { return };
        let Some(at) = given.again else { return };
        let late = given.since.elapsed() >= self.patience;
        let gives_up = match (&given.order, &self.doing) {
            (Order::Remove(_), _) if late => Some(words::removal_failed(&Failure::Busy)),
            (Order::PutBack(_), Doing::PuttingBack(name, left)) if late => {
                let why = NotBack::Order(Failure::Busy);
                Some(words::not_back(name, *left, &why))
            }
            _ => None,
        };
        if gives_up.is_some() {
            (self.note, self.given, self.doing) = (gives_up, None, Doing::Nothing);
            return;
        }
        if self.time_and_place(ctx, at)
            && let Some(given) = &mut self.given
        {
            given.again = None;
            self.worker.start(ctx, given.order.clone());
        }
    }

    /// Gives an order, and keeps it until it was carried out. False while one is under way.
    fn give(&mut self, ctx: &egui::Context, order: Order, doing: Doing) -> bool {
        if self.closed.is_some() || !self.worker.start(ctx, order.clone()) {
            return false;
        }
        self.given = Some(Given {
            order,
            since: Instant::now(),
            again: None,
        });
        (self.note, self.doing) = (None, doing);
        true
    }

    /// Takes in what came of the order under way. Whether the list of apps is to be read again.
    fn news(&mut self, ctx: &egui::Context, icons: &dyn Fn(&App) -> Known) -> bool {
        let Some(news) = self.worker.news() else {
            return false;
        };
        let busy = matches!(
            news,
            News::Asked(Err(Failure::Busy))
                | News::Removed(_, Err(Failure::Busy), _)
                | News::PutBack(Err(NotBack::Order(Failure::Busy)), _)
        );
        // Nothing was done: it is kept, and what it is about stays as it is.
        if busy && let Some(given) = &mut self.given {
            given.again = Some(Instant::now() + AGAIN);
            ctx.request_repaint_after(AGAIN);
            return false;
        }
        let did = std::mem::take(&mut self.doing);
        if !matches!(news, News::Looked(_)) {
            self.given = None;
        }
        match news {
            News::Looked(past) => self.take(ctx, past),
            News::Asked(Ok(asked)) => {
                let with = |a: Asked| {
                    let icon = icons(&a.app);
                    (a, icon)
                };
                self.question = Some(Question::new(asked.into_iter().map(with).collect()));
            }
            News::Asked(Err(why)) => {
                self.note = Some(format!("Nothing was removed. {}", words::failure(&why)));
            }
            News::Removed(asked, fates, past) => {
                match fates {
                    Ok(fates) => {
                        self.took(asked, fates, icons);
                        (self.results, self.told) = (true, true);
                    }
                    Err(why) => self.note = Some(words::removal_failed(&why)),
                }
                self.take(ctx, past);
                return true;
            }
            News::PutBack(done, past) => {
                if let (Err(why), Doing::PuttingBack(name, left)) = (done, did) {
                    self.note = Some(words::not_back(&name, left, &why));
                }
                self.take(ctx, past);
                return true;
            }
        }
        false
    }

    /// The journal as it is now; what it said before stays when it can't be read. While another page
    /// is at work it is looked at again later, without a word: nobody asked for it.
    fn take(&mut self, ctx: &egui::Context, past: Result<Vec<Past>, Failure>) {
        match past {
            Ok(past) => (self.past, self.untold) = (past, true),
            Err(Failure::Busy) => {
                (self.looked, self.look_at) = (false, Some(Instant::now() + AGAIN));
                ctx.request_repaint_after(AGAIN);
            }
            Err(why) if self.note.is_none() => {
                let why = words::failure(&why);
                self.note = Some(format!("Earlier removals can't be shown. {why}"));
            }
            Err(_) => {}
        }
        self.table.changed();
    }

    /// What became of each app: one that is gone isn't ticked any more, one that stayed is.
    fn took(&mut self, asked: Vec<Asked>, fates: Vec<Fate>, icons: &dyn Fn(&App) -> Known) {
        let time = now();
        let one = |(a, fate): (Asked, Fate)| Just {
            full_name: a.app.package.full_name.clone(),
            name: a.app.name().to_owned(),
            version: a.app.version(),
            icon: icons(&a.app),
            back: a.goes.ok().map(|s| s.back),
            family: family(&a.app),
            fate,
            time,
        };
        self.just = asked.into_iter().zip(fates).map(one).collect();
        for j in &self.just {
            if !matches!(j.fate, Fate::Stays(_)) {
                self.ticked.remove(&j.full_name);
            }
        }
        self.table = table::State::default();
    }

    /// Asks what would happen to the ticked apps of `apps`.
    fn ask(&mut self, ctx: &egui::Context, apps: &[App]) {
        let ticked = apps
            .iter()
            .filter(|a| self.ticked.contains(&a.package.full_name) && a.removable().is_ok());
        let ticked: Vec<App> = ticked.cloned().collect();
        let n = ticked.len();
        if n > 0 {
            self.give(ctx, Order::Ask(ticked), Doing::Asking(n));
        }
    }

    /// The question over the window, and what its answer starts.
    pub fn question(&mut self, ui: &Ui) {
        let Some(q) = &mut self.question else { return };
        match question::show(ui, q) {
            None => return,
            Some(Answer::Look(page)) => return (self.open)(&page),
            Some(Answer::Cancel) => {}
            // A yes that can't be carried out now isn't lost: the question stays for it.
            Some(Answer::Remove(agreed)) => {
                if !self.remove(ui.ctx(), agreed) {
                    return;
                }
            }
        }
        self.question = None;
    }

    /// Removes the apps the person said yes to. False when it wasn't taken: another order is under way.
    fn remove(&mut self, ctx: &egui::Context, agreed: Vec<Asked>) -> bool {
        let n = agreed.len();
        n == 0 || self.give(ctx, Order::Remove(agreed), Doing::Removing(n))
    }

    /// Tries to put the app `name` of `family` back.
    fn put_back(&mut self, ctx: &egui::Context, at: At, name: String, family: &str) {
        let (package, by) = family.rsplit_once('_').unwrap_or_default();
        let left = left_store(package, by);
        self.give(ctx, Order::PutBack(at), Doing::PuttingBack(name, left));
    }

    /// What is under way, in words.
    fn at_work(&self) -> Option<String> {
        if let Some(given) = &self.given
            && given.again.is_some()
        {
            let words = match given.order {
                Order::Remove(_) | Order::PutBack(_) => words::WAITS_SHORTLY,
                Order::Ask(_) | Order::Look => words::WAITS,
            };
            return Some(words.to_owned());
        }
        Some(match &self.doing {
            Doing::Nothing | Doing::Looking => return None,
            Doing::Asking(n) => format!("Looking at {} again...", apps_text(*n)),
            Doing::Removing(n) => format!(
                "Removing {}... A large one can take a minute. You can go to other pages meanwhile; \
                 the result is here afterwards.",
                apps_text(*n)
            ),
            Doing::PuttingBack(name, _) => format!("Putting {name} back..."),
        })
    }

    /// The part of the page under the list: a line, and the buttons.
    /// `other`: whose apps these are, when they aren't the person's own.
    pub fn below(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        view: &View,
        apps: &[App],
        size: &dyn Fn(&App) -> Size,
        other: Option<String>,
    ) {
        let closed = self.closed.map(|why| words::closed(why).to_owned());
        let can = self.boxes(other.is_some()) && self.still();
        let mut right = r.max.x - 16.0;
        let on = can && !self.ticked.is_empty();
        let ctx = ui.ctx().clone();
        if button(ui, r, &mut right, "remove", words::REMOVE, true, on) {
            self.ask(&ctx, apps);
        }
        let known = !self.just.is_empty() || !self.past.is_empty();
        if known
            && button(
                ui,
                r,
                &mut right,
                "results",
                "Removed apps",
                false,
                self.still(),
            )
        {
            (self.results, self.told, self.note) = (true, true, None);
            // What Windows hadn't said before, and what came or went since, is read again.
            (self.looked, self.again) = (false, true);
        }
        let said = other
            .or(closed)
            .or_else(|| self.at_work())
            .or_else(|| self.note.clone())
            .unwrap_or_else(|| match self.ticked.len() {
                0 => words::HINT.to_owned(),
                n => {
                    let of = |a: &&App| self.ticked.contains(&a.package.full_name);
                    let sizes = apps.iter().filter(of).map(size);
                    let (mut bytes, mut all) = (0u64, true);
                    for size in sizes {
                        bytes += size.bytes().unwrap_or(0);
                        all &= !matches!(size, Size::Measuring | Size::Unknown);
                    }
                    let shown = view.rows.iter();
                    let shown = shown.filter(|r| of(&&r.app));
                    words::ticked(n, bytes, all, n.saturating_sub(shown.count()))
                }
            });
        lines(ui, r, right, &said);
    }

    /// The results, in place of the list. `there`: the family names of the apps there are now.
    pub fn results(&mut self, ui: &mut Ui, r: Rect, there: &dyn Fn(&str) -> bool) {
        let t = theme::get();
        let list = List::new(&self.just, &self.past, there, &when, &icon_of);
        heading(ui, r, "Removed apps", "");
        line(ui, r.min + vec2(16.0, 38.0), &list.summary(), t.text_dim);
        let frame = Rect::from_min_max(
            r.min + vec2(16.0, 62.0),
            pos2(r.max.x - 16.0, r.max.y - UNDER),
        );
        w::frame(ui, frame);
        let table = Table {
            id: Id::unique("debloat-removed"),
            label: "Removed apps",
            area: frame.shrink(1.0),
            head_h: 25.0,
            row_h: 20.0,
            cols: &COLS,
            ids: &list.ids,
            levels: &list.levels,
            message: list.is_empty().then_some("No app was removed yet."),
            menu: &[Command::Copy],
            take_keys: false,
            dev: "debloat-removed",
        };
        table::show(ui, &table, &list, &mut self.table);

        let picked = self.table.list.sel.ids_in(&list.ids);
        if picked != self.picked {
            (self.picked, self.note) = (picked.clone(), None);
        }
        let picked: Vec<_> = picked.iter().filter_map(|id| list.entry(*id)).collect();
        let one = match picked[..] {
            [one] => Some(one),
            _ => None,
        };
        let ctx = ui.ctx().clone();
        let mut right = r.max.x - 16.0;
        if button(ui, r, &mut right, "back", "Back to the apps", false, true) {
            (self.results, self.note, self.again) = (false, None, true);
        }
        let page = one.and_then(|e| e.store_page());
        let can = self.closed.is_none() && self.still();
        if button(
            ui,
            r,
            &mut right,
            "store",
            words::OPEN_STORE,
            false,
            page.is_some(),
        ) && let Some(page) = page
        {
            (self.open)(&page);
        }
        let to = one.filter(|e| can && e.can_return());
        let at: Option<At> = to.and_then(|e| e.at);
        if button(ui, r, &mut right, "return", "Put back", false, at.is_some())
            && let (Some(e), Some(at)) = (to, at)
        {
            self.put_back(&ctx, at, e.name.clone(), &e.family);
        }
        let said = self
            .at_work()
            .or_else(|| self.note.clone())
            .or_else(|| one.map(|e| e.sentence()))
            .or_else(|| self.look_at.map(|_| words::LOOK_WAITS.to_owned()))
            .unwrap_or_else(|| "Select one app to see whether it can come back.".to_owned());
        lines(ui, r, right, &said);
    }
}

/// From the list's frame to the page's lower edge.
pub const UNDER: f32 = 76.0;

/// A button under the list, left of `right`, which moves on to its left.
fn button(
    ui: &Ui,
    r: Rect,
    right: &mut f32,
    id: &str,
    label: &str,
    primary: bool,
    on: bool,
) -> bool {
    let size = vec2(126.0, 30.0);
    let at = Rect::from_min_size(pos2(*right - size.x, r.max.y - UNDER + 10.0), size);
    *right = at.min.x - 8.0;
    press(
        ui,
        at,
        Id::unique(("debloat-button", id)),
        label,
        primary,
        on,
    )
}

/// `words` left of the buttons, in as many lines as they need.
fn lines(ui: &mut Ui, r: Rect, right: f32, words: &str) {
    let t = theme::get();
    let left = r.min.x + 16.0;
    let top = r.max.y - UNDER + 8.0;
    let all = wrap(ui, words, right - 8.0 - left);
    for (n, l) in all.iter().enumerate() {
        let at = pos2(left, top + 16.0 * n as f32);
        crate::text::draw(ui, at, l, crate::text::UI, t.text_dim, t.content_bg);
    }
    let size = vec2(right - 8.0 - left, 16.0 * all.len() as f32);
    let id = Id::unique("debloat-said");
    crate::pages::dialog::paragraph(ui, id, Rect::from_min_size(pos2(left, top), size), words);
    // Said by a screen reader as it changes, wherever the keys are.
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_live(egui::accesskit::Live::Polite));
}

/// Now, in milliseconds since 1970.
fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |t| t.as_millis() as u64)
}

/// "2026-12-23 21:40", in this PC's time.
fn when(ms: u64) -> String {
    #[cfg(windows)]
    {
        use mcl_sysinfo::os::OsSystem;
        let at = i64::try_from(ms / 1000).ok();
        let at = at.and_then(|s| crate::win32::OsWin.local(s));
        at.map(|t| t.text()).unwrap_or_default()
    }
    #[cfg(not(windows))]
    {
        let _ = ms;
        String::new()
    }
}

/// The icon of an app removed earlier: its own while Windows still has its files, else our drawing.
fn icon_of(p: &Past) -> Known {
    let made_up = demo::icon(&p.info.name);
    Known {
        name: p.info.name.clone(),
        kind: Kind::App,
        package: made_up.is_none().then(|| p.full_name.clone()),
        display_icon: made_up,
        ..Known::default()
    }
}
