//! What the pages of Options' lists are drawn with: a line of text, a field, choices side by side, a
//! check box, a number to step, and a table of the person's own entries.

use std::collections::HashMap;

use egui::accesskit::{Action, Role};
use egui::{Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, pos2, vec2};

use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::pages::custom::TICK;
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets as w;

/// A field's, a button's and a choice's height.
pub const H: f32 = 26.0;

/// A line of text, for screen readers too; `dim` in the quieter ink.
pub fn label(ui: &mut Ui, id: Id, at: Pos2, s: &str, dim: bool) -> Rect {
    let t = theme::get();
    let ink = if dim { t.text_dim } else { t.text };
    let r = text::draw(ui, at, s, UI, ink, t.content_bg);
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
    r
}

/// `s` in lines 15 px apart, no wider than `width`: one text for a screen reader. Where it ends.
pub fn lines(ui: &mut Ui, id: Id, at: Pos2, width: f32, s: &str, dim: bool) -> f32 {
    let t = theme::get();
    let ink = if dim { t.text_dim } else { t.text };
    let mut y = at.y;
    for line in wrap(ui, s, width) {
        text::draw(ui, pos2(at.x, y), &line, UI, ink, t.content_bg);
        y += 15.0;
    }
    let all = Rect::from_min_max(at, pos2(at.x + width, y.max(at.y + 1.0)));
    ui.interact(all, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
    y
}

/// A field to type or paste a line into. `name` is said to screen readers, and `hint` stands in it
/// while it is empty. True when Enter was pressed in it.
pub fn field(ui: &mut Ui, id: Id, r: Rect, words: &mut String, name: &str, hint: &str) -> bool {
    let t = theme::get();
    px_rect(ui, r, t.box_border);
    px_rect(ui, r.shrink(1.0), t.box_fill);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 5.0))));
    let empty = words.is_empty();
    let edit = egui::TextEdit::singleline(words)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(w::font(crate::metrics::FONT_UI))
        .text_color(t.text)
        .desired_width(r.width() - 12.0)
        .char_limit(32_000);
    let got = inner.add(edit);
    ui.ctx().accesskit_node_builder(got.id, |n| {
        n.set_label(name);
        if empty {
            // Said as well as shown: not every reader says a placeholder.
            n.set_placeholder(hint);
            n.set_description(hint);
        }
    });
    if empty {
        // Drawn here: egui's own hint is faded for its light look, unreadable in the dark theme.
        let at = r.min + vec2(8.0, 6.0);
        text::draw(ui, at, hint, UI, t.text_dim, t.box_fill);
    }
    if got.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.shrink(2.0), t.text);
    }
    got.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// A button that is off for the reason in `off`, which a screen reader says with it; true when it was
/// pressed.
pub fn push(ui: &mut Ui, r: Rect, name: &str, primary: bool, off: Option<&str>) -> bool {
    let resp = w::button(ui, r, name, primary, off.is_none());
    if let Some(why) = off {
        ui.ctx()
            .accesskit_node_builder(resp.id, |b| b.set_description(why));
    }
    off.is_none() && resp.clicked()
}

/// Joined buttons, one of which is on, as the theme's. Each has a width of its own; `what` is what is
/// chosen. The one just picked.
pub fn choices(
    ui: &mut Ui,
    id: Id,
    at: Pos2,
    what: &str,
    all: &[(&str, f32)],
    on: usize,
) -> Option<usize> {
    let t = theme::get();
    let mut picked = None;
    let mut x = at.x;
    for (i, (name, width)) in all.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(x, at.y), vec2(*width, H));
        x += width - 1.0;
        let resp = ui.interact(cell, id.with(i), Sense::click());
        if resp.clicked() {
            picked = Some(i);
        }
        let on = picked.unwrap_or(on) == i;
        resp.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, true, on, format!("{what}: {name}"))
        });
        let (bg, fg, border) = if on {
            (t.accent, t.action_text, t.accent)
        } else if resp.hovered() {
            (t.button_hover_bg, t.text, t.button_hover_border)
        } else {
            (t.button_bg, t.text, t.button_border)
        };
        px_rect(ui, cell, border);
        px_rect(ui, cell.shrink(1.0), bg);
        let style = if on { UI_BOLD } else { UI };
        text::draw_centered(ui, cell.center().x, cell.min.y + 7.0, name, style, fg, bg);
        if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
            crate::list::focus_mark(ui, cell.shrink(2.0), fg);
        }
    }
    picked
}

/// A check box with its text; true when it was clicked. One that can't be used for now takes none, for
/// the reason in `off`.
pub fn check(ui: &mut Ui, id: Id, at: Pos2, name: &str, on: bool, off: Option<&str>) -> bool {
    let t = theme::get();
    let can = off.is_none();
    let width = 20.0 + text::width(ui, name, UI);
    let r = Rect::from_min_size(at, vec2(width, 16.0));
    let sense = if can { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, id, sense);
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, can, on, name));
    if let Some(why) = off {
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_description(why));
    }
    let b = Rect::from_min_size(at + vec2(0.0, 1.0), vec2(13.0, 13.0));
    px_rect(ui, b, if can { t.button_border } else { t.border });
    px_rect(ui, b.shrink(1.0), t.box_fill);
    if on {
        for &(dx, dy, len) in TICK {
            let dot = Rect::from_min_size(b.min + vec2(3.0 + dx, 3.0 + dy), vec2(len, 1.0));
            px_rect(ui, dot, if can { t.tick } else { t.text_dim });
        }
    }
    let ink = if can { t.text } else { t.text_dim };
    text::draw(ui, at + vec2(20.0, 1.0), name, UI, ink, t.content_bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.expand(2.0), t.text);
    }
    resp.clicked()
}

/// A number from `least` to `most` between two buttons, round and round; the arrow keys step it too.
pub fn step(ui: &mut Ui, id: Id, at: Pos2, name: &str, n: u8, (least, most): (u8, u8)) -> u8 {
    let t = theme::get();
    let up = |n: u8| if n >= most { least } else { n + 1 };
    let down = |n: u8| if n <= least { most } else { n - 1 };
    let mut out = n;
    let less = Rect::from_min_size(at, vec2(24.0, H));
    let value = Rect::from_min_size(at + vec2(23.0, 0.0), vec2(38.0, H));
    let more = Rect::from_min_size(at + vec2(60.0, 0.0), vec2(24.0, H));
    let resp = ui.interact(value, id, Sense::focusable_noninteractive());
    if resp.has_focus() {
        // The arrows are for the number, not for the next control.
        let own = egui::EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, own));
    }
    let (pressed_up, pressed_down) = ui.input(|i| {
        let keys = resp.has_focus();
        (
            (keys && i.key_pressed(Key::ArrowUp))
                || i.has_accesskit_action_request(id, Action::Increment),
            (keys && i.key_pressed(Key::ArrowDown))
                || i.has_accesskit_action_request(id, Action::Decrement),
        )
    });
    if pressed_up {
        out = up(n);
    }
    if pressed_down {
        out = down(n);
    }
    for (r, sign, says) in [(less, "–", "Less"), (more, "+", "More")] {
        // The keys have the number itself: the two are for the pointer.
        let resp = ui.interact(r, id.with(sign), Sense::CLICK);
        if resp.clicked() {
            out = if sign == "+" { up(n) } else { down(n) };
        }
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{name}: {says}")));
        let hot = resp.hovered();
        px_rect(
            ui,
            r,
            if hot {
                t.button_hover_border
            } else {
                t.button_border
            },
        );
        let bg = if hot { t.button_hover_bg } else { t.button_bg };
        px_rect(ui, r.shrink(1.0), bg);
        text::draw_centered(ui, r.center().x, r.min.y + 7.0, sign, UI_BOLD, t.text, bg);
    }
    px_rect(ui, value, t.button_border);
    px_rect(ui, value.shrink(1.0), t.box_fill);
    let shown = format!("{out:02}");
    let middle = value.center().x;
    text::draw_centered(
        ui,
        middle,
        value.min.y + 7.0,
        &shown,
        UI,
        t.text,
        t.box_fill,
    );
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, value.shrink(3.0), t.text);
    }
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::SpinButton);
        b.set_label(name);
        b.set_value(shown.as_str());
        b.set_numeric_value(f64::from(out));
        b.set_min_numeric_value(f64::from(least));
        b.set_max_numeric_value(f64::from(most));
        b.add_action(Action::Increment);
        b.add_action(Action::Decrement);
    });
    out
}

/// A row of one of the lists.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// What it is told by from one frame's rows to the next.
    pub key: String,
    pub cells: Vec<String>,
    /// How a column sorts where not by its text.
    pub number: Option<(usize, u64)>,
    pub icon: Known,
    pub note: Option<String>,
    pub dim: bool,
}

/// A table of such rows, with its state across frames.
#[derive(Default)]
pub struct Lines {
    lines: Vec<Line>,
    /// Each row's number for the list, by its key: it keeps it, and so its selection.
    numbers: HashMap<String, usize>,
    ids: Vec<usize>,
    places: HashMap<usize, usize>,
    table: table::State,
}

struct View<'a>(&'a [Line], &'a HashMap<usize, usize>);

impl View<'_> {
    fn line(&self, id: usize) -> Option<&Line> {
        self.0.get(*self.1.get(&id)?)
    }
}

impl Rows for View<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let line = self.line(id);
        line.and_then(|l| l.cells.get(col).cloned())
            .unwrap_or_default()
    }
    fn key(&self, id: usize, col: usize) -> SortKey {
        match self.line(id).and_then(|l| l.number) {
            Some((of, n)) if of == col => SortKey::Num(n as f64),
            _ => match self.cell(id, col) {
                text if text.is_empty() => SortKey::Missing,
                text => SortKey::text(&text),
            },
        }
    }
    fn name(&self, id: usize) -> String {
        let cells = self.line(id).map_or(&[][..], |l| &l.cells);
        let said: Vec<&str> = cells
            .iter()
            .map(String::as_str)
            .filter(|c| !c.is_empty())
            .collect();
        said.join(", ")
    }
    fn icon(&self, id: usize) -> Option<&Known> {
        self.line(id).map(|l| &l.icon)
    }
    fn dim(&self, id: usize) -> bool {
        self.line(id).is_some_and(|l| l.dim)
    }
    fn note(&self, id: usize) -> Option<String> {
        self.line(id)?.note.clone()
    }
}

impl Lines {
    pub fn set(&mut self, lines: Vec<Line>) {
        self.lines = lines;
        self.ids.clear();
        self.places.clear();
        for (place, line) in self.lines.iter().enumerate() {
            let next = self.numbers.len();
            let id = *self.numbers.entry(line.key.clone()).or_insert(next);
            self.ids.push(id);
            self.places.insert(id, place);
        }
        self.table.changed();
    }

    /// Where the selected rows stand among the ones given.
    pub fn selected(&self) -> Vec<usize> {
        let ids = self.table.list.sel.ids_in(&self.ids);
        ids.iter()
            .filter_map(|id| self.places.get(id).copied())
            .collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    /// Draws them in the frame `r`; true when Delete was pressed on the list.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        r: Rect,
        label: &str,
        cols: &[Col],
        message: &str,
    ) -> bool {
        let t = theme::get();
        px_rect(ui, r, t.panel_border);
        let table = Table {
            id,
            label,
            area: r.shrink(1.0),
            head_h: 26.0,
            row_h: 20.0,
            cols,
            ids: &self.ids,
            levels: &[],
            message: self.ids.is_empty().then_some(message),
            menu: &[Command::Copy],
            take_keys: false,
            dev: label,
        };
        table::show(
            ui,
            &table,
            &View(&self.lines, &self.places),
            &mut self.table,
        );
        let keys = ui.memory(|m| m.has_focus(id));
        keys && ui.input(|i| i.key_pressed(Key::Delete))
    }
}
