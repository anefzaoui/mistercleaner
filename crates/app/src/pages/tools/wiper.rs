//! Tools > Drive Wiper (#28): what to wipe, how often, the drives, and what a wipe can't do. The
//! button is off until wiping was tried on test machines; wiping a whole drive isn't there at all,
//! and the page says both.
//!
//! The drives are read when the page opens and with F5, on a thread of its own. Not each time the
//! window is used again, as Startup's list is: the drives are asked, and one may be asleep.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_wiper::Fault;
use mcl_wiper::drives::Drive;
use mcl_wiper::fill::{End, Report, Step};
use mcl_wiper::plan::{LIMITS, NoPlan, Plan, Times, What, plan};
use mcl_wiper::tidy::Left;

use crate::abilities::WIPE_FREE_SPACE;
use crate::appicons::{Known, Stock};
use crate::list::{Command, SortKey, focus_mark, keyboard_in_use};
use crate::pages::custom::size_text;
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::pages::{bottom_bar, heading};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};
use crate::tools::wiper::{self as work, Job, NoStart, Now};
use crate::widgets as w;

// "Wipe" is drawn off, and starts nothing. Whoever tried it on test machines and sets the constant
// takes this line out; the rest is behind the constant already (`start` in tools/wiper.rs asks it).
const _: () = assert!(!WIPE_FREE_SPACE, "not tried on a test machine yet");

const COLS: [Col; 7] = [
    // The boxes.
    Col::new("", 0.0),
    Col {
        icon: true,
        ..Col::new("Drive", 170.0)
    },
    Col::new("Kind", 100.0),
    Col {
        right: true,
        ..Col::new("Free", 60.0)
    },
    Col {
        right: true,
        ..Col::new("Size", 60.0)
    },
    Col::new("Used", 40.0),
    Col {
        fill: true,
        ..Col::new("What happens", 300.0)
    },
];

/// Under the title.
const ABOUT: &str =
    "Writes over the space of files you deleted, so that less of them can be recovered.";

/// Why the button is off.
const OFF: &str = "Not available yet: wiping can't be undone, so it comes once it was tried on \
                   test machines.";

/// From the page's left edge to its content.
const LEFT: f32 = 16.0;
const LINE: f32 = 14.0;

struct Item {
    id: usize,
    drive: Drive,
    icon: Known,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    what: What,
    times: Times,
    table: table::State,
    items: Vec<Item>,
    /// Each drive's number for the list, by its volume's own name: a new reading keeps it.
    numbers: HashMap<String, usize>,
    /// The ticked drives' numbers.
    ticks: HashSet<usize>,
    reading: Option<Reading<Vec<Drive>, ()>>,
    /// How the last reading stands; none before the first.
    stands: Option<Stands>,
    /// The last frame the page was drawn in.
    seen: Option<u64>,
    /// The question that is open, and how far its words are scrolled.
    asking: Option<(Plan, Vec<String>)>,
    scroll: f32,
    /// The wipe that runs, or that ran last.
    job: Option<Job>,
    /// Why the last one didn't start.
    refused: Option<NoStart>,
}

impl State {
    fn rows(&mut self, drives: Vec<Drive>) {
        self.items = drives
            .into_iter()
            .map(|drive| {
                let next = self.numbers.len();
                let id = *self.numbers.entry(drive.volume.clone()).or_insert(next);
                // Windows' icon for the kind of drive, as every list of drives shows it: one of the
                // drive's own would come from its folder, whose autorun.inf can point anywhere.
                let stock = if drive.removable {
                    Stock::DriveRemovable
                } else {
                    Stock::DriveFixed
                };
                let icon = Known {
                    name: drive.name(),
                    stock: Some(stock),
                    ..Known::default()
                };
                Item { id, drive, icon }
            })
            .collect();
        self.table.changed();
    }

    fn running(&self) -> Option<Now> {
        let now = self.job.as_ref()?.now();
        (!now.ended).then_some(now)
    }

    /// Starts a reading when one is due, and takes in what the running one has told.
    fn update(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let asked = ui.input(|i| i.key_pressed(Key::F5)) && self.asking.is_none();
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        self.seen = Some(frame);
        // A wipe is left alone: its drive has enough to do.
        if (opened || asked) && self.reading.is_none() && self.running().is_none() {
            self.start_reading(ui.ctx());
        }
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        for n in news {
            if let News::Rows(drives) = n {
                self.rows(drives);
            }
        }
        self.stands = Some(stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        } else {
            self.reading = None;
        }
    }

    fn start_reading(&mut self, ctx: &egui::Context) {
        if let Some(which) = demo::asked_for() {
            self.made_up(&which);
            return;
        }
        let ctx = ctx.clone();
        self.reading = Reading::start(&THREADS, Instant::now(), read, move || {
            ctx.request_repaint();
        });
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
    }

    /// The state `MCL_TOOLS_DEMO` asks for, with drives that don't exist.
    fn made_up(&mut self, which: &str) {
        let mut drives = work::made_up_drives();
        self.stands = Some(match which {
            "reading" => Stands::Reading,
            "late" => Stands::Late,
            "failed" => Stands::Failed,
            _ => Stands::Done,
        });
        if ["none", "reading", "failed"].contains(&which) {
            drives.clear();
        }
        self.rows(drives);
        if which == "whole" {
            self.what = What::WholeDrive;
        }
        let shown = [
            "ticked", "ask", "running", "stopping", "done", "stopped", "pulled",
        ];
        if !shown.contains(&which) {
            return;
        }
        self.times = Times::Three;
        self.ticks = self.items[1..3].iter().map(|i| i.id).collect();
        let Ok(plan) = self.plan() else { return };
        if which == "ask" {
            let words = question(&plan);
            self.asking = Some((plan, words));
        } else if which != "ticked" {
            let now = made_up_now(which, &plan);
            self.job = Some(Job::made_up(plan, now));
        }
    }

    fn item(&self, id: usize) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn can_tick(&self, id: usize) -> bool {
        self.what == What::FreeSpace && self.item(id).is_some_and(|i| i.drive.free_space().is_ok())
    }

    /// The numbers of the drives that can be ticked.
    fn tickable(&self) -> Vec<usize> {
        let ids = self.items.iter().map(|i| i.id);
        ids.filter(|id| self.can_tick(*id)).collect()
    }

    fn set(&mut self, ids: &[usize], on: bool) {
        self.changed();
        for id in ids.iter().copied() {
            if !self.can_tick(id) {
                continue;
            }
            if on {
                self.ticks.insert(id);
            } else {
                self.ticks.remove(&id);
            }
        }
    }

    /// Something else was picked: how the last wipe ended makes room for what a wipe can't do.
    fn changed(&mut self) {
        if self.running().is_none() {
            (self.job, self.refused) = (None, None);
        }
        self.table.changed();
    }

    /// Ticks `ids`, or unticks them when all of them that can be are.
    fn toggle(&mut self, ids: &[usize]) {
        let all = ids.iter().filter(|id| self.can_tick(**id));
        let on = !all.clone().all(|id| self.ticks.contains(id));
        self.set(ids, on);
    }

    fn plan(&self) -> Result<Plan, NoPlan> {
        let ticked: Vec<&Drive> = self
            .items
            .iter()
            .filter(|i| self.ticked(i.id))
            .map(|i| &i.drive)
            .collect();
        plan(self.what, self.times, &ticked)
    }

    /// Said in place of the rows when there are none.
    fn message(&self) -> Option<&'static str> {
        if !self.items.is_empty() {
            return None;
        }
        Some(match self.stands {
            None | Some(Stands::Reading) => "Reading this PC's drives…",
            Some(Stands::Late) => "The drives didn't answer in time. Press F5 to try again.",
            Some(Stands::Failed) => "The drives couldn't be read. Press F5 to try again.",
            Some(Stands::Done) => "No drive was found.",
        })
    }

    /// What would happen to a drive.
    fn happens(&self, d: &Drive) -> String {
        if self.what == What::WholeDrive {
            return d.never().map_or("Not there yet", |n| n.text()).into();
        }
        match d.free_space() {
            Err(why) => why.text().into(),
            Ok(fill) => {
                let once = match d.kind.once() {
                    Some(_) if self.times != Times::One => "Once only: ",
                    _ => "",
                };
                let (fill, keep) = (size_text(fill), size_text(d.reserve()));
                format!("{once}{fill} written over, {keep} kept free")
            }
        }
    }
}

/// The reading itself, on its own thread.
fn read(tell: &dyn Fn(News<Vec<Drive>, ()>) -> bool) {
    #[cfg(windows)]
    {
        let mut any = false;
        let read = crate::win32::wiper::drives(&mut |drives| {
            any = true;
            tell(News::Rows(drives.to_vec()))
        });
        if read.is_err() {
            // Ends the reading as failed; it is caught and logged there.
            panic!("Windows gave no list of volumes");
        }
        if !any {
            tell(News::Rows(Vec::new()));
        }
    }
    // Only Windows has these drives.
    #[cfg(not(windows))]
    tell(News::Rows(Vec::new()));
}

impl Rows for State {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(Item { drive: d, .. }) = self.item(id) else {
            return String::new();
        };
        let size = |n| {
            if d.total > 0 {
                size_text(n)
            } else {
                String::new()
            }
        };
        match col {
            1 => d.name(),
            2 => d.kind.label().into(),
            3 => size(d.free),
            4 => size(d.total),
            5 => d
                .used()
                .map(|u| format!("{:.0} %", u * 100.0))
                .unwrap_or_default(),
            6 => self.happens(d),
            _ => String::new(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(Item { drive: d, .. }) = self.item(id) else {
            return SortKey::Missing;
        };
        match col {
            3 | 4 if d.total == 0 => SortKey::Missing,
            3 => SortKey::Num(d.free as f64),
            4 => SortKey::Num(d.total as f64),
            5 => d
                .used()
                .map_or(SortKey::Missing, |u| SortKey::Num(f64::from(u))),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(Item { drive: d, .. }) = self.item(id) else {
            return String::new();
        };
        let mut s = format!("{}, {}", d.name(), d.kind.label());
        if let Some(used) = d.used() {
            let (free, total) = (size_text(d.free), size_text(d.total));
            s += &format!(", {free} free of {total}, {:.0} % used", used * 100.0);
        }
        s + ", " + &self.happens(d)
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.item(id).map(|i| &i.icon)
    }

    fn boxes(&self) -> Option<bool> {
        let all = self.tickable();
        Some(!all.is_empty() && all.iter().all(|id| self.ticks.contains(id)))
    }

    fn all_box(&self) -> bool {
        !self.tickable().is_empty()
    }

    fn has_box(&self, id: usize) -> bool {
        self.can_tick(id)
    }

    fn ticked(&self, id: usize) -> bool {
        self.can_tick(id) && self.ticks.contains(&id)
    }

    fn share(&self, id: usize, col: usize) -> Option<f32> {
        (col == 5).then(|| self.item(id)?.drive.used()).flatten()
    }

    fn dim(&self, id: usize) -> bool {
        !self.can_tick(id)
    }
}

/// What the question before the start says.
fn question(plan: &Plan) -> Vec<String> {
    let mut words = Vec::new();
    for p in &plan.parts {
        let fill = size_text(p.fill);
        let over = match p.times {
            _ if p.once.is_some() => format!(
                "{fill} of free space is written over once only, as {}",
                p.once.unwrap_or_default()
            ),
            1 => format!("{fill} of free space is written over once"),
            n => format!(
                "{fill} of free space is written over {n} times, {} in all",
                size_text(p.writes())
            ),
        };
        words.push(format!(
            "{}: {over}. {} stays free for Windows and isn't written over.",
            p.drive.name(),
            size_text(p.reserve)
        ));
    }
    for (d, why) in &plan.left_out {
        words.push(format!("Left out: {}. {}.", d.name(), why.text()));
    }
    words.push(
        "You may lose your restore points: the drive gets nearly full, and Windows may then delete \
         all the restore points and earlier versions of files that are kept on it. Nothing brings \
         them back."
            .into(),
    );
    words.push(
        "This can't be undone. On a hard disk, what you deleted from the space that is written \
         over can't be recovered any more. On any other drive, and in the room that stays free, \
         some of it may stay."
            .into(),
    );
    words.push(
        "The files you have stay. Mister Cleaner fills the free space with files of its own, in a \
         folder named \"Mister Cleaner wipe\", and removes them at the end. If the PC goes off \
         meanwhile, it removes them at its next start."
            .into(),
    );
    words.push(
        "It can take hours, and the drive is nearly full and slow meanwhile. You can stop it at \
         any time."
            .into(),
    );
    words.push("What it can't do:".into());
    words.extend(LIMITS.map(String::from));
    words
}

/// How a wipe that runs stands, in words.
fn progress(plan: &Plan, now: &Now) -> String {
    let Some(part) = plan.parts.get(now.part) else {
        return String::new();
    };
    if now.stopping {
        return format!("{}: stopping, and removing the files…", part.drive.name());
    }
    let Step {
        time,
        times,
        done,
        all,
    } = now.step;
    let mut s = part.drive.name();
    if plan.parts.len() > 1 {
        s += &format!(", drive {} of {}", now.part + 1, plan.parts.len());
    }
    if times > 1 {
        s += &format!(", time {time} of {times}");
    }
    format!("{s}: {} of {} written", size_text(done), size_text(all))
}

/// How a wipe of one drive ended, in words.
fn result(name: &str, times: u32, report: Option<&Report>) -> String {
    let Some(r) = report else {
        return format!("{name}: not begun.");
    };
    let once = |n: u64| format!("{} was written over once", size_text(n));
    let what = match r.end {
        End::Done if times == 1 => format!("{}.", once(r.reached)),
        End::Done if r.finished == r.reached => {
            format!("{} was written over {times} times.", size_text(r.finished))
        }
        End::Done => format!(
            "{} was written over {times} times, {} fewer times, as Windows needed the room.",
            size_text(r.finished),
            size_text(r.reached - r.finished)
        ),
        End::Stopped if r.reached == 0 => "stopped before anything was written over.".into(),
        End::Stopped => format!("stopped. {} at least.", once(r.reached)),
        End::NoRoom => "there was too little free space, so nothing was written over.".into(),
        End::NoNote => "not begun: Mister Cleaner couldn't save what it needs to tidy up after a \
                        power cut."
            .into(),
        End::Failed(f) => {
            let why: String = match f {
                Fault::Gone => "the drive didn't answer any more, or was pulled out".into(),
                Fault::Refused => "Windows didn't allow writing to it".into(),
                Fault::Full => "the drive is full".into(),
                Fault::InUse => "another program uses its files".into(),
                Fault::Exists | Fault::Link => "something else is in its folder's place".into(),
                Fault::Other(code) => format!("Windows' error {code}"),
            };
            if r.reached == 0 {
                format!("failed: {why}. Nothing was written over.")
            } else {
                format!("failed: {why}. {} at least before that.", once(r.reached))
            }
        }
    };
    let left = match r.left {
        None => "",
        Some(Left::Others(_)) => {
            " Its folder stays: something that isn't Mister Cleaner's is in it."
        }
        Some(Left::Fault(_)) => {
            " Its files couldn't all be removed: Mister Cleaner tries again at its next start."
        }
    };
    format!("{name}: {what}{left}")
}

/// Draws the page in `r`, right of the section's list of pages.
pub fn wiper(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let c = theme::get();
    px_rect(ui, r, c.content_bg);
    heading(ui, r, "Drive Wiper", "");
    said(
        ui,
        "about",
        pos2(r.left() + LEFT, r.top() + 38.0),
        ABOUT,
        UI,
    );

    // What it is doing or has done keeps the choices as they are.
    let running = st.running();
    let free = running.is_none();
    if let Some(what) = choice(
        ui,
        r,
        62.0,
        "What to wipe",
        &What::ALL,
        st.what,
        free,
        What::label,
    ) {
        st.what = what;
        st.changed();
    }
    let often = "Write over it";
    if let Some(n) = choice(
        ui,
        r,
        92.0,
        often,
        &Times::ALL,
        st.times,
        free,
        Times::label,
    ) {
        st.times = n;
        st.changed();
    }

    // Under the table: what a wipe can't do, or how it goes; from the bottom up, as high as it is.
    let wide = r.width() - 2.0 * LEFT;
    let bar = bottom_bar(ui, r);
    let below: Vec<(Vec<String>, Style)> = paragraphs(st, running.as_ref())
        .into_iter()
        .map(|(p, style)| (wrap(ui, &p, wide), style))
        .collect();
    let height: f32 = below.iter().map(|(p, _)| p.len() as f32 * LINE + 3.0).sum();
    // The bar of a wipe that runs.
    let gauge = if running.is_some() { 18.0 } else { 0.0 };
    let top = bar.top() - height - gauge - 4.0;

    let frame = Rect::from_min_max(
        pos2(r.left() + LEFT, r.top() + 124.0),
        pos2(r.right() - LEFT, top - 8.0),
    );
    w::frame(ui, frame);
    let ids: Vec<usize> = st.items.iter().map(|i| i.id).collect();
    let table = Table {
        id: Id::unique("tools-wiper"),
        label: "Drives",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &ids,
        levels: &[],
        message: st.message(),
        menu: &[Command::Check, Command::Uncheck, Command::Copy],
        take_keys: false,
        dev: "wiper",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.table);
    let out = table::show(ui, &table, st, &mut own);
    let all = own.all_clicked;
    st.table = own;
    if free {
        if all {
            let ids = st.tickable();
            st.toggle(&ids);
        }
        if let Some(id) = out.box_clicked {
            st.toggle(&[id]);
        }
        if let Some(ids) = &out.space {
            st.toggle(ids);
        }
        match &out.command {
            Some((Command::Check, ids)) => st.set(ids, true),
            Some((Command::Uncheck, ids)) => st.set(ids, false),
            _ => {}
        }
    }

    let mut y = top;
    if let Some(now) = &running {
        let track = Rect::from_min_size(pos2(r.left() + LEFT, y), vec2(wide, 10.0));
        let share = now.step.done as f64 / now.step.all.max(1) as f64;
        px_rect(ui, track, c.progress_track);
        let done = vec2((wide * share.clamp(0.0, 1.0) as f32).round(), 10.0);
        px_rect(ui, Rect::from_min_size(track.min, done), c.progress);
        y += gauge;
    }
    for (n, (lines, style)) in below.iter().enumerate() {
        let at = Rect::from_min_size(
            pos2(r.left() + LEFT, y),
            vec2(wide, lines.len() as f32 * LINE),
        );
        dialog::paragraph(ui, Id::unique(("wiper-below", n)), at, &lines.join(" "));
        for line in lines {
            text::draw(
                ui,
                pos2(at.left(), y),
                line,
                *style,
                c.panel_text,
                c.content_bg,
            );
            y += LINE;
        }
        y += 3.0;
    }

    // The button, and left of it why it is off or what it would do.
    let button = Rect::from_min_size(
        pos2(bar.right() - 136.0, bar.top() + 6.0),
        vec2(120.0, 30.0),
    );
    let planned = st.plan();
    let words = match (&running, st.refused, &planned) {
        (Some(_), ..) => "Stop removes the files it has written.".to_owned(),
        (None, Some(NoStart::NoPlace), _) => {
            "Not started: Mister Cleaner has no folder for its data in this run.".into()
        }
        (None, Some(NoStart::NoThread), _) => "Not started: Windows gave it no thread.".into(),
        (None, Some(NoStart::Off), _) => OFF.into(),
        _ if !WIPE_FREE_SPACE => OFF.into(),
        (None, None, Err(why)) => why.text().into(),
        (None, None, Ok(p)) => format!("{} would be written in all.", size_text(p.writes())),
    };
    let room = button.left() - r.left() - 2.0 * LEFT;
    for (i, line) in wrap(ui, &words, room).iter().enumerate() {
        let at = pos2(r.left() + LEFT, bar.top() + 8.0 + LINE * i as f32);
        said(ui, ("why", i), at, line, UI);
    }
    if let Some(now) = &running {
        if w::button(ui, button, "Stop", true, !now.stopping).clicked()
            && let Some(job) = &st.job
        {
            job.stop();
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    } else {
        let on = WIPE_FREE_SPACE && planned.is_ok();
        if w::button(ui, button, "Wipe", true, on).clicked()
            && let Ok(plan) = planned
        {
            let words = question(&plan);
            (st.asking, st.scroll, st.refused) = (Some((plan, words)), 0.0, None);
        }
    }
    ask(ui, st);
}

/// The question, while it is open.
fn ask(ui: &Ui, st: &mut State) {
    let Some((plan, words)) = &st.asking else {
        return;
    };
    let title = match &plan.parts[..] {
        [one] => format!("Wipe the free space of {}?", one.drive.name()),
        all => format!("Wipe the free space of {} drives?", all.len()),
    };
    let d = Dialog {
        id: Id::unique("wiper-question"),
        title: &title,
        description: &words.join("\n"),
        button: "Wipe free space",
        on: WIPE_FREE_SPACE,
    };
    let pressed = dialog::show(ui, &d, &mut st.scroll, &mut Plain(words));
    if pressed.is_none() {
        return;
    }
    let plan = st.asking.take().map(|(plan, _)| plan);
    if let (Some(Pressed::Do), Some(plan)) = (pressed, plan) {
        let ctx = ui.ctx().clone();
        match work::start(plan, move || ctx.request_repaint()) {
            Ok(job) => st.job = Some(job),
            Err(why) => st.refused = Some(why),
        }
    }
}

/// What stands under the table.
fn paragraphs(st: &State, running: Option<&Now>) -> Vec<(String, Style)> {
    let mut all = Vec::new();
    if let Some(left) = work::still_there() {
        all.push((left, UI_BOLD));
    }
    if !st.items.is_empty() && matches!(st.stands, Some(Stands::Late | Stands::Failed)) {
        let some = "Not every drive answered, so one may be missing here. Press F5 to try again.";
        all.push((some.into(), UI_BOLD));
    }
    if let (Some(job), Some(now)) = (&st.job, running) {
        all.push((progress(&job.plan, now), UI_BOLD));
        return all;
    }
    if let Some(job) = &st.job {
        let now = job.now();
        for (i, p) in job.plan.parts.iter().enumerate() {
            let report = now.done.get(i).and_then(Option::as_ref);
            all.push((result(&p.drive.name(), p.times, report), UI_BOLD));
        }
        return all;
    }
    let title = match st.what {
        What::FreeSpace => "What wiping free space can't do",
        What::WholeDrive => {
            all.push((
                "Wiping a whole drive isn't there yet. It will never be offered for a drive this \
                 PC works with: the list says why."
                    .into(),
                UI,
            ));
            return all;
        }
    };
    all.push((title.into(), UI_BOLD));
    all.extend(LIMITS.map(|l| (l.to_owned(), UI)));
    all
}

/// A line of text, for screen readers too.
fn said(ui: &Ui, id: impl std::hash::Hash, at: egui::Pos2, s: &str, style: Style) {
    let c = theme::get();
    let r = text::draw(ui, at, s, style, c.panel_text, c.content_bg);
    dialog::paragraph(ui, Id::unique(("wiper", id)), r, s);
}

/// A choice of a few: its label, and a joined button for each, as Options' theme. The one just
/// picked.
#[allow(clippy::too_many_arguments)]
fn choice<T: Copy + PartialEq>(
    ui: &Ui,
    r: Rect,
    y: f32,
    label: &str,
    all: &[T],
    mut now: T,
    on: bool,
    name: fn(T) -> &'static str,
) -> Option<T> {
    const W: f32 = 116.0;
    let t = theme::get();
    let mut picked = None;
    text::draw(
        ui,
        pos2(r.left() + LEFT, r.top() + y + 6.0),
        label,
        UI_BOLD,
        t.text,
        t.content_bg,
    );
    for (i, one) in all.iter().enumerate() {
        // Each button's left border is the right one of the button before.
        let at = pos2(r.left() + 120.0 + (W - 1.0) * i as f32, r.top() + y);
        let cell = Rect::from_min_size(at, vec2(W, 24.0));
        let sense = if on { Sense::click() } else { Sense::hover() };
        let resp = ui.interact(cell, Id::unique(("wiper", label, i)), sense);
        if resp.clicked() {
            now = *one;
            picked = Some(*one);
        }
        let chosen = now == *one;
        resp.widget_info(|| {
            let name = format!("{label}: {}", name(*one));
            WidgetInfo::selected(accesskit::Role::RadioButton, on, chosen, name)
        });
        let (bg, fg, border) = match (chosen, on) {
            (true, true) => (t.accent, t.action_text, t.accent),
            (true, false) => (t.action_off_bg, t.action_off_text, t.border),
            (false, true) if resp.hovered() => (t.button_hover_bg, t.text, t.button_hover_border),
            (false, true) => (t.button_bg, t.text, t.button_border),
            (false, false) => (t.button_off_bg, t.text_dim, t.border),
        };
        px_rect(ui, cell, border);
        px_rect(ui, cell.shrink(1.0), bg);
        let style = if chosen { UI_BOLD } else { UI };
        let ty = cell.top() + 6.0;
        text::draw_centered(ui, cell.center().x, ty, name(*one), style, fg, bg);
        if resp.has_focus() && keyboard_in_use(ui.ctx()) {
            focus_mark(ui, cell.shrink(2.0), fg);
        }
    }
    picked
}

/// Where a made-up wipe of `plan` stands.
fn made_up_now(which: &str, plan: &Plan) -> Now {
    let first = &plan.parts[0];
    let report = |end, reached, finished, left| {
        Some(Report {
            end,
            reached,
            finished,
            left,
        })
    };
    let all = first.writes();
    let running = Now {
        step: Step {
            time: 2,
            times: first.times,
            done: all / 2,
            all,
        },
        done: vec![None; plan.parts.len()],
        ..Now::default()
    };
    match which {
        "running" => running,
        "stopping" => Now {
            stopping: true,
            ..running
        },
        _ => {
            let mut done: Vec<_> = plan
                .parts
                .iter()
                .map(|p| report(End::Done, p.fill, p.fill, None))
                .collect();
            if which == "stopped" {
                done = vec![report(End::Stopped, first.fill / 2, 0, None)];
            } else if which == "pulled" {
                let gone = Fault::Gone;
                let left = Some(Left::Fault(gone));
                done[0] = report(End::Failed(gone), first.fill / 3, 0, left);
            }
            Now {
                done,
                ended: true,
                ..running
            }
        }
    }
}

#[cfg(test)]
mod tests;
