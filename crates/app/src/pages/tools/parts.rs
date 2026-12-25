//! What Tools' list pages share: when a list is read, the strip and the frame around the page, the
//! buttons that are off, a line of text. Measured on the reference's Tools pages.

use egui::{Color32, Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::table::{px_rect, wrap};
use crate::text::{self, LINK, Style, UI, UI_BOLD};
use crate::theme;

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

/// When a page's list is read: as the page opens, as the window is used again, with F5.
#[derive(Default)]
pub struct Due {
    /// The last frame the page was drawn in, and whether the window had the focus in it.
    seen: Option<u64>,
    focused: bool,
    /// Something the page did may have changed what the list shows.
    asked: bool,
}

impl Due {
    /// The list is read again in the next frame.
    pub fn ask(&mut self) {
        self.asked = true;
    }

    /// Whether the list is to be read in this frame.
    pub fn now(&mut self, ui: &Ui) -> bool {
        let frame = ui.ctx().cumulative_frame_nr();
        let (focused, asked) = ui.input(|i| (i.focused, i.key_pressed(Key::F5)));
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        let back = focused && !self.focused;
        (self.seen, self.focused) = (Some(frame), focused);
        opened || back || asked || std::mem::take(&mut self.asked)
    }

    /// Tests: whether the next frame reads the list, asked for by the page itself.
    #[cfg(test)]
    pub fn is_asked(&self) -> bool {
        self.asked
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

/// Where the last button of the column begins, in a window of the smallest height.
const SAVE_Y: f32 = 584.0;

/// The buttons beside the list, all off, at their `y`; screen readers are told they are, and `why`.
pub fn off(ui: &mut Ui, r: Rect, buttons: &[(&str, f32)], why: &str) {
    let c = theme::get();
    let p = Place::new(r);
    let save = [("Save to text file...", p.bottom(SAVE_Y))];
    let all = buttons.iter().map(|(n, y)| (*n, p.y(*y))).chain(save);
    for (name, y) in all {
        let r = Rect::from_min_size(pos2(p.right(879.0), y), vec2(119.0, 33.0));
        px_rect(ui, r, c.action_off_bg);
        let ty = r.top() + 10.0;
        let (ink, bg) = (c.action_off_text, c.action_off_bg);
        text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, ink, bg);
        let id = Id::unique(("tools-off", name));
        ui.interact(r, id, Sense::hover())
            .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, name));
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_description(why));
    }
}

/// The button `name` beside the list at `y`; true when it was pressed. `off`: why it can't be.
pub fn button(ui: &mut Ui, r: Rect, name: &str, y: f32, off: Option<&str>) -> bool {
    let c = theme::get();
    let p = Place::new(r);
    let r = Rect::from_min_size(pos2(p.right(879.0), p.y(y)), vec2(119.0, 33.0));
    // One id whether it is on or off, so that the keys stay on it.
    let id = Id::unique(("tools-button", name));
    let resp = ui.interact(r, id, Sense::click());
    let (ink, bg) = match off {
        Some(_) => (c.action_off_text, c.action_off_bg),
        None if resp.hovered() => (c.action_text, c.action_hover),
        None => (c.action_text, c.action),
    };
    px_rect(ui, r, bg);
    text::draw_centered(ui, r.center().x, r.top() + 10.0, name, UI_BOLD, ink, bg);
    if resp.has_focus() {
        crate::list::focus_mark(ui, r.shrink(3.0), ink);
    }
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, off.is_none(), name));
    if let Some(why) = off {
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_description(why));
    }
    resp.clicked() && off.is_none()
}

/// The link `name` in the column of the buttons, at `y`; true when it was pressed. `what` says more
/// to a screen reader.
pub fn link(ui: &mut Ui, r: Rect, name: &str, y: f32, what: &str) -> bool {
    let c = theme::get();
    let p = Place::new(r);
    let at = pos2(p.right(880.0), p.y(y));
    let size = vec2(text::width(ui, name, LINK), 14.0);
    let around = Rect::from_min_size(at, size).expand(2.0);
    let id = Id::unique(("tools-link", name));
    let resp = ui.interact(around, id, Sense::click());
    // The bottom bar's own link colours are for its dark ground, in both themes.
    let style = if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        UI
    } else {
        LINK
    };
    text::draw(ui, at, name, style, c.panel_text, c.page_bg);
    if resp.has_focus() {
        crate::list::focus_mark(ui, around, c.panel_text);
    }
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, true, name));
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_description(what));
    resp.clicked()
}

/// `words` as [`aside`], said by a screen reader when they change.
pub fn told(ui: &mut Ui, id: Id, r: Rect, y: f32, words: &str) {
    live(ui, id, r, y, words, theme::get().panel_dim);
}

/// [`told`] for what just happened: in the ink of the list. Where it ends.
pub fn news(ui: &Ui, id: Id, r: Rect, y: f32, words: &str) -> f32 {
    live(ui, id, r, y, words, theme::get().panel_text)
}

fn live(ui: &Ui, id: Id, r: Rect, y: f32, words: &str, ink: Color32) -> f32 {
    let end = column(ui, r, y, words, ink);
    let p = Place::new(r);
    let at = Rect::from_min_size(pos2(p.right(880.0), p.y(y)), vec2(117.0, end - y));
    ui.interact(at, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, words));
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_live(accesskit::Live::Polite));
    end
}

/// `words` in the column of the buttons, from `y` down.
pub fn aside(ui: &Ui, r: Rect, y: f32, words: &str) {
    column(ui, r, y, words, theme::get().panel_dim);
}

/// Whether `words` from `y` down end above the column's last button.
pub fn has_room(ui: &Ui, r: Rect, y: f32, words: &str) -> bool {
    let p = Place::new(r);
    let lines = wrap(ui, words, WORDS_W).len();
    p.y(y + LINE * lines as f32) <= p.bottom(SAVE_Y)
}

/// How far a line of the words is from the next, and how wide it may be.
const LINE: f32 = 14.0;
const WORDS_W: f32 = 117.0;

/// Where the words end.
fn column(ui: &Ui, r: Rect, y: f32, words: &str, ink: Color32) -> f32 {
    let p = Place::new(r);
    let lines = wrap(ui, words, WORDS_W);
    for (i, line) in lines.iter().enumerate() {
        let at = pos2(p.right(880.0), p.y(y + LINE * i as f32));
        text::draw(ui, at, line, UI, ink, theme::get().page_bg);
    }
    y + LINE * lines.len() as f32
}
