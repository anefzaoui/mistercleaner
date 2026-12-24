//! Custom Clean: the Windows and Applications lists of what to clean, and the results panel.
//! Positions are client-area pixels (the content area starts at x 106, y 60), measured from the
//! reference screen (docs/spec/). Each program and Windows item a row names shows its own icon
//! (appicons.rs, #87): a group's in the left column, an item's between its check box and its
//! name (docs/spec/custom-clean.md says why that differs from the reference).

// Without a cleaner, which no release build has yet, nothing leads here.
#[cfg_attr(
    not(any(test, debug_assertions)),
    allow(dead_code, reason = "no release build has a cleaner yet (#19)")
)]
mod clean;
#[cfg_attr(
    not(any(test, debug_assertions)),
    allow(dead_code, reason = "no release build has a cleaner yet (#19)")
)]
mod past;
mod question;

use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::PageState;
use crate::cleaning::task::{Finding, Report};
use crate::cleaning::{Kind, Row, Run, Tab, Wake};
use crate::metrics::Place;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
pub use clean::Clean;
use mcl_cleaners::Stopped;

/// A group's icon: generic drawings (icons.rs), never a program's logo.
#[derive(Clone, Copy)]
pub enum GroupIcon {
    Registry,
    Browser,
    Explorer,
    System,
    Advanced,
    Applications,
    Internet,
    Utilities,
    Windows,
}

use GroupIcon::*;

/// A group's icon by its kind. Multimedia has no drawing of its own yet: it shows Applications'.
fn icon_of(kind: Kind) -> GroupIcon {
    match kind {
        Kind::Browser => Browser,
        Kind::Explorer => Explorer,
        Kind::System => System,
        Kind::Advanced => Advanced,
        Kind::Applications | Kind::Multimedia => Applications,
        Kind::Internet => Internet,
        Kind::Utilities => Utilities,
        Kind::Windows => Windows,
    }
}

/// A development switch, read in debug builds and with the `dev` feature only (as
/// `MCL_DATA_DIR`): `MCL_CUSTOM_TAB=applications` opens the Applications tab,
/// `MCL_CUSTOM_SCROLL=<row>` scrolls its list to that row, `MCL_ANALYZE=1` starts Analyze, so a
/// test copy shows those states without any click; `MCL_CUSTOM_TICK=<row>,<row>` does what Space on
/// those rows would (it saves the ticks, so it is for a copy with its own data folder). The two that
/// start work (the tab looks for the installed applications) do so only on a test profile
/// (`MCL_TEST_PROFILE`).
fn dev_switch(name: &str) -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

// Geometry (client pixels).
const TREE_TOP: f32 = 102.0;
pub(super) const ROW_H: f32 = 18.0;
const TREE_BOTTOM: f32 = 621.0;
const SB_X: f32 = 303.0;
const SB_W: f32 = 17.0;
/// A group's icon, and the left edge of a group's name.
const GROUP_ICON_X: f32 = 113.0;
const GROUP_TEXT_X: f32 = 135.0;
/// An item's check box: its left edge and its width, border included (12 x 12).
const CHECK_X: f32 = 135.0;
const CHECK_W: f32 = 12.0;
/// Where an item's name starts when it has no icon of its own: 8 px right of its check box.
const ITEM_TEXT_X: f32 = 155.0;

/// Where an item row's parts go, x in client pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ItemLayout {
    /// The row's own icon (16 x 16), when it has one.
    icon: Option<f32>,
    /// The name's left edge.
    text: f32,
}

/// An item row's layout: `[check box] [icon] name` (#87). A row with an icon of its own has it
/// where the name would start, and its name after it, the gap of the app's other lists with
/// icons ([`super::ICON_TEXT_GAP`]) away. A row without one (a browser's parts) is laid out as
/// the measured reference's rows: check box, then name. The reference draws no icon on item
/// rows: this is a deliberate difference (docs/spec/custom-clean.md).
fn item_layout(has_icon: bool) -> ItemLayout {
    if has_icon {
        ItemLayout {
            icon: Some(ITEM_TEXT_X),
            text: ITEM_TEXT_X + super::LIST_ICON + super::ICON_TEXT_GAP,
        }
    } else {
        ItemLayout {
            icon: None,
            text: ITEM_TEXT_X,
        }
    }
}

/// The classic 8 x 7 check mark, as pixel runs (dx, dy, length) from its top-left.
pub(super) const TICK: &[(f32, f32, f32)] = &[
    (5.0, 0.0, 1.0),
    (4.0, 1.0, 3.0),
    (3.0, 2.0, 3.0),
    (0.0, 3.0, 1.0),
    (2.0, 3.0, 3.0),
    (-1.0, 4.0, 5.0),
    (0.0, 5.0, 3.0),
    (1.0, 6.0, 1.0),
];

pub(super) fn px(ui: &Ui, x: f32, y: f32, w: f32, h: f32, c: Color32) {
    crate::widgets::fill_px(ui, Rect::from_min_size(pos2(x, y), vec2(w, h)), c);
}

pub fn custom(ui: &mut Ui, r: Rect, st: &mut PageState) {
    // Client coordinates: the content area starts at (106, 60).
    let t = theme::get();
    // Measured from the top-left, or kept at their distance from the bottom-right (metrics.rs).
    let p = Place::new(r);
    let o = p.origin();
    let at = |x: f32, y: f32| p.at(x, y);

    // The background work wakes the window when it is done, and while it runs the window draws
    // again a few times a second for the progress.
    let wake: Wake = {
        let ctx = ui.ctx().clone();
        Arc::new(move || ctx.request_repaint())
    };
    if !st.custom_started {
        st.custom_started = true;
        st.clean = Clean::start(&wake);
        let apps_tab =
            dev_switch("MCL_CUSTOM_TAB").is_some_and(|v| v.eq_ignore_ascii_case("applications"));
        let analyze = dev_switch("MCL_ANALYZE").is_some_and(|v| v == "1");
        // Without a click, nothing reads the real profile: these run on a test profile only.
        let allowed = if apps_tab || analyze {
            crate::cleaning::account::switches_allowed()
                .map_err(|why| {
                    tracing::warn!(
                        "Custom Clean: MCL_CUSTOM_TAB and MCL_ANALYZE refused: {why}; they run \
                         on a test profile only"
                    );
                })
                .is_ok()
        } else {
            false
        };
        if allowed && apps_tab {
            st.custom_tab = 1;
            st.custom.find_apps(&wake);
        }
        if let Some(row) = dev_switch("MCL_CUSTOM_SCROLL").and_then(|v| v.parse().ok()) {
            st.custom_lists[st.custom_tab].scroll = row;
        }
        if let Some(rows) = dev_switch("MCL_CUSTOM_TICK") {
            st.custom_tick = rows
                .split(',')
                .filter_map(|row| row.trim().parse().ok())
                .collect();
        }
        if allowed && analyze {
            st.custom.analyze(&wake);
        }
    }
    if st.custom.tick(&wake) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }

    // Left column background and the two tabs.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), t.left_bg);
    for (i, label) in ["Windows", "Applications"].into_iter().enumerate() {
        let x0 = 106.0 + 109.0 * i as f32;
        let tab = Rect::from_min_size(at(x0, 60.0), vec2(109.0, 36.0));
        if ui
            .interact(tab, ui.scope_id().with(("ctab", i)), Sense::click())
            .clicked()
        {
            // The Applications tab looks for the installed applications once, in the
            // background; a click on it after a failed search tries again.
            if i == 1 {
                st.custom.find_apps(&wake);
            }
            // Each tab keeps its own list's scroll and selection; the list takes the keys.
            st.custom_tab = i;
            crate::list::take_keys(ui, tree_id(i));
        }
        let on = st.custom_tab == i;
        let bg = if on { t.left_bg } else { t.tab_off };
        ui.painter().rect_filled(tab, 0.0, bg);
        if on {
            px(ui, tab.min.x, tab.min.y, tab.width(), 2.0, t.tab_line);
        }
        text::draw_centered(ui, tab.center().x, o.y + 71.0, label, UI, t.tab_text, bg);
    }

    // The tree. The Applications tab lists what is installed, found once in the background.
    let tab = if st.custom_tab == 0 {
        Tab::Windows
    } else {
        Tab::Applications
    };
    tree(ui, p, st, tab);

    // Results panel and buttons (white area right of the list).
    let panel = Rect::from_min_max(at(330.0, 103.0), pos2(p.right(998.0), p.bottom(572.0)));
    ui.painter().rect_stroke(
        panel,
        0.0,
        egui::Stroke::new(1.0, t.panel_border),
        egui::StrokeKind::Inside,
    );
    st.clean.hear();
    let cleaning = st.clean.panel(ui, p, &st.custom);
    match &st.custom.run {
        _ if cleaning => {}
        Run::Idle => empty_state(ui, p),
        Run::Finding => {
            progress_bar(ui, p, 0.0);
            panel_line(ui, o, 0, "Looking for installed applications...", true);
        }
        Run::Running(a) => {
            progress_bar(ui, p, a.fraction());
            let title = if a.is_cancelled() {
                "Stopping..."
            } else {
                "Analyzing..."
            };
            panel_line(ui, o, 0, title, true);
            if let Some(current) = a.current() {
                panel_line(ui, o, 1, current, false);
            }
            let seen = format!("{} files and folders looked at", count_text(a.entries()));
            panel_line(ui, o, 2, &seen, false);
        }
        Run::Failed => {
            panel_line(
                ui,
                o,
                0,
                "Analyze couldn't finish: something went wrong inside Mister Cleaner.",
                true,
            );
            panel_line(
                ui,
                o,
                1,
                "Nothing was changed. Click Analyze to try again; the log has the details.",
                false,
            );
        }
        Run::Refused(refused) => {
            panel_line(ui, o, 0, REFUSED, true);
            // The reason names a folder, so it can be longer than the panel is wide.
            let width = panel.right() - 12.0 - (o.x + PANEL_TEXT_X);
            let reason = lines(&refused.0, |s| text::width(ui, s, UI) <= width);
            for (n, line) in reason.iter().enumerate() {
                panel_line(ui, o, 1 + n, line, false);
            }
            panel_line(ui, o, 1 + reason.len(), REFUSED_THEN, false);
        }
        Run::Done(report) => {
            progress_bar(ui, p, 1.0);
            results(ui, p, report, &mut st.custom_results, st.clean.can_clean());
        }
    }

    let busy = matches!(st.custom.run, Run::Running(_) | Run::Finding);
    let analyze = if busy { "Cancel" } else { "Analyze" };
    // The buttons keep their distance from the bottom; Run Cleaner and its note, from the right.
    match st.clean.buttons(ui, p, analyze, busy) {
        Some(clean::Button::Analyze) => {
            if !busy {
                // A new Analyze: new rows, the same sort.
                st.custom_results = st.custom_results.renewed();
            }
            st.custom.analyze(&wake);
        }
        Some(clean::Button::Clean) => st.clean.start_look(),
        None => {}
    }
    st.clean.find_first(&mut st.custom, &wake);
    st.clean.ask(ui, || st.custom.selected());
}

/// The list of a tab (0: Windows, 1: Applications): its keyboard focus is kept by this id.
fn tree_id(tab: usize) -> egui::Id {
    egui::Id::unique(("custom-tree", tab))
}

/// The tree's row ids: each row by what it names (a heading by its name, an item by its group
/// and label), so the selection stays on its rows when the rows around them change (the
/// Applications tab filled or found again). A name met twice gets its own id by its count.
pub(super) fn tree_keys(rows: &[Row]) -> Vec<usize> {
    use std::hash::{Hash, Hasher};
    let mut seen = std::collections::HashMap::<u64, usize>::new();
    rows.iter()
        .map(|row| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            match row {
                Row::Group { name, .. } => (0u8, name).hash(&mut h),
                Row::Item { group, label, .. } => (1u8, group, label).hash(&mut h),
            }
            let base = h.finish();
            let n = seen.entry(base).or_insert(0);
            *n += 1;
            if *n > 1 {
                (base, *n).hash(&mut h);
            }
            h.finish() as usize
        })
        .collect()
}

/// What ticking the group of row `i` (a heading, or a row under one) ticks: the items under the
/// heading, up to the next one, without those not built yet.
pub(super) fn group_items(rows: &[Row], i: usize) -> Vec<usize> {
    let Some(head) = (0..=i.min(rows.len().saturating_sub(1)))
        .rev()
        .find(|k| matches!(rows[*k], Row::Group { .. }))
    else {
        return Vec::new();
    };
    (head + 1..rows.len())
        .take_while(|k| matches!(rows[*k], Row::Item { .. }))
        .filter(|k| rows[*k].built())
        .collect()
}

/// The items rows `ids` stand for: an item itself, a heading every item of its group; none that
/// isn't built yet, which can't be ticked.
fn items_of(rows: &[Row], ids: &[usize]) -> Vec<usize> {
    let mut out = Vec::new();
    for &i in ids {
        match rows.get(i) {
            Some(row @ Row::Item { .. }) if row.built() => out.push(i),
            Some(Row::Item { .. }) => {}
            Some(Row::Group { .. }) => out.extend(group_items(rows, i)),
            None => {}
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// What ticking `items` does: all on if any is off, else all off.
fn tick_all(ticks: &[bool], items: &[usize]) -> bool {
    items
        .iter()
        .any(|i| !ticks.get(*i).copied().unwrap_or(true))
}

/// The tab's tree: its rows from the shared list ([`crate::list`]), painted as the reference
/// draws them, with its own scroll bar. A click on a name selects; only a check box (or Space)
/// ticks, and a heading's icon ticks its whole group.
fn tree(ui: &mut Ui, p: Place, st: &mut PageState, tab: Tab) {
    use crate::list::{self, BarShow, Command, Geometry, List};
    let t = theme::get();
    let o = p.origin();
    // The tree stretches: its bottom keeps the reference's distance from the window's.
    let bottom = p.bottom(TREE_BOTTOM);
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);
    let tab_ix = st.custom_tab;
    let (rows, ticks) = st.custom.rows(tab);
    // The list knows rows by their ids; the page by their places.
    let ids = tree_keys(rows);
    let place: std::collections::HashMap<usize, usize> =
        ids.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let row_of = |id: usize| place.get(&id).and_then(|i| rows.get(*i));
    let levels: Vec<u8> = rows
        .iter()
        .map(|r| u8::from(matches!(r, Row::Item { .. })))
        .collect();
    let geo = Geometry {
        area: Rect::from_min_max(at(106.0, 96.0), pos2(p.x(SB_X), bottom)),
        rows: Rect::from_min_max(at(106.0, TREE_TOP), pos2(p.x(SB_X), bottom)),
        row_h: ROW_H,
        bar: Some((
            Rect::from_min_max(at(SB_X, TREE_TOP), pos2(p.x(SB_X + SB_W), bottom)),
            BarShow::Always,
        )),
    };
    // An item's box (12 px, a pixel of slack around it, the row's height); a heading's icon,
    // which ticks its group.
    let check_box = |id: usize, r: Rect| match row_of(id) {
        Some(Row::Item { .. }) => Some(Rect::from_min_max(
            pos2(o.x + CHECK_X - 1.0, r.top()),
            pos2(o.x + CHECK_X + CHECK_W + 1.0, r.bottom()),
        )),
        Some(Row::Group { .. }) => Some(Rect::from_min_max(
            pos2(o.x + GROUP_ICON_X - 1.0, r.top()),
            pos2(o.x + GROUP_ICON_X + 17.0, r.bottom()),
        )),
        None => None,
    };
    let name = |id: usize| match row_of(id) {
        Some(Row::Group { name, .. }) => name.clone(),
        Some(Row::Item { label, .. }) => label.clone(),
        None => String::new(),
    };
    // An item's box ticked or not, for screen readers (a heading has none: its icon ticks).
    let checked = |id: usize| match place.get(&id).map(|i| (&rows[*i], *i)) {
        Some((Row::Item { .. }, i)) => ticks.get(i).copied(),
        _ => None,
    };
    let list = List {
        id: tree_id(tab_ix),
        label: ["Windows", "Applications"][tab_ix.min(1)],
        geo,
        rows: &ids,
        levels: &levels,
        check_box: &check_box,
        checked: &checked,
        name: &name,
        menu: &[
            Command::Check,
            Command::Uncheck,
            Command::CheckGroup,
            Command::UncheckGroup,
        ],
        take_keys: true,
    };
    let state = &mut st.custom_lists[tab_ix];
    // The rows whose names the list's edge cuts: where each name starts, in which style.
    let mut cut: Vec<(usize, Pos2, text::Style)> = Vec::new();
    // The rows shown that aren't built yet, or lose something: where the tip that says so, under
    // the name.
    let mut said: Vec<(usize, Pos2, String)> = Vec::new();
    let mut unbuilt: Vec<usize> = Vec::new();
    let out = list::show(ui, state, &list, |ui, row| {
        let y = row.rect.top() - o.y;
        let Some(&i) = place.get(&row.id) else {
            return;
        };
        match &rows[i] {
            Row::Group { name, kind, icon } => {
                // A program's group shows the program's own icon; a group of a kind, ours.
                match icon {
                    Some(k) => crate::appicons::draw(ui, k, icon_rect(at(GROUP_ICON_X, y))),
                    None => group_icon(ui, at(GROUP_ICON_X, y), icon_of(*kind)),
                }
                let w = text::width(ui, name, UI_BOLD);
                let (fg, bg) = row.colors(t.group_text, t.left_bg);
                let lit = Rect::from_min_size(at(GROUP_TEXT_X - 2.0, y), vec2(w + 4.0, ROW_H));
                row.fill(ui, lit, bg);
                text::draw(ui, at(GROUP_TEXT_X, y + 2.0), name, UI_BOLD, fg, bg);
                if row.caret {
                    list::focus_mark(ui, lit, fg);
                }
                row.ends_at(ui, lit.right());
                if at(GROUP_TEXT_X, y).x + w > row.rect.right() {
                    cut.push((row.id, at(GROUP_TEXT_X, y + 2.0), UI_BOLD));
                }
            }
            Row::Item {
                label: name,
                icon,
                loses,
                note,
                ..
            } => {
                let layout = item_layout(icon.is_some());
                let built = rows[i].built();
                if !built {
                    let why = rows[i].reach_said().unwrap_or_default().to_owned();
                    said.push((row.id, at(layout.text, y + ROW_H + 2.0), why));
                    unbuilt.push(row.id);
                } else {
                    let what = loses.as_ref().or(note.as_ref()).cloned();
                    let stays = rows[i].reach_said().map(str::to_owned);
                    let all: Vec<String> = what.into_iter().chain(stays).collect();
                    if !all.is_empty() {
                        said.push((row.id, at(layout.text, y + ROW_H + 2.0), all.join("\n")));
                    }
                }
                let on = ticks.get(i).copied().unwrap_or(false);
                px(
                    ui,
                    o.x + CHECK_X,
                    o.y + y + 3.0,
                    CHECK_W,
                    CHECK_W,
                    t.box_border,
                );
                px(
                    ui,
                    o.x + CHECK_X + 1.0,
                    o.y + y + 4.0,
                    CHECK_W - 2.0,
                    CHECK_W - 2.0,
                    if built { t.box_fill } else { t.left_bg },
                );
                if on {
                    for &(dx, dy, len) in TICK {
                        px(
                            ui,
                            o.x + CHECK_X + 3.0 + dx,
                            o.y + y + 6.0 + dy,
                            len,
                            1.0,
                            t.tick,
                        );
                    }
                }
                // The program's or Windows item's own icon, between the check box and the name;
                // a part of its group's program (Firefox's Cookies) has none.
                if let (Some(k), Some(x)) = (icon, layout.icon) {
                    let r = icon_rect(at(x, y));
                    crate::appicons::draw(ui, k, r);
                    if !built {
                        // Faded into the list, as Windows draws the icon of what is off.
                        let veil = t.left_bg.gamma_multiply(0.55);
                        ui.painter().rect_filled(r, 0.0, veil);
                    }
                }
                let w = text::width(ui, name, UI);
                let ink = match (built, on) {
                    (false, _) => t.item_unbuilt,
                    (true, true) => t.item_on,
                    (true, false) => t.item_off,
                };
                let (fg, bg) = row.colors(ink, t.left_bg);
                // The selection covers the name only, 2 px around it, as without an icon.
                let lit = Rect::from_min_size(at(layout.text - 2.0, y), vec2(w + 4.0, ROW_H));
                row.fill(ui, lit, bg);
                // A long name is cut at the list's edge (its clip), as before.
                text::draw_unclipped(ui, at(layout.text, y + 2.0), name, UI, fg, bg);
                if row.caret {
                    list::focus_mark(ui, lit, fg);
                }
                row.ends_at(ui, lit.right());
                if at(layout.text, y).x + w > row.rect.right() {
                    cut.push((row.id, at(layout.text, y + 2.0), UI));
                }
            }
        }
    });
    // The pointer rests on a cut name: the whole name, over it.
    if let Some(&(id, pos, style)) = cut.iter().find(|c| Some(c.0) == out.tip) {
        list::tip(ui, pos, &name(id), style);
    }
    // On a row that isn't built yet: that; on one that loses something: what, under it; on a safe
    // one, what is good to know; and which part of it isn't built yet.
    if let Some((_, pos, what)) = said.iter().find(|l| Some(l.0) == out.tip) {
        list::note(ui, *pos, what);
    }
    for (id, _, what) in &said {
        list::describe(ui, list.id, *id, &what.replace('\n', " "));
    }
    for id in unbuilt {
        list::off(ui, list.id, id);
    }
    list::dev(ui, state, "tree", list.id);
    if rows.is_empty() && st.custom.finding_apps() {
        text::draw(
            ui,
            at(135.0, TREE_TOP + 2.0),
            "Looking for installed applications...",
            UI,
            t.item_off,
            t.left_bg,
        );
    } else if tab == Tab::Applications && rows.is_empty() && st.custom.apps_failed() {
        // The search failed inside Mister Cleaner; the log says why.
        for (n, line) in [
            "The applications couldn't be listed.",
            "Click the tab to try again.",
        ]
        .into_iter()
        .enumerate()
        {
            text::draw(
                ui,
                at(135.0, TREE_TOP + 2.0 + ROW_H * n as f32),
                line,
                UI,
                t.item_off,
                t.left_bg,
            );
        }
    }

    // What the list asked for: a box ticks its row (a heading's its group); Space and the menu
    // tick what is selected.
    let (rows, ticks) = st.custom.rows(tab);
    let places = |ids: &[usize]| -> Vec<usize> {
        ids.iter().filter_map(|k| place.get(k).copied()).collect()
    };
    let mut set: Option<(Vec<usize>, bool)> = None;
    if !rows.is_empty() && !st.custom_tick.is_empty() {
        let items = items_of(rows, &std::mem::take(&mut st.custom_tick));
        set = Some((items.clone(), tick_all(ticks, &items)));
    }
    if let Some(id) = out.box_clicked {
        let items = items_of(rows, &places(&[id]));
        set = Some((items.clone(), tick_all(ticks, &items)));
    }
    if let Some(ids) = &out.space {
        let items = items_of(rows, &places(ids));
        set = Some((items.clone(), tick_all(ticks, &items)));
    }
    if let Some((command, ids)) = &out.command {
        let ids = &places(ids);
        set = match command {
            Command::Check => Some((items_of(rows, ids), true)),
            Command::Uncheck => Some((items_of(rows, ids), false)),
            Command::CheckGroup | Command::UncheckGroup => {
                let mut items: Vec<usize> =
                    ids.iter().flat_map(|i| group_items(rows, *i)).collect();
                items.sort_unstable();
                items.dedup();
                Some((items, *command == Command::CheckGroup))
            }
            _ => None,
        };
    }
    // While it cleans, or while the question's files are read, what is ticked stays as it was asked
    // about.
    if let Some((items, on)) = set.filter(|_| !st.clean.holds_ticks()) {
        st.custom.set(tab, &items, on);
    }
}

/// The panel before any Analyze: the bulb and two lines, in the middle of the panel however
/// large it is (whole pixels).
fn empty_state(ui: &Ui, p: Place) {
    let t = theme::get();
    let o = p.origin()
        + vec2(
            ((p.right(998.0) - p.x(998.0)) / 2.0).round(),
            ((p.bottom(572.0) - p.y(572.0)) / 2.0).round(),
        );
    // The reference's bulb ink is at (657, 295), 14 x 21; ours sits 5 px and 1 px into its box.
    crate::icons::draw(
        ui,
        &crate::icons::BULB,
        Rect::from_min_size(o + vec2(652.0, 294.0), vec2(24.0, 24.0)),
        t.icons.bulb,
    );
    text::draw_centered(
        ui,
        o.x + 664.0,
        o.y + 330.0,
        "Pick what to clean on the left, then click Analyze.",
        UI_BOLD,
        t.panel_text,
        t.content_bg,
    );
    text::draw_centered(
        ui,
        o.x + 664.0,
        o.y + 360.0,
        "Analyze only looks: it lists what could be cleaned and deletes nothing.",
        UI,
        t.panel_dim,
        t.content_bg,
    );
}

/// The bar above the panel (the reference's, measured while it analyzes: 628 x 12 at (330, 76))
/// and the share done, in bold, right of it. In a wider window the bar grows and the share keeps
/// its distance from the right edge.
fn progress_bar(ui: &Ui, p: Place, fraction: f32) {
    let t = theme::get();
    let o = p.origin();
    let (x, y, h) = (330.0, 76.0, 12.0);
    let w = p.right(x + 628.0) - p.x(x);
    let done = (w * fraction.clamp(0.0, 1.0)).round();
    px(ui, o.x + x, o.y + y, done, h, t.progress);
    px(ui, o.x + x + done, o.y + y, w - done, h, t.progress_track);
    let pct = format!("{}%", (fraction.clamp(0.0, 1.0) * 100.0).floor() as u32);
    text::draw_right(
        ui,
        p.right(990.0),
        o.y + 77.0,
        &pct,
        UI_BOLD,
        t.panel_text,
        t.content_bg,
    );
}

/// The panel's text lines: 18 px apart from (345, 116).
/// What the page says when Analyze didn't run; between the two, the reason.
const REFUSED: &str =
    "Analyze didn't run: Mister Cleaner can't make sure that it leaves its own files alone.";
const REFUSED_THEN: &str =
    "Nothing was changed. Once this is put right, close Mister Cleaner and start it again.";

/// `s` in lines that each `fit`, broken after a space or a `\`, else anywhere.
pub(super) fn lines(s: &str, fits: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let ends = rest.char_indices().map(|(at, c)| at + c.len_utf8());
        let fitting: Vec<usize> = ends
            .take_while(|end| fits(rest[..*end].trim_end()))
            .collect();
        // One character at least, however narrow the panel.
        let most = fitting.last().copied();
        let most = most.unwrap_or_else(|| rest.chars().next().map_or(1, char::len_utf8));
        let end = if most == rest.len() {
            most
        } else {
            let broken = fitting.iter().rev().copied();
            let mut broken = broken.filter(|end| rest[..*end].ends_with([' ', '\\']));
            broken.next().unwrap_or(most)
        };
        lines.push(rest[..end].trim_end().to_string());
        rest = rest[end..].trim_start();
    }
    lines
}

/// The left edge of the panel's lines of text.
const PANEL_TEXT_X: f32 = 345.0;

fn panel_line(ui: &Ui, o: Pos2, n: usize, s: &str, bold: bool) {
    let t = theme::get();
    let (style, color) = if bold {
        (UI_BOLD, t.panel_text)
    } else {
        (UI, t.panel_dim)
    };
    text::draw(
        ui,
        o + vec2(PANEL_TEXT_X, 116.0 + 18.0 * n as f32),
        s,
        style,
        color,
        t.content_bg,
    );
}

// The results table: a header, then a row per ticked item, columns right-aligned at these x.
const RES_HEAD_Y: f32 = 160.0;
/// The top of the results' header cells (a sorted or lit header fills from here to the line).
const RES_HEAD_TOP: f32 = 154.0;
const RES_TOP: f32 = 182.0;
const RES_BOTTOM: f32 = 566.0;
const COL_SIZE: f32 = 790.0;
const COL_FILES: f32 = 880.0;
const COL_REGISTRY: f32 = 985.0;

/// The results list's id (its keyboard focus is kept by it).
fn results_id() -> egui::Id {
    egui::Id::unique("custom-results")
}

/// A finding's cells as the table shows them: the item (with what it had to leave out), its
/// size, files and registry entries, or why it has none.
fn cells(f: &Finding) -> Vec<String> {
    let mut item = f.label.clone();
    if f.skipped > 0 {
        item.push_str(&format!(" ({} skipped)", count_text(f.skipped)));
    }
    if let Some(why) = no_numbers(f) {
        return vec![item, why];
    }
    if f.cut_short {
        item.push_str(&format!(" ({NOT_FINISHED})"));
    }
    if f.databases_stay {
        item.push_str(" (databases stay for now)");
    }
    vec![
        item,
        size_text(f.bytes),
        count_text(f.files),
        count_text(f.registry),
    ]
}

/// The results' header cells (Item, Size, Files, Registry): the band above the line under the
/// titles, split between the columns; the number columns end 16 px right of their titles, for
/// the sort chevron, and move left with them while the scroll bar shows (`shift`).
fn result_columns(o: Pos2, shift: f32) -> [crate::list::Column<'static>; 4] {
    let cell = |title, x0: f32, x1: f32| crate::list::Column {
        title,
        rect: Rect::from_min_max(o + vec2(x0, RES_HEAD_TOP), o + vec2(x1, RES_TOP - 4.0)),
        sortable: true,
    };
    [
        cell("Item", 331.0, COL_SIZE - 90.0 - shift),
        cell("Size", COL_SIZE - 90.0 - shift, COL_SIZE + 16.0 - shift),
        cell("Files", COL_SIZE + 16.0 - shift, COL_FILES + 16.0 - shift),
        cell("Registry", COL_FILES + 16.0 - shift, 997.0 - shift),
    ]
}

/// A finding's value in results column `col`, for the sort: the item's name, or its size in
/// bytes, files or registry entries; none for a row whose code isn't written yet.
fn sort_key(f: &Finding, col: usize) -> crate::list::SortKey {
    use crate::list::SortKey;
    let n = |v: u64| {
        if no_numbers(f).is_some() {
            SortKey::Missing
        } else {
            SortKey::Num(v as f64)
        }
    };
    match col {
        0 => SortKey::text(&f.label),
        1 => n(f.bytes),
        2 => n(f.files),
        _ => n(f.registry),
    }
}

/// The results' second line.
const NOTHING_DELETED: &str =
    "Nothing was deleted: Analyze only looks, and Run Cleaner isn't available yet.";

/// What a row of which nothing is done yet says in place of its numbers.
const NOT_YET: &str = "not in this version";

/// What is said of a row Analyze wasn't through with when it stopped.
const NOT_FINISHED: &str = "not finished";

/// What a row says in place of its numbers: zeros would read as "nothing to clean".
fn no_numbers(f: &Finding) -> Option<String> {
    if f.not_yet {
        Some(NOT_YET.to_owned())
    } else if f.cut_short && f.files == 0 && f.registry == 0 {
        Some(NOT_FINISHED.to_owned())
    } else {
        f.counted_in.as_ref().map(|other| {
            // Under the same heading, the other row's own name is enough.
            let name = match (f.label.split_once(" - "), other.split_once(" - ")) {
                (Some((heading, _)), Some((same, name))) if heading == same => name,
                _ => other,
            };
            format!("counted in \"{name}\"")
        })
    }
}

/// The results' first line when one of Analyze's limits stopped it.
const STOPPED_EARLY: &str = "Analyze stopped early: this isn't everything there is to clean.";

/// Which limit that was, and what the person can do; nothing after a cancel, their own choice.
fn stopped_text(stopped: Option<Stopped>) -> String {
    let limits = mcl_cleaners::Limits::default();
    let why = match stopped {
        None | Some(Stopped::Cancelled) => return String::new(),
        Some(Stopped::Targets) => format!(
            "It lists {} files and folders at most",
            count_text(limits.max_targets as u64)
        ),
        Some(Stopped::Entries) => format!(
            "It looks at {} files and folders at most",
            count_text(limits.max_entries)
        ),
        Some(Stopped::Time) => {
            format!("It takes {} seconds at most", limits.max_time.as_secs())
        }
    };
    format!(
        "{why}. Items marked \"{NOT_FINISHED}\" may hold more: to see it, tick fewer items and \
         analyze again."
    )
}

/// What the page says of the account's folders that weren't looked at.
fn left_out_text(folders: &[&str]) -> String {
    if folders.contains(&crate::cleaning::account::PROFILE) {
        return "Not looked at: your profile folder, as Windows didn't say where it is.".into();
    }
    match folders {
        [] => String::new(),
        [one] => format!(
            "Not looked at: your {one} folder. It isn't in a place of its own inside your \
             profile folder, so it may hold more than your own files."
        ),
        [first @ .., last] => format!(
            "Not looked at: your {} and {last} folders. They aren't in places of their own \
             inside your profile folder, so they may hold more than your own files.",
            first.join(", ")
        ),
    }
}

/// What Analyze found: a summary, then each ticked item's files, size and registry entries, in
/// the shared list ([`crate::list`]): rows are selected with the mouse and the keys, Ctrl+C or
/// the context menu copies them, and a scroll bar shows when they don't all fit.
fn results(
    ui: &mut Ui,
    p: Place,
    report: &Report,
    st: &mut crate::list::ListState,
    can_clean: bool,
) {
    use crate::list::{self, BarShow, Command, Geometry, List};
    let t = theme::get();
    let o = p.origin();
    // The table stretches: its bottom and right edges keep the reference's distance from the
    // window's, and the number columns move with the right edge (`grow`).
    let (right, bottom) = (p.right(997.0), p.bottom(RES_BOTTOM));
    let grow = p.right(0.0) - p.x(0.0);
    let summary = match report.stopped {
        None => format!(
            "Analysis done: {} to clean, {}, in {:.1} s.",
            plural(report.files(), "file", "files"),
            size_text(report.bytes()),
            report.elapsed.as_secs_f32()
        ),
        Some(Stopped::Cancelled) => {
            "Analysis cancelled: below is what it found until then.".to_string()
        }
        Some(_) => STOPPED_EARLY.to_string(),
    };
    panel_line(ui, o, 0, &summary, true);
    let note = if can_clean {
        "Nothing was deleted: Analyze only looks."
    } else {
        NOTHING_DELETED
    };
    panel_line(ui, o, 1, note, false);
    // Why it stopped early and the folders left out, if so; the table starts below them.
    let width = right - 12.0 - (o.x + PANEL_TEXT_X);
    let note: Vec<String> = [
        stopped_text(report.stopped),
        left_out_text(&report.left_out),
    ]
    .iter()
    .flat_map(|said| lines(said, |s| text::width(ui, s, UI) <= width))
    .collect();
    for (n, line) in note.iter().enumerate() {
        panel_line(ui, o, 2 + n, line, false);
    }
    let o = o + vec2(0.0, 18.0 * note.len() as f32);

    let all: Vec<usize> = (0..report.findings.len()).collect();
    // Shown in the headers' sort, each key worked out once per sort.
    let ids = st.sorted(&all, |id, col| sort_key(&report.findings[id], col));
    let geo = Geometry {
        area: Rect::from_min_max(o + vec2(331.0, RES_TOP), pos2(right, bottom)),
        rows: Rect::from_min_max(o + vec2(331.0, RES_TOP), pos2(right, bottom)),
        row_h: ROW_H,
        bar: Some((
            Rect::from_min_max(
                pos2(right - list::BAR_W, o.y + RES_TOP),
                pos2(right, bottom),
            ),
            BarShow::WhenNeeded,
        )),
    };
    // While the scroll bar shows, the numbers move left by its width; in a wider window they
    // move right with the right edge.
    let shift = if geo.bar_shown(ids.len()) {
        list::BAR_W
    } else {
        0.0
    } - grow;
    // The headers sort (#111): a click sorts by a column, then the other way, then not at all.
    let heads = list::header(ui, results_id(), &result_columns(o, shift), st);
    for (cell, (title, right)) in heads.iter().skip(1).zip([
        ("Size", COL_SIZE),
        ("Files", COL_FILES),
        ("Registry", COL_REGISTRY),
    ]) {
        text::draw_right(
            ui,
            o.x + right - shift,
            o.y + RES_HEAD_Y,
            title,
            UI_BOLD,
            t.panel_text,
            cell.bg(t.content_bg),
        );
    }
    text::draw(
        ui,
        o + vec2(345.0, RES_HEAD_Y),
        "Item",
        UI_BOLD,
        t.panel_text,
        heads[0].bg(t.content_bg),
    );
    px(
        ui,
        o.x + 331.0,
        o.y + RES_TOP - 4.0,
        right - (o.x + 331.0),
        1.0,
        t.panel_border,
    );

    // A row's cells, for type-ahead (by the name, first) and screen readers.
    let name = |id: usize| cells(&report.findings[id]).join(", ");
    let list = List {
        id: results_id(),
        label: "Results",
        geo,
        rows: &ids,
        levels: &[],
        check_box: &|_, _| None,
        checked: &|_| None,
        name: &name,
        menu: &[Command::Copy],
        take_keys: false,
    };
    // The rows whose names stop short of the numbers: where each name starts.
    let mut cut: Vec<(usize, Pos2)> = Vec::new();
    let out = list::show(ui, st, &list, |ui, row| {
        let f = &report.findings[row.id];
        let y = row.rect.top() - o.y;
        let instead = no_numbers(f);
        let ink = if instead.is_some() {
            t.panel_dim
        } else {
            t.panel_text
        };
        let (fg, bg) = row.colors(ink, t.content_bg);
        let (dim, _) = row.colors(t.panel_dim, t.content_bg);
        row.fill(ui, row.rect, bg);
        // A long name stops short of the first number.
        let clip = ui.clip_rect();
        ui.set_clip_rect(
            Rect::from_min_max(
                o + vec2(331.0, y),
                o + vec2(COL_SIZE - shift - 80.0, y + ROW_H),
            )
            .intersect(clip),
        );
        let cell = text::draw(ui, o + vec2(345.0, y + 2.0), &f.label, UI, fg, bg);
        let mut end = cell.max.x;
        // What it had to leave out (unreadable folders, links, unusable paths): its numbers may
        // be short, and a "0 bytes" may not mean empty. And whether it was looked at to the end.
        let mut notes = Vec::new();
        if f.skipped > 0 {
            notes.push(format!("({} skipped)", count_text(f.skipped)));
        }
        if f.cut_short && instead.is_none() {
            notes.push(format!("({NOT_FINISHED})"));
        }
        if !notes.is_empty() {
            end = text::draw(
                ui,
                pos2(cell.max.x + 6.0, o.y + y + 2.0),
                &notes.join(" "),
                UI,
                dim,
                bg,
            )
            .max
            .x;
        }
        ui.set_clip_rect(clip);
        row.ends_at(ui, end.min(o.x + COL_SIZE - shift - 80.0));
        if end > o.x + COL_SIZE - shift - 80.0 {
            cut.push((row.id, o + vec2(345.0, y + 2.0)));
        }
        if let Some(instead) = &instead {
            text::draw_right(
                ui,
                o.x + COL_REGISTRY - shift,
                o.y + y + 2.0,
                instead,
                UI,
                dim,
                bg,
            );
        } else {
            for (value, right) in [
                (size_text(f.bytes), COL_SIZE),
                (count_text(f.files), COL_FILES),
                (count_text(f.registry), COL_REGISTRY),
            ] {
                text::draw_right(ui, o.x + right - shift, o.y + y + 2.0, &value, UI, fg, bg);
            }
        }
        if row.caret {
            list::focus_mark(ui, row.rect, fg);
        }
    });
    // The pointer rests on a cut name: the whole name, over it.
    if let Some(&(id, pos)) = cut.iter().find(|c| Some(c.0) == out.tip) {
        let whole = cells(&report.findings[id]).swap_remove(0);
        list::tip(ui, pos, &whole, UI);
    }
    list::dev(ui, st, "results", list.id);
    if let Some(rows) = out.copy {
        let text = list::copy_text(&rows, |id| cells(&report.findings[id]));
        ui.ctx().copy_text(text);
    }
}

/// A size as people read it: "512 bytes", "4.2 KB", "35 MB", "1.3 GB".
pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return plural(bytes, "byte", "bytes");
    }
    let mut v = bytes as f64 / 1024.0;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if v < 10.0 {
        format!("{:.1} {}", (v * 10.0).floor() / 10.0, UNITS[u])
    } else {
        format!("{} {}", v.floor() as u64, UNITS[u])
    }
}

/// A count with thousands separated: "12,345".
pub fn count_text(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count_text(n), if n == 1 { one } else { many })
}

/// An action button; returns whether it was clicked.
pub(super) fn button(ui: &mut Ui, r: Rect, label: &str) -> bool {
    let t = theme::get();
    let resp = ui.interact(r, ui.scope_id().with(("cbtn", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label));
    let bg = if resp.hovered() {
        t.action_hover
    } else {
        t.action
    };
    px(ui, r.min.x, r.min.y, r.width(), r.height(), bg);
    text::draw_centered(
        ui,
        r.center().x,
        r.min.y + 9.0,
        label,
        UI_BOLD,
        t.action_text,
        bg,
    );
    resp.clicked()
}

// Run Cleaner is built and closed: it opens once it has cleaned and undone in the test machines. Until
// then only those have it on (`own_changes/door.rs`), and the stand-in of tests and debug builds.
const _: () = assert!(
    !crate::abilities::CLEAN && !crate::cleaning::clean::DELETING_FOR_GOOD,
    "not before its runs in the test machines (#19)"
);

/// A button that can't be pressed now: grey, with dark text. A screen reader finds it, as off.
pub(super) fn button_off(ui: &Ui, r: Rect, label: &str) {
    ui.interact(r, ui.scope_id().with(("cbtn", label)), Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, false, label));
    let t = theme::get();
    let bg = t.action_off_bg;
    px(ui, r.min.x, r.min.y, r.width(), r.height(), bg);
    text::draw_centered(
        ui,
        r.center().x,
        r.min.y + 9.0,
        label,
        UI_BOLD,
        t.action_off_text,
        bg,
    );
}

/// A row's 16 x 16 icon square, its top-left at `at`.
fn icon_rect(at: Pos2) -> Rect {
    Rect::from_min_size(at, vec2(16.0, 16.0))
}

/// A group's drawing (icons.rs `groups`).
fn group_drawing(icon: GroupIcon) -> &'static crate::icons::Icon {
    use crate::icons::groups as g;
    match icon {
        Registry => &g::REGISTRY,
        Browser => &g::BROWSER,
        Explorer => &g::EXPLORER,
        System => &g::SYSTEM,
        Advanced => &g::ADVANCED,
        Applications => &g::APPLICATIONS,
        Internet => &g::INTERNET,
        Utilities => &g::UTILITIES,
        Windows => &g::WINDOWS,
    }
}

/// A group's 16 x 16 icon.
pub(super) fn group_icon(ui: &Ui, at: Pos2, icon: GroupIcon) {
    crate::icons::draw(ui, group_drawing(icon), icon_rect(at), Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_people_read_them() {
        assert_eq!(size_text(0), "0 bytes");
        assert_eq!(size_text(1), "1 byte");
        assert_eq!(size_text(1023), "1,023 bytes");
        assert_eq!(size_text(1024), "1.0 KB");
        assert_eq!(size_text(4300), "4.1 KB");
        // Rounded down: a size is never shown larger than it is.
        assert_eq!(size_text(10 * 1024 - 1), "9.9 KB");
        assert_eq!(size_text(35 * 1024 * 1024 + 900_000), "35 MB");
        assert_eq!(size_text(1_395_864_371), "1.2 GB");
        assert!(size_text(u64::MAX).ends_with(" TB"));
    }

    /// A refused Analyze says why, in full, inside the panel: only the person can put it right.
    #[cfg(windows)]
    #[test]
    fn a_refused_analyze_shows_its_reason() {
        let ctx = egui::Context::default();
        let folder = r"C:\Users\someone\AppData\Local\A folder with a rather long name\".repeat(3);
        for reason in [
            "Windows doesn't say where %ProgramData% is".to_string(),
            format!("{folder}Temp passes through a link that leads nowhere"),
        ] {
            let mut st = PageState::default();
            st.custom.run = Run::Refused(mcl_cleaners::NotProtected(reason.clone()));
            frame(&ctx, &mut st, Vec::new());
            let drawn = text::take_drawn();
            let at = |s: &str| drawn.iter().position(|d| d.text == s).expect("drawn");
            let said = &drawn[at(REFUSED) + 1..at(REFUSED_THEN)];
            assert!(said.len() < 6, "{said:?}");
            let bare = |s: &str| s.replace(' ', "");
            let all: String = said.iter().map(|d| bare(&d.text)).collect();
            assert_eq!(all, bare(&reason));
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for d in &drawn[at(REFUSED)..=at(REFUSED_THEN)] {
                    let right = d.pos.x + text::width(ui, &d.text, d.style);
                    assert!(right < 998.0, "{d:?} ends at {right}");
                }
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn folders_left_out_are_named() {
        assert_eq!(
            left_out_text(&["Temp"]),
            "Not looked at: your Temp folder. It isn't in a place of its own inside your profile \
             folder, so it may hold more than your own files."
        );
        assert!(
            left_out_text(&["Documents", "Music", "Videos"]).starts_with(
                "Not looked at: your Documents, Music and Videos folders. They aren't in places"
            )
        );
        assert_eq!(
            left_out_text(&[crate::cleaning::account::PROFILE]),
            "Not looked at: your profile folder, as Windows didn't say where it is."
        );
    }

    /// The results say which folders of the account weren't looked at, inside the panel, and the
    /// table starts below that; without any, nothing moves.
    #[cfg(windows)]
    #[test]
    fn the_results_say_which_folders_were_left_out() {
        let ctx = egui::Context::default();
        let mut tops = Vec::new();
        for folders in [
            vec![],
            vec!["Temp"],
            vec![
                r"AppData\Roaming",
                r"AppData\Local",
                "Temp",
                "Documents",
                "Pictures",
            ],
        ] {
            let mut st = analyzed();
            let text = left_out_text(&folders);
            if let Run::Done(report) = &mut st.custom.run {
                report.left_out = folders.clone();
            }
            frame(&ctx, &mut st, Vec::new());
            let drawn = text::take_drawn();
            let at = |s: &str| drawn.iter().find(|d| d.text == s).expect("drawn").pos.y;
            let (note, table) = (at(NOTHING_DELETED), at("Item"));
            tops.push(table);
            if folders.is_empty() {
                continue;
            }
            let said: Vec<_> = drawn
                .iter()
                .filter(|d| d.pos.y > note && d.pos.y < table && d.pos.x >= PANEL_TEXT_X)
                .collect();
            let all: Vec<&str> = said.iter().map(|d| d.text.as_str()).collect();
            // A line can end after a `\` as well as after a space.
            assert_eq!(all.concat().replace(' ', ""), text.replace(' ', ""));
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for d in &said {
                    let right = d.pos.x + text::width(ui, &d.text, d.style);
                    assert!(right < 998.0, "{d:?} ends at {right}");
                }
            });
            out.textures_delta.clear();
        }
        assert_eq!(tops[0], RES_HEAD_Y);
        assert!(tops[0] < tops[1] && tops[1] <= tops[2], "{tops:?}");
    }

    /// A list that a limit cut short says so, why, and what to do, inside the panel; a row that
    /// wasn't finished is marked, and never shows zeros as if there were nothing (#159). A cancel
    /// marks the rows too, and needs no reason.
    #[cfg(windows)]
    #[test]
    fn results_cut_short_say_so() {
        let ctx = egui::Context::default();
        for (stopped, first, why) in [
            (Stopped::Targets, STOPPED_EARLY, "lists 300,000 files"),
            (Stopped::Entries, STOPPED_EARLY, "looks at 500,000 files"),
            (Stopped::Time, STOPPED_EARLY, "takes 60 seconds"),
            (Stopped::Cancelled, "Analysis cancelled", ""),
        ] {
            let mut st = analyzed();
            if let Run::Done(report) = &mut st.custom.run {
                report.stopped = Some(stopped);
                // The one of 9 KB was being looked at; the last one wasn't reached.
                report.findings[0].cut_short = true;
                report.findings[3] = Finding {
                    label: "d - not reached".into(),
                    cut_short: true,
                    ..Finding::default()
                };
            }
            frame(&ctx, &mut st, Vec::new());
            let drawn = text::take_drawn();
            let has = |s: &str| drawn.iter().any(|d| d.text.starts_with(s));
            assert!(has(first), "{stopped:?}: {drawn:?}");
            let top = |s: &str| drawn.iter().find(|d| d.text == s).expect("drawn").pos.y;
            let (note, table) = (top(NOTHING_DELETED), top("Item"));
            let said: Vec<_> = drawn
                .iter()
                .filter(|d| d.pos.y > note && d.pos.y < table && d.pos.x >= PANEL_TEXT_X)
                .collect();
            let all: Vec<&str> = said.iter().map(|d| d.text.as_str()).collect();
            let all = all.join(" ");
            assert_eq!(all.is_empty(), why.is_empty(), "{all}");
            assert!(all.contains(why), "{all}");
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for d in &said {
                    let right = d.pos.x + text::width(ui, &d.text, d.style);
                    assert!(right < 998.0, "{d:?} ends at {right}");
                }
            });
            out.textures_delta.clear();
            assert!(has("(not finished)") && has("9.0 KB"), "{stopped:?}");
            // Its numbers aren't zeros, but the words.
            let y = top("d - not reached");
            let row: Vec<&str> = (drawn.iter())
                .filter(|d| (d.pos.y - y).abs() < 1.0 && d.pos.x >= PANEL_TEXT_X)
                .map(|d| d.text.as_str())
                .collect();
            assert_eq!(row, ["d - not reached", NOT_FINISHED]);
        }
    }

    /// A row that cleans what a row above it cleans too says where its numbers are, on the page
    /// and in what is copied and sorted, and never shows zeros as if there were nothing.
    #[cfg(windows)]
    #[test]
    fn a_row_counted_in_another_says_so() {
        let row = |label: &str, other: Option<&str>| Finding {
            label: label.into(),
            counted_in: other.map(str::to_owned),
            ..Finding::default()
        };
        let history = Some("Internet Explorer - History");
        let shared = row("Internet Explorer - Recently Typed URLs", history);
        let words = "counted in \"History\"";
        assert_eq!(cells(&shared), [shared.label.as_str(), words]);
        assert!(matches!(
            sort_key(&shared, 1),
            crate::list::SortKey::Missing
        ));
        // Under another heading, the whole name.
        assert_eq!(
            cells(&row("Applications - Other", history))[1],
            "counted in \"Internet Explorer - History\""
        );
        // What Analyze didn't finish comes first: there may be more.
        let unfinished = Finding {
            cut_short: true,
            ..shared.clone()
        };
        assert_eq!(cells(&unfinished)[1], NOT_FINISHED);

        let ctx = egui::Context::default();
        let mut st = analyzed();
        if let Run::Done(report) = &mut st.custom.run {
            report.findings.push(shared);
        }
        frame(&ctx, &mut st, Vec::new());
        assert!(text::take_drawn().iter().any(|d| d.text == words));
    }

    #[test]
    fn a_long_text_breaks_after_a_space_or_a_backslash() {
        let ten = |s: &str| s.chars().count() <= 10;
        assert_eq!(lines("short", ten), ["short"]);
        assert_eq!(lines("one two three", ten), ["one two", "three"]);
        assert_eq!(lines(r"C:\ab\cdefgh i", ten), [r"C:\ab\", "cdefgh i"]);
        assert_eq!(lines("éééééééééééé", ten), ["éééééééééé", "éé"]);
        assert_eq!(lines("ab", |_| false), ["a", "b"]);
        assert_eq!(lines("", ten), [] as [&str; 0]);
    }

    /// #112: a tree row keeps its id when rows come or go around it, so the selection stays on
    /// it; a name met twice still gets two ids.
    #[test]
    fn tree_rows_keep_their_ids_when_the_rows_around_them_change() {
        let group = |name: &str| Row::Group {
            name: name.into(),
            kind: Kind::Applications,
            icon: None,
        };
        let item = |group: &str, label: &str| Row::Item {
            id: label.into(),
            group: group.into(),
            label: label.into(),
            default_on: false,
            loses: None,
            note: None,
            unread: false,
            defs: Vec::new(),
            reach: mcl_cleaners::reach::Reach::Whole,
            icon: None,
        };
        let before = [group("Utilities"), item("Utilities", "7-Zip")];
        let after = [
            group("Multimedia"),
            item("Multimedia", "VLC"),
            group("Utilities"),
            item("Utilities", "7-Zip"),
            item("Utilities", "7-Zip"),
        ];
        let (b, a) = (tree_keys(&before), tree_keys(&after));
        assert_eq!(b[0], a[2], "the heading");
        assert_eq!(b[1], a[3], "the item");
        assert_ne!(a[3], a[4], "the same name twice");
        let mut all = a.clone();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), a.len(), "every row its own id");
        // A heading and an item of the same words are two rows.
        assert_ne!(tree_keys(&[group("X")])[0], tree_keys(&[item("X", "X")])[0]);
    }

    #[test]
    fn counts_have_their_thousands_separated() {
        assert_eq!(count_text(0), "0");
        assert_eq!(count_text(999), "999");
        assert_eq!(count_text(1000), "1,000");
        assert_eq!(count_text(1_234_567), "1,234,567");
        assert_eq!(plural(1, "file", "files"), "1 file");
        assert_eq!(plural(2_000, "file", "files"), "2,000 files");
    }

    /// The first icon `k`'s sources give at 16 px, as the page shows it.
    #[cfg(windows)]
    fn icon_pixels(k: &crate::appicons::Known) -> Option<crate::appicons::Pixels> {
        use crate::appicons::{self as a, Source};
        a::resolve(k, &a::Live).iter().find_map(|s| match s {
            Source::Bundled(kind) => Some(a::bundled(*kind, 16)),
            _ => a::load(s, 16),
        })
    }

    /// The left column's rows as the page draws them at 100 %: icons, check boxes and labels at
    /// the page's own positions (x relative to the column's left edge, 106).
    #[cfg(windows)]
    fn render_rows(rows: &[Row], t: &theme::Theme) -> image::RgbaImage {
        let rgba = |c: Color32| image::Rgba([c.r(), c.g(), c.b(), 255]);
        let (w, h) = (214u32, rows.len() as u32 * ROW_H as u32);
        let mut im = image::RgbaImage::from_pixel(w, h, rgba(t.left_bg));
        let fill = |im: &mut image::RgbaImage, x: u32, y: u32, w: u32, h: u32, c: Color32| {
            for yy in y..(y + h).min(im.height()) {
                for xx in x..(x + w).min(im.width()) {
                    im.put_pixel(xx, yy, rgba(c));
                }
            }
        };
        let label_at =
            |im: &mut image::RgbaImage, x: i64, y: i64, s: &str, st: text::Style, fg: Color32| {
                let g = crate::win32::gdi_text(
                    s,
                    st.face,
                    st.px,
                    st.bold,
                    st.underline,
                    [fg.r(), fg.g(), fg.b()],
                    [t.left_bg.r(), t.left_bg.g(), t.left_bg.b()],
                    crate::win32::GDI_PAD,
                );
                let g = image::RgbaImage::from_raw(g.w as u32, g.h as u32, g.rgba).unwrap();
                image::imageops::overlay(im, &g, x - i64::from(crate::win32::GDI_PAD), y);
            };
        for (n, row) in rows.iter().enumerate() {
            let y = n as u32 * ROW_H as u32;
            let icon = match row {
                Row::Group { icon: Some(k), .. } | Row::Item { icon: Some(k), .. } => {
                    icon_pixels(k)
                }
                Row::Group { kind, .. } => {
                    let c = crate::icons::pixels(group_drawing(icon_of(*kind)), 16);
                    Some(crate::appicons::Pixels {
                        w: 16,
                        h: 16,
                        rgba: c
                            .pixels
                            .iter()
                            .flat_map(|p| p.to_srgba_unmultiplied())
                            .collect(),
                    })
                }
                Row::Item { .. } => None,
            };
            // x from the column's left edge, as the page places them.
            let col = |x: f32| (x - 106.0) as i64;
            let (icon_x, text_x) = match row {
                Row::Group { .. } => (Some(GROUP_ICON_X), GROUP_TEXT_X),
                Row::Item { icon, .. } => {
                    let l = item_layout(icon.is_some());
                    (l.icon, l.text)
                }
            };
            if let (Some(p), Some(x)) = (icon, icon_x) {
                let p = image::RgbaImage::from_raw(p.w, p.h, p.rgba).unwrap();
                image::imageops::overlay(&mut im, &p, col(x), i64::from(y));
            }
            match row {
                Row::Group { name, .. } => {
                    label_at(
                        &mut im,
                        col(text_x),
                        i64::from(y) + 2,
                        name,
                        UI_BOLD,
                        t.group_text,
                    );
                }
                Row::Item {
                    label, default_on, ..
                } => {
                    let bx = col(CHECK_X) as u32;
                    let side = CHECK_W as u32;
                    fill(&mut im, bx, y + 3, side, side, t.box_border);
                    fill(&mut im, bx + 1, y + 4, side - 2, side - 2, t.box_fill);
                    if *default_on {
                        for &(dx, dy, len) in TICK {
                            let x = (bx as f32 + 3.0 + dx) as u32;
                            fill(&mut im, x, y + 6 + dy as u32, len as u32, 1, t.tick);
                        }
                    }
                    let fg = if *default_on { t.item_on } else { t.item_off };
                    label_at(&mut im, col(text_x), i64::from(y) + 2, label, UI, fg);
                }
            }
        }
        im
    }

    /// The Applications tab's rows for this PC's programs, drawn as the page draws them at 100 %
    /// (light and dark), into the folder `MCL_ROW_RENDERS` names, for a person to look at. It
    /// shows the programs installed on this PC: it stays on the PC, never in the repository or a
    /// pull request. Which applications: the Winapp2 entries whose program the Uninstall entries
    /// list (no profile folder is looked at: no detection runs); their icons from those entries
    /// and App Paths. No window opens. Run by hand:
    /// `MCL_ROW_RENDERS=<folder> cargo test -p mcl-app this_pcs_application_rows -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "writes an image of this PC's programs for a person to look at"]
    fn this_pcs_application_rows() {
        use crate::cleaning::account::Account;
        use crate::cleaning::{catalog, icons};
        use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, WINDOWS_TAB_HEADINGS};
        let Some(dir) = std::env::var_os("MCL_ROW_RENDERS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        // This PC's account for its App Paths and Uninstall entries, with no folders: nothing
        // in the profile is looked at.
        let account = Account {
            env: mcl_cleaners::Env::new(),
            registry: Arc::new(mcl_cleaners::NoRegistry),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: crate::cleaning::account::protect(
                &std::env::temp_dir().join("Mister Cleaner tests, not made"),
            ),
            own: true,
            left_out: Vec::new(),
        };
        let installed = icons::installed(&account);
        let defs = &mcl_cleaners::definitions().items;
        let found: Vec<bool> = defs
            .iter()
            .map(|d| {
                // A browser heading by its bare name too, to show that one whose bare name is
                // another program's ("CCleaner") never takes that program's icon.
                let by_heading = catalog::kind_of(&d.application) == Kind::Browser
                    && icons::installed_as(&installed, icons::program_name(&d.application))
                        .is_some();
                d.source == mcl_cleaners::Source::Winapp2
                    && (by_heading || icons::installed_as(&installed, &d.name).is_some())
            })
            .collect();
        let mut rows = catalog::app_rows(
            PAGE_ITEMS,
            APP_GROUPS,
            WINDOWS_TAB_HEADINGS,
            defs,
            &found,
            mcl_cleaners::WinVer(10, 0),
        );
        icons::applications(&mut rows, defs, &account, &installed);
        for (name, t) in [("light", &theme::LIGHT), ("dark", &theme::DARK)] {
            render_rows(&rows, t)
                .save(dir.join(format!("applications-{name}.png")))
                .unwrap();
        }
        // The Windows tab, the same on every PC, is `windows_tab_rows`'s.
        println!(
            "{} application rows, {} programs installed",
            rows.len(),
            installed.len()
        );
    }

    /// A row without an icon of its own (a browser's parts) is laid out as before: the check
    /// box, then the name at x 155, as the measured reference.
    #[test]
    fn a_row_without_an_icon_keeps_the_references_layout() {
        assert_eq!(
            item_layout(false),
            ItemLayout {
                icon: None,
                text: 155.0
            }
        );
    }

    /// A row with an icon of its own: the icon where the name started, the name after it.
    #[test]
    fn a_rows_own_icon_sits_between_its_box_and_its_name() {
        let l = item_layout(true);
        let icon = l.icon.expect("an icon");
        // Right of the check box, with the gap the name had from it.
        assert_eq!(icon, ITEM_TEXT_X);
        assert!(icon >= CHECK_X + CHECK_W, "{icon}");
        // Left of the name, 16 px wide, then the gap of the app's other lists.
        assert_eq!(l.text, icon + 16.0 + 8.0);
        assert_eq!(l.text - item_layout(false).text, 24.0);
    }

    /// The gap between a row's icon and its name is the sub-page lists' (Tools, Options), from
    /// one constant: the two kinds of list can't drift apart.
    #[test]
    fn the_icon_to_name_gap_is_the_sub_page_lists() {
        let l = item_layout(true);
        assert_eq!(
            l.text - (l.icon.unwrap() + super::super::LIST_ICON),
            super::super::ICON_TEXT_GAP
        );
        assert_eq!(super::super::SUBNAV_TEXT_X - 12.0 - 16.0, 8.0);
    }

    /// One frame of the page at 100 %, in a window of the app's size, with `events`.
    #[cfg(windows)]
    /// One frame of the page with `events`; what it asked the window to do (copy text).
    fn frame(
        ctx: &egui::Context,
        st: &mut PageState,
        events: Vec<egui::Event>,
    ) -> Vec<egui::OutputCommand> {
        frame_at(ctx, st, None, events)
    }

    /// One frame, at `time` seconds if given.
    #[cfg(windows)]
    fn frame_at(
        ctx: &egui::Context,
        st: &mut PageState,
        time: Option<f64>,
        events: Vec<egui::Event>,
    ) -> Vec<egui::OutputCommand> {
        frame_in(ctx, st, vec2(1008.0, 751.0), time, events)
    }

    /// One frame in a window whose client area is `client` large.
    #[cfg(windows)]
    fn frame_in(
        ctx: &egui::Context,
        st: &mut PageState,
        client: egui::Vec2,
        time: Option<f64>,
        mut events: Vec<egui::Event>,
    ) -> Vec<egui::OutputCommand> {
        // The keys held, as Windows reports them with the events.
        let modifiers = events
            .iter()
            .find_map(|e| match e {
                egui::Event::Key { modifiers, .. }
                | egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or_default();
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, client)),
            time,
            events,
            ..Default::default()
        };
        // The content area, as the window gives it to the page.
        let area = Rect::from_min_max(pos2(106.0, 60.0), client.to_pos2() - vec2(0.0, 42.0));
        let mut out = ctx.run_ui(input, |ui| custom(ui, area, st));
        // No renderer takes the frame's textures (the labels' and icons'): let them go.
        out.textures_delta.clear();
        out.platform_output.commands
    }

    /// A left click at `p`: pressed in one frame, let go in the next (egui's click).
    #[cfg(windows)]
    fn click(ctx: &egui::Context, st: &mut PageState, p: Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(ctx, st, vec![egui::Event::PointerMoved(p), button(true)]);
        frame(ctx, st, vec![button(false)]);
    }

    /// #112: a click on a row's name or its own icon selects the row and ticks nothing; only its
    /// check box ticks it, and leaves the selection where it was. A heading's icon ticks its whole
    /// group. Replaces #109's test, which checked the old rule (a click anywhere on a row ticked
    /// it). The page runs headless (no window), on the Windows tab, which needs no search.
    #[cfg(windows)]
    #[test]
    fn a_click_on_a_name_or_icon_selects_and_only_the_box_ticks() {
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        frame(&ctx, &mut st, Vec::new());
        let rows = st.custom.rows(Tab::Windows).0.to_vec();
        let visible = ((TREE_BOTTOM - TREE_TOP) / ROW_H) as usize;
        let first = |icon: bool| {
            rows.iter()
                .take(visible)
                .position(|r| matches!(r, Row::Item { icon: i, .. } if i.is_some() == icon))
                .expect("such a row on the first page")
        };
        let (with, without) = (first(true), first(false));
        let ticks = |st: &PageState| st.custom.rows(Tab::Windows).1.to_vec();
        let keys = tree_keys(&rows);
        let selected = |st: &PageState| -> Vec<usize> {
            let picked = st.custom_lists[0].sel.ids_in(&keys);
            picked
                .iter()
                .filter_map(|k| keys.iter().position(|x| x == k))
                .collect()
        };
        let middle = |i: usize| TREE_TOP + i as f32 * ROW_H + ROW_H / 2.0;
        let l = item_layout(true);

        let before = ticks(&st);
        click(&ctx, &mut st, pos2(l.icon.unwrap() + 8.0, middle(with)));
        assert_eq!(ticks(&st), before, "a click on the icon ticks nothing");
        assert_eq!(selected(&st), [with]);
        click(
            &ctx,
            &mut st,
            pos2(item_layout(false).text + 10.0, middle(without)),
        );
        assert_eq!(ticks(&st), before, "a click on a name ticks nothing");
        assert_eq!(selected(&st), [without]);

        // The box ticks its row, and only it; the selection stays.
        click(&ctx, &mut st, pos2(CHECK_X + 6.0, middle(with)));
        let after = ticks(&st);
        assert_eq!(after[with], !before[with]);
        assert_eq!(
            after.iter().zip(&before).filter(|(a, b)| a != b).count(),
            1,
            "one row"
        );
        assert_eq!(selected(&st), [without]);

        // A heading's icon ticks its group: all on if any is off, then all off.
        let head = rows
            .iter()
            .position(|r| matches!(r, Row::Group { .. }))
            .unwrap();
        let group = group_items(&rows, head);
        click(&ctx, &mut st, pos2(GROUP_ICON_X + 8.0, middle(head)));
        assert!(group.iter().all(|i| ticks(&st)[*i]), "all on");
        click(&ctx, &mut st, pos2(GROUP_ICON_X + 8.0, middle(head)));
        assert!(group.iter().all(|i| !ticks(&st)[*i]), "all off");
    }

    /// #110: the tree stretches with the window. A row below where the reference's tree ends
    /// answers a click in a taller window, and not at the reference's size (the space under its
    /// tree is the left column's background there).
    #[cfg(windows)]
    #[test]
    fn a_taller_window_shows_more_of_the_tree() {
        // The first row whose middle is under the reference's tree, and its middle.
        let row = ((TREE_BOTTOM - TREE_TOP) / ROW_H).ceil() as usize;
        let y = TREE_TOP + row as f32 * ROW_H + ROW_H / 2.0;
        let at = pos2(item_layout(false).text + 10.0, y);
        for (client, reached) in [(vec2(1008.0, 669.0), false), (vec2(1400.0, 900.0), true)] {
            let ctx = egui::Context::default();
            let mut st = PageState::default();
            frame_in(&ctx, &mut st, client, None, Vec::new());
            let rows = st.custom.rows(Tab::Windows).0.to_vec();
            assert!(rows.len() > row, "{} rows", rows.len());
            let keys = tree_keys(&rows);
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            frame_in(
                &ctx,
                &mut st,
                client,
                None,
                vec![egui::Event::PointerMoved(at), button(true)],
            );
            frame_in(&ctx, &mut st, client, None, vec![button(false)]);
            let picked = st.custom_lists[0].sel.ids_in(&keys);
            assert_eq!(
                picked.contains(&keys[row]),
                reached,
                "row {row} at y {y} in a {}x{} window: selected {picked:?}",
                client.x,
                client.y
            );
        }
    }

    /// #112: Space ticks the selected rows (all on if any is off), the arrows move the selection,
    /// and the context menu's group commands tick a whole group.
    #[cfg(windows)]
    #[test]
    fn space_and_the_menu_tick_what_is_selected() {
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        frame(&ctx, &mut st, Vec::new());
        let rows = st.custom.rows(Tab::Windows).0.to_vec();
        let ticks = |st: &PageState| st.custom.rows(Tab::Windows).1.to_vec();
        let middle = |i: usize| TREE_TOP + i as f32 * ROW_H + ROW_H / 2.0;
        // The page opened with the heading selected and the list has the keys: Down to Internet
        // Explorer's first item, then Shift+Down. Both can be ticked in this version.
        for _ in 0..11 {
            frame(
                &ctx,
                &mut st,
                vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)],
            );
        }
        frame(
            &ctx,
            &mut st,
            vec![key(egui::Key::ArrowDown, egui::Modifiers::SHIFT)],
        );
        let keys = tree_keys(&rows);
        assert_eq!(st.custom_lists[0].sel.ids_in(&keys), [keys[11], keys[12]]);
        let before = ticks(&st);
        frame(
            &ctx,
            &mut st,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
        );
        let on = !(before[11] && before[12]);
        assert_eq!((ticks(&st)[11], ticks(&st)[12]), (on, on));
        frame(
            &ctx,
            &mut st,
            vec![key(egui::Key::Space, egui::Modifiers::NONE)],
        );
        assert_eq!((ticks(&st)[11], ticks(&st)[12]), (!on, !on));

        // The menu on the first of them: "Uncheck all in group" (its fourth item).
        let p = pos2(200.0, middle(11));
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(
            &ctx,
            &mut st,
            vec![egui::Event::PointerMoved(p), button(true)],
        );
        frame(&ctx, &mut st, vec![button(false)]);
        frame(&ctx, &mut st, Vec::new());
        let menu = st.custom_lists[0].menu_rect().expect("the menu is open");
        click(
            &ctx,
            &mut st,
            pos2(menu.left() + 30.0, menu.top() + 2.0 + 3.0 * 22.0 + 11.0),
        );
        let group = group_items(&rows, 11);
        assert!(group.len() > 2);
        assert!(group.iter().all(|i| !ticks(&st)[*i]));
    }

    /// The group rows don't move: icon in the left column, bold name at the check boxes' x.
    #[test]
    fn group_rows_keep_their_place() {
        assert_eq!(GROUP_ICON_X, 113.0);
        assert_eq!(GROUP_TEXT_X, CHECK_X);
    }

    /// Every row of the Windows tab, drawn as the page draws them at 100 % (light and dark), into
    /// the folder `MCL_ROW_RENDERS` names, for a person to look at, and for a pull request's
    /// before and after: the tab lists Windows' own items with Windows' own icons, the same on
    /// every PC (unlike the Applications tab's render above). No window opens. Run by hand:
    /// `MCL_ROW_RENDERS=<folder> cargo test -p mcl-app windows_tab_rows -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "writes images of the Windows tab's rows for a person to look at"]
    fn windows_tab_rows() {
        let Some(dir) = std::env::var_os("MCL_ROW_RENDERS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rows = crate::cleaning::catalog::windows_rows(true);
        for (name, t) in [("light", &theme::LIGHT), ("dark", &theme::DARK)] {
            render_rows(&rows, t)
                .save(dir.join(format!("windows-tab-{name}.png")))
                .unwrap();
        }
        println!("{} Windows tab rows", rows.len());
    }

    /// One notch of the mouse wheel, toward the end of the list.
    #[cfg(windows)]
    fn wheel_down() -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, -1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// #112: the wheel over a row of the Windows tab scrolls the list.
    #[cfg(windows)]
    #[test]
    fn the_wheel_over_a_row_scrolls_the_tree() {
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        let over_row = pos2(200.0, TREE_TOP + 3.0 * ROW_H + ROW_H / 2.0);
        frame(&ctx, &mut st, vec![egui::Event::PointerMoved(over_row)]);
        frame(&ctx, &mut st, vec![wheel_down()]);
        assert!(st.custom_lists[0].scroll > 0, "the tree didn't scroll");
    }

    /// A finished Analyze with four findings: sizes whose text sorts differently from their
    /// bytes, and a row whose code isn't written yet.
    fn analyzed() -> PageState {
        let finding = |label: &str, bytes: u64, files: u64, not_yet: bool| Finding {
            label: label.to_string(),
            files,
            bytes,
            not_yet,
            ..Finding::default()
        };
        let mut st = PageState::default();
        st.custom.run = Run::Done(Report {
            findings: vec![
                finding("b - nine KB", 9 * 1024, 2, false),
                finding("C - not yet", 0, 0, true),
                finding("a - ten bytes", 10, 1, false),
                finding("d - 1.5 MB", 1_572_864, 30, false),
            ],
            stopped: None,
            elapsed: std::time::Duration::from_millis(100),
            left_out: Vec::new(),
        });
        st
    }

    /// The results as copied after Ctrl+A and Ctrl+C: their names, in the order shown.
    #[cfg(windows)]
    fn copied_names(ctx: &egui::Context, st: &mut PageState) -> Vec<String> {
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(ctx, st, vec![key(egui::Key::A)]);
        let out = frame(ctx, st, vec![egui::Event::Copy]);
        let text = out
            .iter()
            .find_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .expect("nothing copied");
        text.split("\r\n")
            .map(|line| line.split('\t').next().unwrap_or("").to_string())
            .collect()
    }

    /// #111: a click on Size sorts the results by their bytes (not by the text shown), again the
    /// other way, a third time back to Analyze's order; the row that has no size comes last both
    /// ways; Copy gives the rows in the order shown.
    #[cfg(windows)]
    #[test]
    fn the_results_sort_by_size_in_bytes_with_missing_values_last() {
        let ctx = egui::Context::default();
        let mut st = analyzed();
        frame(&ctx, &mut st, vec![]);
        // A click in the table gives it the keys.
        click(&ctx, &mut st, pos2(400.0, RES_TOP + ROW_H / 2.0));
        let size = result_columns(Pos2::ZERO, 0.0)[1].rect.center();
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        click(&ctx, &mut st, size);
        assert_eq!(st.custom_results.sort, Some((1, true)));
        // The header's click left the keys in the table.
        assert!(ctx.memory(|m| m.has_focus(results_id())));
        assert_eq!(
            copied_names(&ctx, &mut st),
            names(&["a - ten bytes", "b - nine KB", "d - 1.5 MB", "C - not yet"])
        );
        click(&ctx, &mut st, size);
        assert_eq!(
            copied_names(&ctx, &mut st),
            names(&["d - 1.5 MB", "b - nine KB", "a - ten bytes", "C - not yet"])
        );
        click(&ctx, &mut st, size);
        assert_eq!(st.custom_results.sort, None);
        assert_eq!(
            copied_names(&ctx, &mut st),
            names(&["b - nine KB", "C - not yet", "a - ten bytes", "d - 1.5 MB"])
        );
    }

    /// #111: the Item column sorts by name without regard to case, and a new Analyze, by its
    /// button, keeps that sort: the results' list starts afresh (no selection, at the top) and
    /// the new results come in the same order. Analyze runs on a test profile in a temporary
    /// folder, with its own account and definitions, never on this PC's profile.
    #[cfg(windows)]
    #[test]
    fn the_results_sort_by_name_and_a_new_analyze_keeps_the_sort() {
        use crate::cleaning::account::{Account, memory_registry, test_env};
        fn defs() -> &'static [mcl_cleaners::Item] {
            static DEFS: std::sync::OnceLock<Vec<mcl_cleaners::Item>> = std::sync::OnceLock::new();
            DEFS.get_or_init(|| {
                mcl_cleaners::winapp2::parse(
                    "fixture.ini",
                    "[Delta Logs *]\nLangSecRef=3024\nDefault=True\nDetectFile=%ProgramFiles%\\Delta\n\
                     FileKey1=%LocalAppData%\\Delta|*.log\n",
                )
                .items
            })
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        std::fs::create_dir_all(root.join(r"Program Files\Delta")).unwrap();
        let account = Account {
            env: test_env(&root),
            registry: Arc::new(memory_registry("")),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: crate::cleaning::account::protect(
                &std::env::temp_dir().join("Mister Cleaner tests, not made"),
            ),
            own: false,
            left_out: Vec::new(),
        };
        let ctx = egui::Context::default();
        let mut st = analyzed();
        let shown = std::mem::replace(&mut st.custom.run, Run::Idle);
        st.custom = crate::cleaning::Custom::new(defs, Some(Arc::new(account)));
        st.custom.run = shown;
        frame(&ctx, &mut st, vec![]);
        click(&ctx, &mut st, pos2(400.0, RES_TOP + ROW_H / 2.0));
        click(
            &ctx,
            &mut st,
            result_columns(Pos2::ZERO, 0.0)[0].rect.center(),
        );
        assert_eq!(
            copied_names(&ctx, &mut st),
            ["a - ten bytes", "b - nine KB", "C - not yet", "d - 1.5 MB"]
        );

        // Analyze again, by its button: measured at y 598 on the reference, it keeps its distance
        // from the bottom of the test's window, 82 px taller (#110). Written out, not worked out
        // with the page's own helper, which could be wrong in both.
        click(&ctx, &mut st, pos2(390.0, 680.0));
        assert!(
            !matches!(st.custom.run, Run::Done(_)),
            "the button started a new Analyze"
        );
        assert_eq!(st.custom_results.sort, Some((0, true)), "the sort kept");
        assert_eq!(st.custom_results.scroll, 0);
        assert!(st.custom_results.sel.ids_in(&[0, 1, 2, 3]).is_empty());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !matches!(st.custom.run, Run::Done(_)) {
            assert!(std::time::Instant::now() < until, "Analyze still running");
            std::thread::sleep(std::time::Duration::from_millis(10));
            frame(&ctx, &mut st, vec![]);
        }
        frame(&ctx, &mut st, vec![]);
        // The new results, shown in the kept sort: by name, ascending (a click in the table
        // gives it the keys back from the button).
        click(&ctx, &mut st, pos2(400.0, RES_TOP + ROW_H / 2.0));
        let names = copied_names(&ctx, &mut st);
        assert!(names.len() > 1, "results: {names:?}");
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let keys = crate::list::text_keys(&names);
        assert!(
            keys.windows(2).all(|w| w[0] <= w[1]),
            "sorted by name: {names:?}"
        );
    }

    #[test]
    fn every_kind_of_group_has_an_icon() {
        for kind in [
            Kind::Browser,
            Kind::Explorer,
            Kind::System,
            Kind::Advanced,
            Kind::Applications,
            Kind::Internet,
            Kind::Multimedia,
            Kind::Utilities,
            Kind::Windows,
        ] {
            let _ = icon_of(kind);
        }
    }

    /// A row of which a part isn't built keeps its numbers, and says which part they are without.
    #[test]
    fn a_result_says_that_databases_stay() {
        let f = Finding {
            label: "Firefox - Cookies".into(),
            databases_stay: true,
            ..Finding::default()
        };
        let cells = cells(&f);
        assert_eq!(cells[0], "Firefox - Cookies (databases stay for now)");
        assert!(cells.len() > 2, "its numbers: {cells:?}");
    }

    /// #112: a result's name cut short of the numbers shows whole over itself once the pointer
    /// rests on it; a name that fits shows no tip.
    #[cfg(windows)]
    #[test]
    fn a_cut_result_name_shows_whole_when_the_pointer_rests_on_it() {
        let finding = |label: String| Finding {
            label,
            files: 1,
            bytes: 10,
            ..Finding::default()
        };
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        st.custom.run = Run::Done(Report {
            findings: vec![finding("Long ".repeat(40)), finding("Short".into())],
            stopped: None,
            elapsed: std::time::Duration::from_millis(100),
            left_out: Vec::new(),
        });
        let tip_shown = |ctx: &egui::Context| {
            ctx.memory(|m| {
                m.areas().is_visible(&egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::unique("mcl-list-tip"),
                ))
            })
        };
        let row = |i: usize| pos2(400.0, RES_TOP + i as f32 * ROW_H + ROW_H / 2.0);
        frame_at(&ctx, &mut st, Some(0.0), Vec::new());
        frame_at(
            &ctx,
            &mut st,
            Some(0.1),
            vec![egui::Event::PointerMoved(row(0))],
        );
        assert!(!tip_shown(&ctx), "not at once");
        frame_at(&ctx, &mut st, Some(0.7), Vec::new());
        frame_at(&ctx, &mut st, Some(0.72), Vec::new());
        assert!(tip_shown(&ctx), "the cut name, whole");
        frame_at(
            &ctx,
            &mut st,
            Some(0.8),
            vec![egui::Event::PointerMoved(row(1))],
        );
        frame_at(&ctx, &mut st, Some(1.5), Vec::new());
        frame_at(&ctx, &mut st, Some(1.52), Vec::new());
        assert!(!tip_shown(&ctx), "a name that fits has none");
    }

    /// #149: the pointer resting on an item that loses something shows what goes, under its name;
    /// a safe item shows nothing, or what is good to know. The keys show it on the focused row. Screen readers get the same sentence as the row's description.
    #[cfg(windows)]
    #[test]
    fn an_item_that_loses_something_says_what() {
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        let note_shown = |ctx: &egui::Context| {
            ctx.memory(|m| {
                m.areas().is_visible(&egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::unique("mcl-list-note"),
                ))
            })
        };
        let place = |st: &PageState, label: &str| {
            st.custom
                .rows(Tab::Windows)
                .0
                .iter()
                .position(|r| matches!(r, Row::Item { label: l, .. } if l == label))
                .unwrap()
        };
        let row = |i: usize| pos2(180.0, TREE_TOP + i as f32 * ROW_H + ROW_H / 2.0);
        let (cookies, cache) = (place(&st, "Cookies"), place(&st, "Internet Cache"));
        frame_at(&ctx, &mut st, Some(0.0), Vec::new());
        let over = |i: usize| vec![egui::Event::PointerMoved(row(i))];
        frame_at(&ctx, &mut st, Some(0.1), over(cookies));
        assert!(!note_shown(&ctx), "not at once");
        frame_at(&ctx, &mut st, Some(0.7), Vec::new());
        frame_at(&ctx, &mut st, Some(0.72), Vec::new());
        assert!(note_shown(&ctx), "Cookies: what goes");
        frame_at(&ctx, &mut st, Some(0.8), over(cache));
        frame_at(&ctx, &mut st, Some(1.5), Vec::new());
        frame_at(&ctx, &mut st, Some(1.52), Vec::new());
        assert!(!note_shown(&ctx), "Internet Cache is safe");
        let temporary = place(&st, "Temporary Files");
        frame_at(&ctx, &mut st, Some(1.6), over(temporary));
        frame_at(&ctx, &mut st, Some(2.2), Vec::new());
        frame_at(&ctx, &mut st, Some(2.22), Vec::new());
        assert!(note_shown(&ctx), "Temporary Files: what stays");
        let unbuilt = place(&st, "Last Download Location");
        frame_at(&ctx, &mut st, Some(2.3), over(cache));
        frame_at(&ctx, &mut st, Some(2.9), Vec::new());
        frame_at(&ctx, &mut st, Some(2.92), Vec::new());
        assert!(!note_shown(&ctx));
        frame_at(&ctx, &mut st, Some(3.0), over(unbuilt));
        frame_at(&ctx, &mut st, Some(3.6), Vec::new());
        frame_at(&ctx, &mut st, Some(3.62), Vec::new());
        assert!(note_shown(&ctx), "not built yet");

        // The keys alone: down from the first heading to the first item that loses something.
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        let key = |key: egui::Key| {
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        frame_at(&ctx, &mut st, Some(0.0), Vec::new());
        frame_at(&ctx, &mut st, Some(0.1), key(egui::Key::Home));
        for i in 0..cookies {
            let t = 0.2 + i as f64 / 100.0;
            frame_at(&ctx, &mut st, Some(t), key(egui::Key::ArrowDown));
        }
        assert!(!note_shown(&ctx), "not at once");
        frame_at(&ctx, &mut st, Some(1.5), Vec::new());
        frame_at(&ctx, &mut st, Some(1.52), Vec::new());
        assert!(note_shown(&ctx), "Cookies has the focus: what goes");
        frame_at(&ctx, &mut st, Some(1.6), key(egui::Key::Home));
        frame_at(&ctx, &mut st, Some(2.5), Vec::new());
        frame_at(&ctx, &mut st, Some(2.52), Vec::new());
        assert!(!note_shown(&ctx), "a heading has none");

        // As a screen reader's first frame gives the rows: what is said of one, and whether it is off.
        let read = |label: &str| {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let mut st = PageState::default();
            let mut found = None;
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
                    ..Default::default()
                };
                let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
                let mut out = ctx.run_ui(input, |ui| custom(ui, area, &mut st));
                out.textures_delta.clear();
                let update = out.platform_output.accesskit_update.take().unwrap();
                found = update
                    .nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label))
                    .map(|(_, n)| (n.description().map(str::to_string), n.is_disabled()));
            }
            found.unwrap_or_else(|| panic!("no row {label}"))
        };
        let described = |label: &str| read(label).0;
        assert_eq!(read("Internet Cache"), (None, false));
        // One that isn't built yet says only that, and is off.
        assert_eq!(
            read("Last Download Location"),
            (Some("Not built yet.".to_owned()), true)
        );
        assert!(described("Temporary Files").is_some());
        // What is kept in a database is off too, and says why: not what would be lost.
        const DATABASE: &str = "Not in this version: this is kept in a database, and Mister Cleaner leaves databases alone for now.";
        for label in ["Cookies", "Internet History", "Compact Databases"] {
            assert_eq!(read(label), (Some(DATABASE.to_owned()), true), "{label}");
        }
    }

    /// An item that nothing does the job of can't be ticked, whichever way it is tried, and says
    /// that it isn't built yet; its group's others are ticked without it. All of them are tried,
    /// so an item that has neither a definition nor code of ours and still can be ticked fails.
    #[cfg(windows)]
    #[test]
    fn an_item_that_is_not_built_can_not_be_ticked() {
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        let rows = st.custom.rows(Tab::Windows).0.to_vec();
        let ticks = |st: &PageState| st.custom.rows(Tab::Windows).1.to_vec();
        // Tall enough for every row.
        let client = vec2(1008.0, 669.0 + rows.len() as f32 * ROW_H);
        frame_in(&ctx, &mut st, client, None, Vec::new());
        let middle = |i: usize| TREE_TOP + i as f32 * ROW_H + ROW_H / 2.0;
        let press = |st: &mut PageState, p: Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            let moved = egui::Event::PointerMoved(p);
            frame_in(&ctx, st, client, None, vec![moved, button(true)]);
            frame_in(&ctx, st, client, None, vec![button(false)]);
        };
        let space = || {
            vec![egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        // Told here again, without the rule the page asks: no definition, or a job in a database.
        const IN_A_DATABASE: [&str; 5] = [
            "mcl/edge/cookies",
            "mcl/edge/internet-history",
            "mcl/edge/saved-form-information",
            "mcl/edge/saved-passwords",
            "mcl/edge/compact-databases",
        ];
        let nothing = |row: &Row| match row {
            Row::Item { id, defs, .. } => {
                IN_A_DATABASE.contains(&id.as_str())
                    || (defs.is_empty() && mcl_cleaners::page::own_code(id).is_none())
            }
            Row::Group { .. } => false,
        };
        let before = ticks(&st);
        let mut met = 0;
        for i in (0..rows.len()).filter(|i| nothing(&rows[*i])) {
            assert!(!before[i], "{:?} starts ticked", rows[i]);
            press(&mut st, pos2(CHECK_X + 6.0, middle(i)));
            assert_eq!(ticks(&st), before, "its box: {:?}", rows[i]);
            press(&mut st, pos2(item_layout(true).text + 4.0, middle(i)));
            frame_in(&ctx, &mut st, client, None, space());
            assert_eq!(ticks(&st), before, "Space: {:?}", rows[i]);
            st.custom.set(Tab::Windows, &[i], true);
            assert_eq!(ticks(&st), before, "asked for: {:?}", rows[i]);
            met += 1;
        }
        assert!(met > 0);
        assert_eq!(st.custom.ticks_to_save(), None);
        // A heading's icon: all its others on, then all off, though those stay off.
        for head in (0..rows.len()).filter(|i| matches!(rows[*i], Row::Group { .. })) {
            let group: Vec<usize> = (head + 1..rows.len())
                .take_while(|i| matches!(rows[*i], Row::Item { .. }))
                .collect();
            for on in [true, false] {
                press(&mut st, pos2(GROUP_ICON_X + 8.0, middle(head)));
                for &i in &group {
                    assert_eq!(ticks(&st)[i], on && !nothing(&rows[i]), "{:?}", rows[i]);
                }
            }
        }
        // Nothing of them is handed to Analyze.
        let all: Vec<usize> = (0..rows.len()).collect();
        st.custom.set(Tab::Windows, &all, true);
        assert_eq!(
            st.custom.selected().len(),
            rows.iter()
                .filter(|r| matches!(r, Row::Item { .. }) && !nothing(r))
                .count()
        );
    }

    /// #112: Ctrl+A on the page selects every row of its tree, even while another control has
    /// the keys (the tree wasn't clicked); the tree takes them.
    #[cfg(windows)]
    #[test]
    fn ctrl_a_on_the_page_selects_the_whole_tree() {
        let ctx = egui::Context::default();
        let mut st = PageState::default();
        frame(&ctx, &mut st, Vec::new());
        let elsewhere = egui::Id::unique("another control");
        ctx.memory_mut(|m| m.request_focus(elsewhere));
        frame(&ctx, &mut st, Vec::new());
        frame(
            &ctx,
            &mut st,
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        let keys = tree_keys(st.custom.rows(Tab::Windows).0);
        assert_eq!(st.custom_lists[0].sel.ids_in(&keys), keys);
        assert!(ctx.memory(|m| m.has_focus(tree_id(0))));
    }
}
