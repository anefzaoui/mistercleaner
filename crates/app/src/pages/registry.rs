//! Registry: the kinds of issues to look for (left), and the issues found (right), in the
//! reference's layout (docs/spec/registry.md). Fixing them is in [`fix`]; the earlier fixes have
//! Custom Clean's panel for its earlier cleans. Positions are client-area pixels (the content area
//! starts at x 106, y 60), measured from the reference.

mod fix;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Id, Rect, Ui, pos2, vec2};
use mcl_registry::Check;

use super::custom::{
    GroupIcon, ROW_H, TICK, button, button_off, count_text, group_icon, plural, progress_bar, px,
};
use super::table::{self, Col, Rows, Table};
use crate::list::{self, Command, Geometry, List, ListState, SortKey};
use crate::metrics::Place;
use crate::registry::save::{self, Saving};
use crate::registry::{Scan, Stand, demo, problem, whose, why};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

/// The checks as the page lists them: the rules of each, or why it isn't there yet.
const CHECKS: [(&str, Result<Check, &str>); 15] = [
    ("Missing Shared DLLs", Ok(Check::SharedDlls)),
    ("Unused File Extensions", Ok(Check::FileExtensions)),
    ("ActiveX and Class Issues", Err(CLASSES)),
    ("Type Libraries", Err(CLASSES)),
    ("Applications", Ok(Check::Applications)),
    (
        "Fonts",
        Err("Not available yet: Windows' own fonts come and go with its optional features."),
    ),
    ("Application Paths", Ok(Check::AppPaths)),
    (
        "Help Files",
        Err("Not available yet. It comes in a later version."),
    ),
    (
        "Installer",
        Err("Not available yet: Windows Installer keeps these itself and has to be asked first."),
    ),
    (
        "Obsolete Software",
        Err("Not available yet: a program's name alone doesn't prove that it is gone."),
    ),
    ("Run At Startup", Ok(Check::Startup)),
    (
        "Start Menu Ordering",
        Err("Not available yet: nothing in these entries proves that they are left behind."),
    ),
    ("MUI Cache", Ok(Check::MuiCache)),
    (
        "Sound Events",
        Err("Not available yet: a sound has to be set anew, not taken out."),
    ),
    (
        "Windows Services",
        Err("Not available: a wrong fix here can stop Windows from starting."),
    ),
];

const CLASSES: &str = "Not available yet: many of these are Windows' own and name no file.";

/// The issues' columns, the boxes' first.
const COLS: [Col; 5] = [
    Col::new("", 0.0),
    Col::new("Problem", 160.0),
    Col::new("Data", 420.0),
    Col::new("Registry Key", 600.0),
    Col::new("User", 140.0),
];

const MENU: [Command; 6] = [
    Command::CheckAll,
    Command::CheckKind,
    Command::UncheckAll,
    Command::UncheckKind,
    Command::SaveText,
    Command::Copy,
];

/// The page's state across frames.
pub struct State {
    /// Each check's tick; one that isn't there yet has none.
    ticks: [bool; 15],
    /// The checks' list: the group heading (row 0, selected when the page opens), then a row per
    /// check.
    checks: ListState,
    scan: Scan,
    issues: table::State,
    /// The box beside the titles while there are no issues.
    all: bool,
    /// A "Save to text file" that hasn't ended, and what the page says about the last one.
    saving: Option<Saving>,
    saved: Option<String>,
    account: Option<String>,
    fixing: fix::Fix,
    /// A test build that wasn't told what to show: it says that the PC is made up.
    made_up: bool,
    /// Whether the development switches were read (the first frame).
    started: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            ticks: CHECKS.map(|(_, check)| check.is_ok()),
            checks: ListState::first_selected(),
            scan: Scan::default(),
            issues: table::State::default(),
            all: true,
            saving: None,
            saved: None,
            account: None,
            fixing: fix::Fix::default(),
            made_up: false,
            started: false,
        }
    }
}

/// The checks' list: the group heading (row 0), then a row per check, on the shared list
/// ([`crate::list`]). A click on a name selects; a check box (or Space) ticks, the heading's icon
/// ticks every check.
fn checks(ui: &mut Ui, p: Place, st: &mut State) {
    let t = theme::get();
    let o = p.origin();
    // The list reaches as close to the bottom as on the reference.
    let bottom = p.bottom(621.0);
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);
    let top = 68.0;
    let ids: Vec<usize> = (0..=CHECKS.len()).collect();
    let levels: Vec<u8> = ids.iter().map(|i| u8::from(*i > 0)).collect();
    let there = |id: usize| id == 0 || CHECKS[id - 1].1.is_ok();
    let check_box = |id: usize, r: Rect| {
        let (x0, x1) = if id == 0 {
            (114.0, 132.0)
        } else {
            (136.0, 150.0)
        };
        there(id).then(|| Rect::from_min_max(pos2(o.x + x0, r.top()), pos2(o.x + x1, r.bottom())))
    };
    let title = "Registry Cleaner";
    let name = |id: usize| {
        if id == 0 {
            title.to_string()
        } else {
            match CHECKS[id - 1] {
                (name, Ok(_)) => name.to_string(),
                (name, Err(why)) => format!("{name}. {why}"),
            }
        }
    };
    let usable: Vec<usize> = (0..CHECKS.len()).filter(|c| there(c + 1)).collect();
    let all_on = usable.iter().all(|c| st.ticks[*c]);
    let checked = |id: usize| {
        if id == 0 {
            Some(all_on)
        } else {
            there(id).then(|| st.ticks[id - 1])
        }
    };
    let list = List {
        id: Id::unique("registry-checks"),
        label: title,
        geo: Geometry {
            area: Rect::from_min_max(at(106.0, top), pos2(p.x(326.0), bottom)),
            rows: Rect::from_min_max(at(106.0, top), pos2(p.x(326.0), bottom)),
            row_h: ROW_H,
            bar: None,
        },
        rows: &ids,
        levels: &levels,
        check_box: &check_box,
        checked: &checked,
        name: &name,
        menu: &[Command::Check, Command::Uncheck],
        take_keys: true,
    };
    let ticks = &st.ticks;
    let mut seen: Vec<(usize, Rect)> = Vec::new();
    let out = list::show(ui, &mut st.checks, &list, |ui, row| {
        seen.push((row.id, row.rect));
        let y = row.rect.top() - o.y;
        if row.id == 0 {
            group_icon(ui, at(115.0, y), GroupIcon::Registry);
            let (fg, bg) = row.colors(t.group_text, t.left_bg);
            let lit = Rect::from_min_size(
                at(135.0, y),
                vec2(text::width(ui, title, UI_BOLD) + 4.0, ROW_H),
            );
            row.fill(ui, lit, bg);
            text::draw(ui, at(137.0, y + 2.0), title, UI_BOLD, fg, bg);
            if row.caret {
                list::focus_mark(ui, lit, fg);
            }
            row.ends_at(ui, lit.right());
            return;
        }
        let name = CHECKS[row.id - 1].0;
        let on = ticks[row.id - 1];
        px(ui, o.x + 137.0, o.y + y + 3.0, 12.0, 12.0, t.box_border);
        // One that isn't there yet has a box that can't be ticked.
        let inside = if there(row.id) { t.box_fill } else { t.left_bg };
        px(ui, o.x + 138.0, o.y + y + 4.0, 10.0, 10.0, inside);
        if on {
            for &(dx, dy, len) in TICK {
                px(ui, o.x + 140.0 + dx, o.y + y + 6.0 + dy, len, 1.0, t.tick);
            }
        }
        let ink = if on { t.item_on } else { t.item_off };
        let (fg, bg) = row.colors(ink, t.left_bg);
        let lit = Rect::from_min_size(at(155.0, y), vec2(text::width(ui, name, UI) + 4.0, ROW_H));
        row.fill(ui, lit, bg);
        text::draw_unclipped(ui, at(157.0, y + 2.0), name, UI, fg, bg);
        if row.caret {
            list::focus_mark(ui, lit, fg);
        }
        row.ends_at(ui, lit.right());
    });
    list::dev(ui, &mut st.checks, "registry", list.id);
    if let Some(id) = out.tip.filter(|id| !there(*id))
        && let Err(why) = CHECKS[id - 1].1
        && let Some((_, r)) = seen.iter().find(|(seen, _)| *seen == id)
    {
        list::note(ui, pos2(o.x + 157.0, r.bottom() + 3.0), why);
    }
    // The checks a box, Space or the menu ticks: the heading stands for every check.
    let checks_of = |ids: &[usize]| -> Vec<usize> {
        if ids.contains(&0) {
            usable.clone()
        } else {
            ids.iter().filter(|i| there(**i)).map(|i| i - 1).collect()
        }
    };
    let all_on = |cs: &[usize]| cs.iter().all(|c| st.ticks[*c]);
    let set = if let Some(id) = out.box_clicked {
        let cs = checks_of(&[id]);
        let on = !all_on(&cs);
        Some((cs, on))
    } else if let Some(ids) = &out.space {
        let cs = checks_of(ids);
        let on = !all_on(&cs);
        Some((cs, on))
    } else if let Some((command, ids)) = &out.command {
        Some((checks_of(ids), *command == Command::Check))
    } else {
        None
    };
    if let Some((cs, on)) = set {
        for c in cs {
            st.ticks[c] = on;
        }
    }
}

impl Rows for State {
    fn boxes(&self) -> Option<bool> {
        Some(if self.scan.issues.is_empty() {
            self.all
        } else {
            self.scan.all_ticked()
        })
    }

    fn empty_width(&self, col: usize) -> Option<f32> {
        [42.0, 67.0, 52.0, 90.0, 51.0].get(col).copied()
    }

    fn ticked(&self, id: usize) -> bool {
        self.scan.issues.get(id).is_some_and(|i| i.ticked)
    }

    fn cell(&self, id: usize, col: usize) -> String {
        let Some(issue) = self.scan.issues.get(id) else {
            return String::new();
        };
        let finding = &issue.finding;
        match col {
            1 => problem(finding.check).into(),
            // Any program can have written it: one line, without what would turn it round.
            2 => crate::tools::plain::plain(&finding.data),
            3 => crate::tools::plain::plain(&finding.entry.key().to_string()),
            4 => whose(finding, self.account.as_deref()),
            _ => String::new(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        SortKey::text(&self.cell(id, col))
    }

    fn name(&self, id: usize) -> String {
        let cells: Vec<String> = [2, 1, 3, 4].map(|c| self.cell(id, c)).to_vec();
        cells.join(", ")
    }

    fn note(&self, id: usize) -> Option<String> {
        let finding = &self.scan.issues.get(id)?.finding;
        let mut note = why(finding.check).to_owned();
        let issue = &self.scan.issues[id];
        if let Some(left) = issue.left {
            note += " Left at the last fix: ";
            note += left;
        } else if let Some(doubt) = finding.doubt {
            note += " Not ticked at first: ";
            note += doubt.reason();
        }
        if finding.everyones() {
            note += " It is everyone's: a fix will need administrator rights.";
        }
        Some(note)
    }
}

impl State {
    /// The first frame: what the development switches ask for.
    fn open(&mut self, ctx: &egui::Context) {
        #[cfg(windows)]
        {
            self.account = crate::win32::machine_folders().user;
        }
        let Some(which) = demo::asked_for() else {
            return;
        };
        self.account = Some("someone".into());
        self.made_up = which.is_empty();
        #[cfg(any(test, debug_assertions, feature = "dev"))]
        self.stand_in(&which);
        if !which.is_empty() {
            self.start(ctx);
            self.show_state(&which);
        }
    }

    /// Fixes go to the stand-in, on the made-up PC.
    #[cfg(any(test, debug_assertions, feature = "dev"))]
    fn stand_in(&mut self, which: &str) {
        let mut fixer = crate::registry::fix::demo::StandIn::new(demo::pc());
        if which.starts_with("past") {
            fixer = fixer.with_earlier();
        }
        match which {
            "fixed" => fixer.refused = vec!["Example Sketch".into()],
            "fix-running" => fixer.holds_at = Some(1),
            "fix-no-file" => fixer.no_file = Some(crate::registry::fix::NoFile::Folder),
            "fix-stays-out" => fixer.in_the_way = true,
            "fix-off" => {
                fixer.off = Some("Start Mister Cleaner without administrator rights to fix these.");
            }
            _ => {}
        }
        self.fixing = fix::Fix::new(Box::new(fixer));
    }

    /// Takes in what became of these issues.
    fn take(&mut self, all: &[(mcl_registry::Finding, crate::registry::fix::Became)]) {
        let rows = self.scan.issues.len();
        for (finding, became) in all {
            self.scan.became(finding, *became);
        }
        if self.scan.issues.len() == rows {
            self.issues.changed();
        } else {
            self.new_rows();
        }
    }

    /// What a fix asks of the page.
    fn then(&mut self, then: fix::Then, ctx: &egui::Context) {
        match then {
            fix::Then::Became(all) => self.take(&all),
            fix::Then::Scan => self.start(ctx),
        }
    }

    /// New rows under the same ids: the sort is kept, the selection isn't.
    fn new_rows(&mut self) {
        let list = self.issues.list.renewed();
        self.issues = table::State::default();
        self.issues.list = list;
    }

    /// Waits for the made-up PC's scan, then shows the state `which`.
    fn show_state(&mut self, which: &str) {
        while self.scan.stand == Stand::Scanning {
            self.scan.look(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
        let half = self.scan.issues.len() / 2;
        let (stand, keep) = match which {
            "none" => (Stand::Done, 0),
            "scanning" => (Stand::Scanning, 0),
            "stopped" => (Stand::Stopped, half),
            "late" => (Stand::Late, 0),
            "failed" => (Stand::Failed, 0),
            _ => (self.scan.stand, usize::MAX),
        };
        self.scan.stand = stand;
        self.scan.issues.truncate(keep);
        if which == "unread" {
            self.scan.unread = 2;
        }
        #[cfg(any(test, debug_assertions, feature = "dev"))]
        if which.starts_with("past") {
            self.fixing.past.show_past(which);
        }
        #[cfg(any(test, debug_assertions, feature = "dev"))]
        if which.starts_with("fix") || which == "undone" {
            // One of the kinds that aren't ticked at first is ticked too: the box says why.
            self.scan.tick_all(true);
            let which = match which {
                "fix-stays-out" => "undone",
                w => w,
            };
            let mut told = Vec::new();
            let chosen = self.scan.chosen();
            self.fixing
                .show_state(which, chosen, &mut |then| told.push(then));
            for then in told {
                if let fix::Then::Became(all) = then {
                    self.take(&all);
                }
            }
        }
        if which == "saving" {
            self.saved = Some(Saving::RUNS.into());
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let checks: Vec<Check> = CHECKS
            .iter()
            .zip(self.ticks)
            .filter_map(|((_, check), on)| check.ok().filter(|_| on))
            .collect();
        let Some(pc) = self.fixing.pc().or_else(crate::registry::pc) else {
            return;
        };
        if self.saving.is_none() {
            self.saved = None;
        }
        self.fixing.forget();
        self.fixing.past.close();
        self.new_rows();
        let ctx = ctx.clone();
        self.scan.start(pc, checks, move || ctx.request_repaint());
    }

    /// The line under the bar: how the scan stands and what it found.
    fn status(&self) -> String {
        let n = self.scan.issues.len();
        let mut s = match self.scan.stand {
            Stand::Never => return String::new(),
            Stand::Scanning if self.scan.stopping() => return "Stopping...".into(),
            Stand::Scanning => {
                let check = self.scan.current();
                let named = CHECKS
                    .iter()
                    .find(|(_, c)| c.ok() == check && check.is_some());
                return format!("Looking through: {}", named.map_or("", |(name, _)| name));
            }
            Stand::Late => {
                return "Windows didn't answer in time. Nothing was changed; scan again.".into();
            }
            Stand::Failed => {
                return "The scan couldn't finish. Nothing was changed; the log has the details."
                    .into();
            }
            Stand::Stopped => "Scan stopped. ",
            Stand::Done => "Scan complete. ",
        }
        .to_owned();
        s += &match n {
            0 => "No issues found.".to_owned(),
            _ => format!(
                "{} found, {} ticked.",
                plural(n as u64, "issue", "issues"),
                count_text(self.scan.ticked() as u64)
            ),
        };
        if self.scan.unread > 0 {
            let places = plural(self.scan.unread as u64, "place", "places");
            s += &format!(" {places} couldn't be read.");
        }
        s
    }

    /// Writes the issues, in the order shown, to a text file in the folder that `folder` gives; one
    /// save at a time.
    fn save(
        &mut self,
        ctx: &egui::Context,
        folder: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    ) {
        if self.saving.is_some() {
            return;
        }
        let ids: Vec<usize> = (0..self.scan.issues.len()).collect();
        // The rows are read while the table's own state sorts them.
        let mut own = std::mem::take(&mut self.issues);
        let order = own.list.sorted(&ids, |id, col| self.key(id, col));
        self.issues = own;
        let issues: Vec<_> = order.iter().map(|id| &self.scan.issues[*id]).collect();
        let text = save::text(&issues, |i| {
            [
                problem(i.finding.check).into(),
                i.finding.data.clone(),
                i.finding.entry.key().to_string(),
                whose(&i.finding, self.account.as_deref()),
            ]
        });
        let ctx = ctx.clone();
        self.saving = Saving::start(text, folder, move || ctx.request_repaint());
        self.saved = Some(match self.saving {
            Some(_) => Saving::RUNS.into(),
            None => save::FAILED.into(),
        });
    }

    fn command(&mut self, ctx: &egui::Context, command: Command, ids: &[usize]) {
        match command {
            Command::CheckAll => self.scan.tick_all(true),
            Command::UncheckAll => self.scan.tick_all(false),
            Command::CheckKind => self.scan.tick(&self.scan.same_kind(ids), true),
            Command::UncheckKind => self.scan.tick(&self.scan.same_kind(ids), false),
            Command::SaveText => self.save(ctx, save::folder),
            // The table copies by itself; the others are for lists with groups.
            Command::Copy
            | Command::Check
            | Command::Uncheck
            | Command::CheckGroup
            | Command::UncheckGroup
            | Command::ShowFiles
            | Command::ShowEntries
            | Command::Undo
            | Command::DeleteForGood => {}
        }
    }
}

pub fn registry(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    // Measured from the top-left, or kept at their distance from the bottom-right (metrics.rs).
    let p = Place::new(r);
    let o = p.origin();
    let at = |x: f32, y: f32| p.at(x, y);

    let first = !st.started;
    if first {
        st.started = true;
        st.open(ui.ctx());
    }
    if st.scan.look(Instant::now()) {
        st.issues.changed();
    }
    if let Some(then) = st.fixing.look() {
        st.then(then, ui.ctx());
    }
    if st.fixing.busy() {
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
    if let Some(said) = st.saving.as_mut().and_then(|s| s.look(Instant::now())) {
        st.saving = None;
        st.saved = Some(said);
    }
    let scanning = st.scan.stand == Stand::Scanning;
    if scanning || st.saving.is_some() {
        // The limit passes without news to wake the window.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }

    // Left column: one group, "Registry Cleaner", and its check boxes. The tree sits 2 px right of
    // Custom Clean's.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), t.left_bg);
    checks(ui, p, st);

    let past = st.fixing.past.shown();
    if past {
        // As Custom Clean's panel for its earlier cleans, whose code this is.
        let frame = Rect::from_min_max(at(330.0, 103.0), pos2(p.right(998.0), p.bottom(572.0)));
        ui.painter().rect_stroke(
            frame,
            0.0,
            egui::Stroke::new(1.0, t.panel_border),
            egui::StrokeKind::Inside,
        );
        st.fixing.past.panel(ui, p, None);
    } else {
        issues(ui, p, st);
    }
    // After the lists: the checks take the keys when the page opens.
    if first && demo::asked_for().as_deref() == Some("focus") {
        ui.memory_mut(|m| m.request_focus(table::all_id(issues_id())));
        list::show_focus_marks(ui.ctx());
    }

    let scan = Rect::from_min_max(
        pos2(p.x(330.0), p.bottom(582.0)),
        pos2(p.x(451.0), p.bottom(614.0)),
    );
    if scanning {
        if button(ui, scan, "Cancel Scan") {
            st.scan.stop();
        }
    } else if st.fixing.can_stop() {
        if button(ui, scan, "Stop") {
            st.fixing.stop();
        }
    } else if st.fixing.busy() || !st.ticks.contains(&true) {
        button_off(ui, scan, "Scan for Issues");
    } else if button(ui, scan, "Scan for Issues") {
        st.start(ui.ctx());
    }
    let fix = Rect::from_min_max(
        pos2(p.right(877.0), p.bottom(582.0)),
        pos2(p.right(998.0), p.bottom(614.0)),
    );
    let chosen = st.scan.chosen();
    let off = if scanning || past {
        Some("")
    } else {
        st.fixing.off(&chosen)
    };
    if off.is_some() {
        button_off(ui, fix, "Fix selected Issues...");
    } else if button(ui, fix, "Fix selected Issues...") {
        st.fixing.start(chosen, st.account.clone());
    }
    let there = {
        let busy = scanning || st.fixing.busy();
        st.fixing.past.past_button(ui, p, busy)
    };
    // Why Fix is off, or where the list was saved.
    let note = st.saved.as_deref().unwrap_or(if st.made_up {
        "A test build: it looks at a made-up PC, not at this one."
    } else {
        off.unwrap_or_default()
    });
    let left = if there { p.x(582.0) } else { scan.right() };
    let room = p.right(867.0) - left - 10.0;
    text::draw_right(
        ui,
        p.right(867.0),
        p.bottom(591.0),
        &table::fit(ui, note, room).0,
        UI,
        t.panel_dim,
        t.content_bg,
    );
    st.fixing.past.ask(ui, Vec::new);
    if let Some(then) = st.fixing.show(ui) {
        st.then(then, ui.ctx());
    }
}

/// What the scan or the last fix has to tell, and the issues under it.
fn issues(ui: &mut Ui, p: Place, st: &mut State) {
    let t = theme::get();
    let at = |x: f32, y: f32| p.at(x, y);
    // The bar and the line under it, once there is a scan to tell of.
    if st.scan.stand != Stand::Never {
        let fraction = st.fixing.fraction();
        progress_bar(ui, p, fraction.unwrap_or_else(|| st.scan.fraction()));
        let status = st.fixing.line().unwrap_or_else(|| st.status());
        let undo = st.fixing.can_undo();
        // Undo stays in the window, however much there is to say.
        let room = p.right(998.0) - p.x(330.0) - if undo { 48.0 } else { 0.0 };
        let line = text::draw(
            ui,
            at(330.0, 93.0),
            &table::fit(ui, &status, room).0,
            UI_BOLD,
            t.panel_text,
            t.content_bg,
        );
        ui.interact(line, Id::unique("registry-status"), egui::Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &status));
        if undo {
            let place = pos2(line.right() + 12.0, line.top());
            let id = Id::unique("registry-undo");
            if fix::link(ui, place, id, "Undo", true).1 {
                st.fixing.undo();
            }
        }
    }

    // The issues: a 1 px frame around the shared table. It stretches: its bottom and right edges
    // keep the reference's distance from the window's.
    let frame = Rect::from_min_max(at(330.0, 115.0), pos2(p.right(998.0), p.bottom(572.0)));
    ui.painter().rect_stroke(
        frame,
        0.0,
        egui::Stroke::new(1.0, t.panel_border),
        egui::StrokeKind::Inside,
    );
    let ids: Vec<usize> = (0..st.scan.issues.len()).collect();
    let issues = Table {
        id: issues_id(),
        label: "Issues",
        area: frame.shrink(1.0),
        head_h: 34.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &ids,
        levels: &[],
        message: None,
        menu: if ids.is_empty() { &[] } else { &MENU },
        take_keys: false,
        dev: "registry-issues",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.issues);
    let out = table::show(ui, &issues, st, &mut own);
    st.issues = own;
    if st.issues.all_clicked {
        if ids.is_empty() {
            st.all = !st.all;
        } else {
            st.scan.tick_all(!st.scan.all_ticked());
        }
    }
    if let Some(id) = out.box_clicked {
        st.scan.tick(&[id], !st.ticked(id));
    }
    if let Some(ids) = &out.space {
        let on = !ids.iter().all(|id| st.ticked(*id));
        st.scan.tick(ids, on);
    }
    if let Some((command, ids)) = &out.command {
        st.command(ui.ctx(), *command, ids);
    }
}

/// The issues list's id (its keyboard focus is kept by it).
fn issues_id() -> Id {
    Id::unique("registry-issues")
}

#[cfg(test)]
mod tests;
