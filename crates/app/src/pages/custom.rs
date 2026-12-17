//! Custom Clean: the Windows and Applications lists of what to clean, and the results panel.
//! Positions are client-area pixels (the content area starts at x 106, y 60), measured from the
//! reference screen (docs/spec/).

use egui::{Color32, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::PageState;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

/// One row of a list: a group header (with its icon) or a check box item with its default.
pub enum Row {
    Group(&'static str, GroupIcon),
    Item(&'static str, bool),
}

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
use Row::{Group as G, Item as I};

pub const CUSTOM_WINDOWS: &[Row] = &[
    G("Microsoft Edge", Browser),
    I("Internet Cache", true),
    I("Cookies", true),
    I("Internet History", true),
    I("Download History", true),
    I("Last Download Location", true),
    I("Session", false),
    I("Saved Form Information", false),
    I("Saved Passwords", false),
    I("Compact Databases", false),
    G("Internet Explorer", Browser),
    I("Temporary Internet Files", true),
    I("History", true),
    I("Cookies", true),
    I("Recently Typed URLs", true),
    I("Index.dat files", true),
    I("Last Download Location", true),
    I("Autocomplete Form History", false),
    I("Saved Passwords", false),
    G("Windows Explorer", Explorer),
    I("Recent Documents", false),
    I("Run (in Start Menu)", true),
    I("Other Explorer MRUs", false),
    I("Thumbnail Cache", true),
    I("Taskbar Jump Lists", true),
    I("Network Passwords", false),
    G("System", System),
    I("Empty Recycle Bin", true),
    I("Temporary Files", true),
    I("Clipboard", true),
    I("Memory Dumps", true),
    I("Chkdsk File Fragments", true),
    I("Windows Log Files", true),
    I("Windows Error Reporting", false),
    I("DNS Cache", true),
    I("Font Cache", false),
    I("Start Menu Shortcuts", false),
    I("Desktop Shortcuts", false),
    G("Advanced", Advanced),
    I("Windows Event Logs", false),
    I("Old Prefetch data", false),
    I("Menu Order Cache", false),
    I("Tray Notifications Cache", false),
    I("Window Size/Location Cache", false),
    I("Environment Path", false),
    I("User Assist History", false),
    I("IIS Log Files", false),
    I("Old Windows Installation", false),
    I("Custom Files and Folders", false),
    I("Wipe Free Space", false),
];

pub const CUSTOM_APPS: &[Row] = &[
    G("Firefox", Browser),
    I("Internet Cache", true),
    I("Internet History", true),
    I("Cookies", true),
    I("Download History", true),
    I("Session", false),
    I("Saved Form Information", false),
    I("Saved Passwords", false),
    I("Compact Databases", false),
    G("Google Chrome", Browser),
    I("Internet Cache", true),
    I("Internet History", true),
    I("Cookies", true),
    I("Download History", true),
    I("Last Download Location", true),
    I("Session", false),
    I("Saved Form Information", false),
    I("Saved Passwords", false),
    I("Compact Databases", false),
    G("Applications", Applications),
    I("Office", true),
    I("Media players", true),
    G("Internet", Internet),
    I("Downloaders", true),
    G("Utilities", Utilities),
    I("Archivers", true),
    G("Windows", Windows),
    I("Paint", true),
    I("WordPad", true),
];

pub fn defaults(rows: &[Row]) -> Vec<bool> {
    rows.iter().map(|r| matches!(r, I(_, true))).collect()
}

// Geometry (client pixels).
const TREE_TOP: f32 = 102.0;
pub(super) const ROW_H: f32 = 18.0;
const TREE_BOTTOM: f32 = 621.0;
const SB_X: f32 = 303.0;
const SB_W: f32 = 17.0;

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
    let o = r.min - vec2(106.0, 60.0);
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);

    // Left column background and the two tabs.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), t.left_bg);
    for (i, label) in ["Windows", "Applications"].into_iter().enumerate() {
        let x0 = 106.0 + 109.0 * i as f32;
        let tab = Rect::from_min_size(at(x0, 60.0), vec2(109.0, 36.0));
        if ui
            .interact(tab, ui.scope_id().with(("ctab", i)), Sense::click())
            .clicked()
            && st.custom_tab != i
        {
            st.custom_tab = i;
            st.custom_scroll = 0;
        }
        let on = st.custom_tab == i;
        let bg = if on { t.left_bg } else { t.tab_off };
        ui.painter().rect_filled(tab, 0.0, bg);
        if on {
            px(ui, tab.min.x, tab.min.y, tab.width(), 2.0, t.tab_line);
        }
        text::draw_centered(ui, tab.center().x, o.y + 71.0, label, UI, t.tab_text, bg);
    }

    // The tree.
    let (rows, states) = if st.custom_tab == 0 {
        (CUSTOM_WINDOWS, &mut st.custom_win)
    } else {
        (CUSTOM_APPS, &mut st.custom_app)
    };
    let visible = ((TREE_BOTTOM - TREE_TOP) / ROW_H).ceil() as usize;
    let max_scroll = rows.len().saturating_sub(visible - 1);
    let tree = Rect::from_min_max(at(106.0, 96.0), at(SB_X, TREE_BOTTOM));
    let resp = ui.interact(tree, ui.scope_id().with("ctree"), Sense::hover());
    if resp.hovered() {
        let wheel = ui.input(|i| i.smooth_scroll_delta.y);
        if wheel != 0.0 {
            let step = (-wheel / ROW_H).round() as isize;
            st.custom_scroll =
                (st.custom_scroll as isize + step).clamp(0, max_scroll as isize) as usize;
        }
    }
    let clip = ui.clip_rect();
    ui.set_clip_rect(tree.intersect(clip));
    for (vis, (i, row)) in rows.iter().enumerate().skip(st.custom_scroll).enumerate() {
        let y = TREE_TOP + vis as f32 * ROW_H;
        if y >= TREE_BOTTOM {
            break;
        }
        let row_rect = Rect::from_min_size(at(106.0, y), vec2(SB_X - 106.0, ROW_H));
        let click = ui.interact(
            row_rect,
            ui.scope_id().with(("crow", st.custom_tab, i)),
            Sense::click(),
        );
        if click.clicked() {
            st.custom_sel = Some(i);
            if let I(..) = row {
                states[i] = !states[i];
            }
        }
        let selected = st.custom_sel == Some(i);
        match row {
            G(name, icon) => {
                group_icon(ui, at(113.0, y), *icon);
                let w = text::width(ui, name, UI_BOLD);
                let (fg, bg) = if selected {
                    (t.select_text, t.select)
                } else {
                    (t.group_text, t.left_bg)
                };
                if selected {
                    px(ui, o.x + 133.0, o.y + y, w + 4.0, ROW_H, t.select);
                }
                text::draw(ui, at(135.0, y + 2.0), name, UI_BOLD, fg, bg);
            }
            I(name, _) => {
                let on = states[i];
                px(ui, o.x + 135.0, o.y + y + 3.0, 12.0, 12.0, t.box_border);
                px(ui, o.x + 136.0, o.y + y + 4.0, 10.0, 10.0, t.box_fill);
                if on {
                    for &(dx, dy, len) in TICK {
                        px(ui, o.x + 138.0 + dx, o.y + y + 6.0 + dy, len, 1.0, t.tick);
                    }
                }
                let w = text::width(ui, name, UI);
                let (fg, bg) = if selected {
                    (t.select_text, t.select)
                } else if on {
                    (t.item_on, t.left_bg)
                } else {
                    (t.item_off, t.left_bg)
                };
                if selected {
                    px(ui, o.x + 153.0, o.y + y, w + 4.0, ROW_H, t.select);
                }
                text::draw_unclipped(ui, at(155.0, y + 2.0), name, UI, fg, bg);
            }
        }
    }
    ui.set_clip_rect(clip);

    // Scroll bar: arrows at both ends, thumb in between.
    px(
        ui,
        o.x + SB_X,
        o.y + TREE_TOP,
        SB_W,
        TREE_BOTTOM - TREE_TOP,
        t.track,
    );
    chevron(ui, at(SB_X + 8.0, 107.0), true);
    chevron(ui, at(SB_X + 8.0, 614.0), false);
    // The track between the two 17 px arrow boxes; the thumb is sized as Win32 sizes it: the
    // track times one page of whole rows over all rows.
    let (track_top, track_bottom) = (TREE_TOP + SB_W, TREE_BOTTOM - SB_W);
    let span = track_bottom - track_top;
    let page = ((TREE_BOTTOM - TREE_TOP) / ROW_H).floor();
    let total = rows.len().max(1) as f32;
    let thumb_h = (span * page / total).floor().clamp(8.0, span);
    let thumb_y =
        track_top + ((span - thumb_h) * st.custom_scroll as f32 / max_scroll.max(1) as f32).round();
    px(ui, o.x + SB_X, o.y + thumb_y, SB_W, thumb_h, t.thumb);

    // Results panel and buttons (white area right of the list).
    let panel = Rect::from_min_max(at(330.0, 103.0), at(998.0, 572.0));
    ui.painter().rect_stroke(
        panel,
        0.0,
        egui::Stroke::new(1.0, t.panel_border),
        egui::StrokeKind::Inside,
    );
    // The reference's bulb ink is at (657, 295), 14 x 21; ours sits 5 px and 1 px into its box.
    crate::icons::draw(
        ui,
        &crate::icons::BULB,
        Rect::from_min_size(at(652.0, 294.0), vec2(24.0, 24.0)),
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
        "Analyze only looks: nothing is deleted until you click Run Cleaner.",
        UI,
        t.panel_dim,
        t.content_bg,
    );
    button(
        ui,
        Rect::from_min_max(at(330.0, 582.0), at(451.0, 614.0)),
        "Analyze",
    );
    button(
        ui,
        Rect::from_min_max(at(877.0, 582.0), at(998.0, 614.0)),
        "Run Cleaner",
    );
}

pub(super) fn button(ui: &mut Ui, r: Rect, label: &str) {
    let t = theme::get();
    let resp = ui.interact(r, ui.scope_id().with(("cbtn", label)), Sense::click());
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
}

/// A button that can't be pressed yet: grey, with dark text.
pub(super) fn button_off(ui: &Ui, r: Rect, label: &str) {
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

/// A scroll bar arrow's pixel runs (dx, dy, length) from its point, pointing up.
const ARROW_RUNS: &[(f32, f32, f32)] = &[
    (0.0, 0.0, 1.0),
    (-1.0, 1.0, 3.0),
    (-2.0, 2.0, 5.0),
    (-3.0, 3.0, 3.0),
    (1.0, 3.0, 3.0),
    (-3.0, 4.0, 2.0),
    (2.0, 4.0, 2.0),
    (-3.0, 5.0, 1.0),
    (3.0, 5.0, 1.0),
];

/// A scroll bar arrow with its point at `c`, pointing up or down.
fn chevron(ui: &Ui, c: Pos2, up: bool) {
    let arrow = theme::get().arrow;
    for &(dx, dy, len) in ARROW_RUNS {
        let y = if up { c.y + dy } else { c.y - dy };
        px(ui, c.x + dx, y, len, 1.0, arrow);
    }
}

/// A group's 16 x 16 icon.
pub(super) fn group_icon(ui: &Ui, at: Pos2, icon: GroupIcon) {
    use crate::icons::groups as g;
    let icon = match icon {
        Registry => &g::REGISTRY,
        Browser => &g::BROWSER,
        Explorer => &g::EXPLORER,
        System => &g::SYSTEM,
        Advanced => &g::ADVANCED,
        Applications => &g::APPLICATIONS,
        Internet => &g::INTERNET,
        Utilities => &g::UTILITIES,
        Windows => &g::WINDOWS,
    };
    let r = Rect::from_min_size(at, vec2(16.0, 16.0));
    crate::icons::draw(ui, icon, r, Color32::WHITE);
}
