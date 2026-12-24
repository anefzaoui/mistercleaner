//! Options: the settings pages.

use egui::{Id, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use super::custom::{TICK, px};
use super::heading;
use crate::nav::Page;
use crate::prefs::Kept;
use crate::text::{self, UI, UI_BOLD};
use crate::theme::{self, Choice};
use crate::widgets::fill_px;

/// Draws the page, with the theme in use; the one just picked, if any.
pub fn options_page(ui: &mut Ui, r: Rect, pg: Page, theme: Choice, kept: Kept) -> Option<Choice> {
    heading(
        ui,
        r,
        pg.label,
        "Placeholder: these settings come with the features they change.",
    );
    if pg.id == "settings" {
        return theme_picker(ui, r, theme, kept);
    }
    None
}

/// "Theme": Follow Windows, Light or Dark, three joined buttons; the picked one is blue. It
/// applies at once (app.rs reads the choice every frame) and is kept for the next start
/// (prefs.rs); when it can't be, a line under it says so. The one just picked, the one in use
/// included: a theme this run was only started with is kept once it is picked.
fn theme_picker(ui: &mut Ui, r: Rect, mut choice: Choice, kept: Kept) -> Option<Choice> {
    let mut picked = None;
    let t = theme::get();
    text::draw(
        ui,
        r.min + vec2(16.0, 72.0),
        "Theme",
        UI_BOLD,
        t.text,
        t.content_bg,
    );
    const W: f32 = 110.0;
    const H: f32 = 26.0;
    for (i, c) in Choice::ALL.into_iter().enumerate() {
        // Joined: each button's left border is the previous one's right border.
        let cell = Rect::from_min_size(r.min + vec2(16.0 + (W - 1.0) * i as f32, 92.0), vec2(W, H));
        let resp = ui.interact(cell, theme_id(c), Sense::click());
        if resp.clicked() {
            choice = c;
            picked = Some(c);
        }
        let on = choice == c;
        resp.widget_info(|| {
            let name = format!("Theme: {}", c.label());
            WidgetInfo::selected(accesskit::Role::RadioButton, true, on, name)
        });
        let (bg, fg, border) = if on {
            (t.accent, t.action_text, t.accent)
        } else if resp.hovered() {
            (t.button_hover_bg, t.text, t.button_hover_border)
        } else {
            (t.button_bg, t.text, t.button_border)
        };
        fill_px(ui, cell, border);
        fill_px(ui, cell.shrink(1.0), bg);
        text::draw_centered(
            ui,
            cell.center().x,
            cell.min.y + 7.0,
            c.label(),
            if on { UI_BOLD } else { UI },
            fg,
            bg,
        );
        if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
            crate::list::focus_mark(ui, cell.shrink(2.0), fg);
        }
    }
    text::draw(
        ui,
        pos2(r.min.x + 16.0, r.min.y + 128.0),
        "Follow Windows uses the app mode set in Windows' Personalization settings.",
        UI,
        t.text_dim,
        t.content_bg,
    );
    say_kept(ui, pos2(r.min.x + 16.0, r.min.y + 146.0), kept);
    picked
}

/// The line under a control whose choice isn't kept.
fn say_kept(ui: &Ui, at: egui::Pos2, kept: Kept) {
    let why = match kept {
        Kept::Yes => return,
        Kept::No => NOT_KEPT,
        Kept::NotYet => NOT_YET,
    };
    let t = theme::get();
    text::draw(ui, at, why, UI, t.text, t.content_bg);
}

/// Options > Updates: whether Mister Cleaner looks for a newer version of itself without being asked
/// (#5). It applies at once, and is kept for the next start. The person's new answer, if they gave
/// one.
pub fn updates_page(ui: &mut Ui, r: Rect, pg: Page, on: bool, kept: Kept) -> Option<bool> {
    heading(
        ui,
        r,
        pg.label,
        "Here you can choose when Mister Cleaner looks for a new version of itself.",
    );
    let t = theme::get();
    let o = r.min + vec2(16.0, 72.0);
    // The box, 13 px, and its words: a click on either switches it.
    let label = "Check for updates when Mister Cleaner starts, and once a day";
    let wide = 19.0 + text::width(ui, label, UI) + 4.0;
    let row = Rect::from_min_size(o - vec2(2.0, 3.0), vec2(wide + 2.0, 19.0));
    let resp = ui.interact(row, check_updates_id(), Sense::click());
    let now = on != resp.clicked();
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, now, label));
    let square = Rect::from_min_size(o, vec2(13.0, 13.0));
    let border = if resp.hovered() {
        t.button_hover_border
    } else {
        t.box_border
    };
    fill_px(ui, square, border);
    fill_px(ui, square.shrink(1.0), t.box_fill);
    if now {
        for &(dx, dy, len) in TICK {
            px(ui, o.x + 3.0 + dx, o.y + 3.0 + dy, len, 1.0, t.tick);
        }
    }
    text::draw(ui, o + vec2(19.0, 0.0), label, UI, t.text, t.content_bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, row, t.text);
    }
    let lines = [
        "It asks GitHub, where Mister Cleaner is published, and sends nothing about you or this PC.",
        "It only tells you of a new version. Nothing is downloaded or installed by itself.",
        "\"Check for updates\" at the bottom of the window looks at any time.",
    ];
    for (i, line) in lines.into_iter().enumerate() {
        let at = o + vec2(0.0, 24.0 + 18.0 * i as f32);
        text::draw(ui, at, line, UI, t.text_dim, t.content_bg);
    }
    say_kept(ui, o + vec2(0.0, 82.0), kept);
    resp.clicked().then_some(now)
}

/// The box's own id (its keyboard focus is kept by it).
pub fn check_updates_id() -> Id {
    Id::unique("mcl-check-updates")
}

/// Under a control whose choice can't be kept in this run, and while the last save failed.
pub const NOT_KEPT: &str = "Not saved: this choice is lost when Mister Cleaner closes.";
pub const NOT_YET: &str = "Not saved yet: Mister Cleaner tries again when it closes.";

/// A theme button's own id (its keyboard focus is kept by it).
pub fn theme_id(c: Choice) -> Id {
    Id::unique(("mcl-theme", c.id()))
}
