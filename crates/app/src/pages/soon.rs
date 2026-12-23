//! A page, or a part of one, that isn't built yet: it says so, and what it will hold, in place of
//! controls that do nothing without a word.

use egui::{Color32, Id, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::text::{self, UI};
use crate::theme;

/// The first line of every such page.
pub const NOT_BUILT: &str = "Not built yet.";

/// From one line to the next.
const LINE: f32 = 20.0;

/// Under the page's heading (Debloat, Options).
pub(super) fn under_heading(ui: &Ui, body: Rect, words: &[&str]) {
    let t = theme::get();
    line(ui, body.min + vec2(16.0, 38.0), NOT_BUILT, t.text_dim);
    for (i, words) in words.iter().enumerate() {
        line(
            ui,
            body.min + vec2(16.0, 72.0 + LINE * i as f32),
            words,
            t.text,
        );
    }
}

/// Centred on `x`, the first line's top at `top` (Tools' empty lists, Health Check).
pub(super) fn centred(ui: &Ui, x: f32, top: f32, words: &[&str]) {
    let t = theme::get();
    let lines = std::iter::once((NOT_BUILT, t.text_dim)).chain(words.iter().map(|w| (*w, t.text)));
    for (i, (words, ink)) in lines.enumerate() {
        let left = (x - text::width(ui, words, UI) / 2.0).floor();
        line(ui, pos2(left, top + LINE * i as f32), words, ink);
    }
}

/// How high [`centred`]'s lines are, `words` of them after the first.
pub(super) fn height(words: usize) -> f32 {
    LINE * (words + 1) as f32
}

/// A line of text on the page, for screen readers too.
pub(super) fn line(ui: &Ui, at: Pos2, words: &str, ink: Color32) {
    let r = text::draw(ui, at, words, UI, ink, theme::get().content_bg);
    ui.interact(r, Id::unique(("page-line", words)), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
}
