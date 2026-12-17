//! Options: the settings pages.

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::heading;
use crate::nav::Page;
use crate::text::{self, UI, UI_BOLD};
use crate::theme::{self, Choice};
use crate::widgets::fill_px;

pub fn options_page(ui: &mut Ui, r: Rect, pg: Page, choice: &mut Choice) {
    heading(
        ui,
        r,
        pg.label,
        "Placeholder: these settings come with the features they change.",
    );
    if pg.id == "settings" {
        theme_picker(ui, r, choice);
    }
}

/// "Theme": Follow Windows, Light or Dark, three joined buttons; the picked one is blue. It
/// applies at once (app.rs reads the choice every frame).
fn theme_picker(ui: &mut Ui, r: Rect, choice: &mut Choice) {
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
        let resp = ui.interact(cell, ui.scope_id().with(("theme", c.id())), Sense::click());
        if resp.clicked() {
            *choice = c;
        }
        let on = *choice == c;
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
    }
    text::draw(
        ui,
        pos2(r.min.x + 16.0, r.min.y + 128.0),
        "Follow Windows uses the app mode set in Windows' Personalization settings.",
        UI,
        t.text_dim,
        t.content_bg,
    );
}
