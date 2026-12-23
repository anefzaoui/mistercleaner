//! What Tools' list pages share: when a list is read, the strip and the frame around the page, the
//! buttons that are off, a line of text. Measured on the reference's Tools pages.

use egui::{Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::table::{px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

/// When a page's list is read: as the page opens, as the window is used again, with F5.
#[derive(Default)]
pub struct Due {
    /// The last frame the page was drawn in, and whether the window had the focus in it.
    seen: Option<u64>,
    focused: bool,
}

impl Due {
    /// Whether the list is to be read in this frame.
    pub fn now(&mut self, ui: &Ui) -> bool {
        let frame = ui.ctx().cumulative_frame_nr();
        let (focused, asked) = ui.input(|i| (i.focused, i.key_pressed(Key::F5)));
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        let back = focused && !self.focused;
        (self.seen, self.focused) = (Some(frame), focused);
        opened || back || asked
    }

    /// Tests: as if the page had been drawn in the frame before, so nothing is due.
    #[cfg(test)]
    pub fn still(&mut self, ctx: &egui::Context) {
        (self.seen, self.focused) = (Some(ctx.cumulative_frame_nr()), true);
    }

    /// Tests: as if another page had been shown since.
    #[cfg(test)]
    pub fn away(&mut self) {
        self.seen = self.seen.map(|n| n - 1);
    }
}

/// The page under a list: the strip with `summary`, the lines around it, the grey page and the
/// list's frame, which it gives back.
pub fn page(ui: &mut Ui, r: Rect, name: &str, summary: &str) -> Rect {
    let c = theme::get();
    let p = Place::new(r);
    let (left, right) = (p.x(256.0), r.right());
    px(ui, left, p.y(60.0), right - left, 35.0, c.content_bg);
    px_rect(ui, Rect::from_min_max(p.at(257.0, 95.0), r.max), c.page_bg);
    px(ui, left, p.y(94.0), right - left, 1.0, c.panel_border);
    px(ui, left, p.y(60.0), 1.0, r.height(), c.panel_border);
    let at = pos2(p.x(269.0), p.y(70.0));
    label(ui, Id::unique((name, "summary")), at, summary, STRIP);
    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(617.0)));
    px_rect(ui, frame, c.panel_border);
    px_rect(ui, frame.shrink(1.0), c.content_bg);
    frame
}

/// A line of text on white, for screen readers too.
pub fn label(ui: &mut Ui, id: Id, at: egui::Pos2, s: &str, style: Style) {
    let c = theme::get();
    let r = text::draw(ui, at, s, style, c.panel_text, c.content_bg);
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
}

/// The buttons beside the list, all off, at their `y`; screen readers are told they are, and `why`.
pub fn off(ui: &mut Ui, r: Rect, buttons: &[(&str, f32)], why: &str) {
    let c = theme::get();
    let p = Place::new(r);
    let save = [("Save to text file...", p.bottom(584.0))];
    let all = buttons.iter().map(|(n, y)| (*n, p.y(*y))).chain(save);
    for (name, y) in all {
        let r = Rect::from_min_size(pos2(p.right(879.0), y), vec2(119.0, 33.0));
        px_rect(ui, r, c.action_off_bg);
        let ty = r.top() + 10.0;
        let (ink, bg) = (c.action_off_text, c.action_off_bg);
        text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, ink, bg);
        let id = ui.id().with(("tools-off", name));
        ui.interact(r, id, Sense::hover())
            .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, name));
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_description(why));
    }
}

/// `words` in the column of the buttons, from `y` down.
pub fn aside(ui: &Ui, r: Rect, y: f32, words: &str) {
    let c = theme::get();
    let p = Place::new(r);
    for (i, line) in wrap(ui, words, 117.0).iter().enumerate() {
        let at = pos2(p.right(880.0), p.y(y + 14.0 * i as f32));
        text::draw(ui, at, line, UI, c.panel_dim, c.page_bg);
    }
}
