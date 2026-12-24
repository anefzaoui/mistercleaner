//! The page's own controls: its tabs, buttons, check boxes and lines of text. The measures are Tools >
//! Startup's.

use egui::{Id, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use crate::list;
use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::table::{fit, px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;

/// The line above the list, and a heading in the page.
pub const STRIP: Style = Style { px: 12, ..UI };

/// A line that says what a list leaves open.
pub const QUIET: Style = UI;

/// A line of text on the content's background, for screen readers too. One longer than `room` ends in
/// "…" and shows whole under the pointer.
pub fn label(ui: &mut Ui, name: &str, at: Pos2, room: f32, s: &str, style: Style) {
    let c = theme::get();
    let ink = if style.px == STRIP.px {
        c.panel_text
    } else {
        c.panel_dim
    };
    // `fit` measures the lists' text; the strip's is a little larger.
    let (shown, cut) = fit(ui, s, room * UI.px as f32 / style.px as f32);
    let r = text::draw(ui, at, &shown, style, ink, c.content_bg);
    let resp = ui.interact(r, Id::unique(("analyzer-label", name)), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
    if cut && resp.hovered() {
        list::note(ui, at + vec2(0.0, 18.0), s);
    }
}

/// `words` on the page's background from `at` down, no wider than `room`; gives where they end.
pub fn lines(ui: &Ui, at: Pos2, room: f32, words: &str) -> f32 {
    let c = theme::get();
    let all = wrap(ui, words, room);
    for (i, line) in all.iter().enumerate() {
        let at = at + vec2(0.0, 14.0 * i as f32);
        text::draw(ui, at, line, UI, c.panel_dim, c.page_bg);
    }
    at.y + 14.0 * all.len() as f32
}

/// A button; true when it was pressed. With `why_off` it is off, and screen readers hear why.
pub fn button(ui: &mut Ui, r: Rect, name: &str, why_off: Option<&str>) -> bool {
    if let Some(why) = why_off {
        off(ui, r, name, why);
        return false;
    }
    let c = theme::get();
    let resp = ui.interact(r, Id::unique(("analyzer-button", name)), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, true, name));
    let bg = if resp.hovered() {
        c.action_hover
    } else {
        c.action
    };
    px_rect(ui, r, bg);
    let ty = r.top() + 10.0;
    text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, c.action_text, bg);
    if resp.has_focus() {
        list::focus_mark(ui, r.shrink(3.0), c.action_text);
    }
    resp.clicked()
}

/// A button that is off.
pub fn off(ui: &mut Ui, r: Rect, name: &str, why: &str) {
    let c = theme::get();
    px_rect(ui, r, c.action_off_bg);
    let ty = r.top() + 10.0;
    let (ink, bg) = (c.action_off_text, c.action_off_bg);
    text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, ink, bg);
    let id = Id::unique(("analyzer-button", name));
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, name));
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_description(why));
}

/// A check box with its name at `at`; true when it was pressed.
pub fn check(ui: &mut Ui, at: Pos2, name: &str, on: bool) -> bool {
    const BOX: f32 = 13.0;
    /// The mark, as runs (x, y, length) from its top-left.
    const MARK: [(f32, f32, f32); 7] = [
        (6.0, 0.0, 1.0),
        (5.0, 1.0, 2.0),
        (0.0, 2.0, 1.0),
        (4.0, 2.0, 2.0),
        (0.0, 3.0, 5.0),
        (1.0, 4.0, 3.0),
        (2.0, 5.0, 1.0),
    ];
    let c = theme::get();
    let ink = c.panel_text;
    let words = text::draw(ui, at + vec2(BOX + 7.0, 0.0), name, UI, ink, c.content_bg);
    let r = Rect::from_min_max(at - vec2(3.0, 3.0), words.max + vec2(4.0, 3.0));
    let resp = ui.interact(r, Id::unique(("analyzer-check", name)), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, on, name));
    let b = Rect::from_min_size(at, vec2(BOX, BOX));
    let edge = if resp.hovered() {
        c.accent
    } else {
        c.header_box_border
    };
    px_rect(ui, b, edge);
    px_rect(ui, b.shrink(1.0), c.box_fill);
    if on {
        for (x, y, len) in MARK {
            px(ui, at.x + 3.0 + x, at.y + 3.0 + y, len, 1.0, c.tick);
            px(ui, at.x + 3.0 + x, at.y + 4.0 + y, len, 1.0, c.tick);
        }
    }
    if resp.has_focus() {
        list::focus_mark(ui, r, ink);
    }
    resp.clicked()
}

/// The tabs (name, width) over the page's frame; true when one was picked.
pub fn tabs(ui: &mut Ui, p: Place, frame: Rect, all: &[(&str, f32)], tab: &mut usize) -> bool {
    let c = theme::get();
    let before = *tab;
    let mut x = frame.left() + 1.0;
    let rects: Vec<Rect> = all
        .iter()
        .map(|(_, w)| {
            let r = Rect::from_min_size(pos2(x, p.y(104.0)), vec2(*w, 36.0));
            x += w;
            r
        })
        .collect();
    let mut marked = None;
    for (i, ((name, _), r)) in all.iter().zip(&rects).enumerate() {
        let resp = ui.interact(*r, Id::unique(("analyzer-tab", i)), Sense::click());
        if resp.clicked() {
            *tab = i;
        }
        let on = *tab == i;
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, on, *name));
        if resp.has_focus() {
            marked = Some(i);
        }
    }
    for (i, ((name, _), r)) in all.iter().zip(&rects).enumerate() {
        let on = *tab == i;
        let bg = if on { c.content_bg } else { c.tab_off };
        px_rect(ui, *r, bg);
        if on {
            px(ui, r.left(), r.top(), r.width(), 2.0, c.tab_line);
        } else if i + 1 < all.len() && *tab != i + 1 {
            px(ui, r.right() - 1.0, r.top(), 1.0, r.height(), c.content_bg);
        }
        let ty = r.top() + 11.0;
        text::draw_centered(ui, r.center().x, ty, name, UI, c.tab_text, bg);
        if marked == Some(i) {
            list::focus_mark(ui, r.shrink(3.0), c.tab_text);
        }
    }
    // Right of the tabs in a wider window, and the line under them all.
    let rest = frame.right() - 1.0 - x;
    px(ui, x, p.y(104.0), rest, 36.0, c.tab_off);
    px(
        ui,
        frame.left(),
        p.y(140.0),
        frame.width(),
        1.0,
        c.panel_border,
    );
    *tab != before
}
