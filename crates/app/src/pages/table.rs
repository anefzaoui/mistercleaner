//! The table the program lists share (Tools > Startup and the ones after it): the reference's list
//! view, measured on its Tools pages, over the shared list ([`crate::list`]), which brings the
//! selection, keys, sort, menu, scrolling and screen reader names.
//!
//! - Each column is as wide as its longest text, up to its own limit; one column can take the
//!   width left over. Columns wider than the table together scroll sideways: a bar under the
//!   rows, the Left and Right keys (with Ctrl where the rows stand under headings, as in Windows'
//!   own trees), the wheel with Shift.
//! - A text that doesn't fit ends in "…", and shows whole when the pointer or the keys rest on it.
//! - Rows may stand under headings; a sort then works inside each group.
//!
//! A page gives its rows by ids that belong to the item, not to its place ([`Rows`]), so a new
//! reading keeps the selection.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, Event, Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use super::custom::px;
use super::{ICON_TEXT_GAP, LIST_ICON};
use crate::appicons::{self, Known};
use crate::list::{self, BAR_W, BarShow, Command, Geometry, List, ListState, Output, SortKey};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

/// What the page has to say of its rows, by id.
pub trait Rows {
    /// The text of column `col`, as shown and copied.
    fn cell(&self, id: usize, col: usize) -> String;
    fn key(&self, id: usize, col: usize) -> SortKey;
    /// The row's name for type-ahead and screen readers: what it is called first, then the rest.
    fn name(&self, id: usize) -> String;
    /// The row's own icon, in the column that has one.
    fn icon(&self, _id: usize) -> Option<&Known> {
        None
    }
    /// Whether the rows have boxes, in a column of its own (the first of the table's), and whether
    /// the box beside the titles, which stands for all of them, is ticked.
    fn boxes(&self) -> Option<bool> {
        None
    }
    /// Whether the box beside the titles is there.
    fn all_box(&self) -> bool {
        true
    }
    /// Whether row `id` has a box, in a table with boxes: one that can't be ticked has none.
    fn has_box(&self, _id: usize) -> bool {
        true
    }
    /// Whether row `id`'s box is ticked, in a table with boxes.
    fn ticked(&self, _id: usize) -> bool {
        false
    }
    /// Column `col`'s width while there are no rows, where the reference's was measured.
    fn empty_width(&self, _col: usize) -> Option<f32> {
        None
    }
    /// The share (0 to 1) shown as a bar before the text of column `col`.
    fn share(&self, _id: usize, _col: usize) -> Option<f32> {
        None
    }
    /// Drawn in the quieter ink: an item that is off.
    fn dim(&self, _id: usize) -> bool {
        false
    }
    /// What else there is to say, under the row while the pointer or the keys rest on it.
    fn note(&self, _id: usize) -> Option<String> {
        None
    }
}

/// A column.
#[derive(Clone, Copy, Debug)]
pub struct Col {
    pub title: &'static str,
    /// No wider than this for its text; a longer one is cut.
    pub max: f32,
    /// Numbers: they end at the column's right edge.
    pub right: bool,
    /// The row's icon stands before the text.
    pub icon: bool,
    /// Takes the width the others leave, down to [`FILL_MIN`].
    pub fill: bool,
}

impl Col {
    pub const fn new(title: &'static str, max: f32) -> Col {
        Col {
            title,
            max,
            right: false,
            icon: false,
            fill: false,
        }
    }
}

/// The boxes' column: its width, a box's side, and from the column's left edge to it.
pub const BOX_COL: f32 = 42.0;
pub const BOX: f32 = 13.0;
const BOX_X: f32 = 13.0;

/// A box's mark (9 x 7), as pixel runs (dx, dy, length) from its top-left.
const BOX_TICK: &[(f32, f32, f32)] = &[
    (7.0, 0.0, 1.0),
    (6.0, 1.0, 3.0),
    (1.0, 2.0, 1.0),
    (5.0, 2.0, 3.0),
    (0.0, 3.0, 3.0),
    (4.0, 3.0, 3.0),
    (1.0, 4.0, 5.0),
    (2.0, 5.0, 3.0),
    (3.0, 6.0, 1.0),
];

/// Draws a box with its top-left at `at`.
pub fn tick_box(ui: &Ui, at: Pos2, on: bool) {
    let c = theme::get();
    px(ui, at.x, at.y, BOX, BOX, c.header_box_border);
    px(ui, at.x, at.y + BOX - 1.0, BOX, 1.0, c.header_box_bottom);
    px(ui, at.x + 1.0, at.y + 1.0, BOX - 2.0, BOX - 2.0, c.box_fill);
    if on {
        for &(dx, dy, len) in BOX_TICK {
            px(ui, at.x + 2.0 + dx, at.y + 3.0 + dy, len, 1.0, c.tick);
        }
    }
}

/// A share's bar in a cell, and the gap after it. Its colours are System Info's bars'.
const SHARE: egui::Vec2 = vec2(60.0, 8.0);
const SHARE_GAP: f32 = 8.0;

fn share_bar(ui: &Ui, at: Pos2, share: f32) {
    let c = theme::get();
    let r = Rect::from_min_size(at, SHARE);
    let inside = r.shrink(1.0);
    let used = (inside.width() * share.clamp(0.0, 1.0)).round();
    px_rect(ui, r, c.border);
    px_rect(ui, inside, c.track);
    px(ui, inside.left(), inside.top(), used, inside.height(), c.accent);
}

/// The narrowest a column that takes the rest of the width gets.
pub const FILL_MIN: f32 = 160.0;

/// A table as its page describes it for a frame.
pub struct Table<'a> {
    pub id: Id,
    pub label: &'a str,
    /// The table inside its border: the titles, the rows and both bars.
    pub area: Rect,
    /// The titles' height, the line under them included.
    pub head_h: f32,
    pub row_h: f32,
    pub cols: &'a [Col],
    /// The rows' ids in the page's own order.
    pub ids: &'a [usize],
    /// 0 for a heading (its text is column 0's), 1 for a row under it; empty: no groups.
    pub levels: &'a [u8],
    /// Said in place of the rows (nothing found, still reading).
    pub message: Option<&'a str>,
    pub menu: &'a [Command],
    pub take_keys: bool,
    /// Its name for the development switches (`MCL_LIST`).
    pub dev: &'a str,
}

/// A table's state across frames.
#[derive(Default)]
pub struct State {
    pub list: ListState,
    /// The box beside the titles was clicked in the last frame.
    #[allow(dead_code, reason = "the Apps page has boxes without this one")]
    pub all_clicked: bool,
    /// How far the columns are scrolled sideways.
    x: f32,
    /// Each column's own width, and what it was worked out for.
    widths: Option<(For, Vec<f32>)>,
}

/// What the widths were worked out for: the display's scale, and the rows.
type For = (u32, Vec<usize>);

impl State {
    /// The rows' values changed under the same ids: the widths and the sort are worked out again,
    /// the selection stays.
    pub fn changed(&mut self) {
        self.widths = None;
        self.list.values_changed();
    }
}

/// Around a column's text: from its left edge to the title and to a row's text (further in, in
/// the first column), and the room left free beside each in all. Measured.
const TITLE_X: f32 = 12.0;
const TEXT_X: f32 = 8.0;
const TITLE_ROOM: f32 = 30.0;
const TEXT_ROOM: f32 = 20.0;

/// How far an arrow of the bar, or a key, moves the columns; a notch of the wheel moves three.
const STEP: f32 = 20.0;

thread_local! {
    /// Each character's advance at the display scale in use: GDI sets Tahoma without kerning, so
    /// a text is as wide as its characters together, and a list can be measured without drawing
    /// all of it.
    static ADVANCES: RefCell<(u32, HashMap<char, f32>)> = RefCell::new((0, HashMap::new()));
}

fn advance(ui: &Ui, c: char) -> f32 {
    let ppp = ui.ctx().pixels_per_point().to_bits();
    let known = ADVANCES.with(|a| {
        let mut a = a.borrow_mut();
        if a.0 != ppp {
            *a = (ppp, HashMap::new());
        }
        a.1.get(&c).copied()
    });
    known.unwrap_or_else(|| {
        let w = text::width(ui, c.encode_utf8(&mut [0; 4]), UI);
        ADVANCES.with(|a| a.borrow_mut().1.insert(c, w));
        w
    })
}

/// How wide `s` is.
pub fn measure(ui: &Ui, s: &str) -> f32 {
    s.chars().map(|c| advance(ui, c)).sum()
}

/// How wide `s` is, `most` at most: a longer text is measured no further than that.
fn measure_to(ui: &Ui, s: &str, most: f32) -> f32 {
    let mut w = 0.0;
    for c in s.chars() {
        w += advance(ui, c);
        if w >= most {
            return most;
        }
    }
    w
}

/// `s` as it fits in `width`: whole, or cut with "…" (then `true`).
pub fn fit(ui: &Ui, s: &str, width: f32) -> (String, bool) {
    let dots = advance(ui, '…');
    let (mut w, mut keep) = (0.0, 0);
    for (i, c) in s.char_indices() {
        w += advance(ui, c);
        if w > width {
            return (format!("{}…", s[..keep].trim_end()), true);
        }
        if w + dots <= width {
            keep = i + c.len_utf8();
        }
    }
    (s.to_string(), false)
}

/// `s` in lines no wider than `width`, broken at blanks; a longer word is cut.
pub fn wrap(ui: &Ui, s: &str, width: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in s.split_whitespace() {
        if let Some(line) = lines.last_mut() {
            let longer = format!("{line} {word}");
            if measure(ui, &longer) <= width {
                *line = longer;
                continue;
            }
        }
        lines.push(fit(ui, word, width).0);
    }
    lines
}

/// The columns' widths in `room`, from their own (`natural`): the one that fills takes the rest.
fn spread(cols: &[Col], natural: &[f32], room: f32) -> Vec<f32> {
    let mut out = natural.to_vec();
    if let Some(i) = cols.iter().position(|c| c.fill) {
        let others: f32 = out.iter().sum::<f32>() - out[i];
        out[i] = (room - others).max(FILL_MIN);
    }
    out
}

/// Which bars show (down, across) and the columns' widths, for `n` rows: each bar takes room from
/// the other.
fn bars(t: &Table, natural: &[f32], n: usize) -> (bool, bool, Vec<f32>) {
    let (mut down, mut across) = (false, false);
    loop {
        let w = t.area.width() - if down { BAR_W } else { 0.0 };
        let h = t.area.height() - t.head_h - if across { BAR_W } else { 0.0 };
        let widths = spread(t.cols, natural, w);
        // Once needed, a bar stays: the other one only makes the room smaller.
        let need = (
            down || n > ((h / t.row_h).floor() as usize).max(1),
            across || widths.iter().sum::<f32>() > w,
        );
        if need == (down, across) {
            return (down, across, widths);
        }
        (down, across) = need;
    }
}

/// The rows in the order shown and their levels: sorted, inside each group when there are groups.
fn order(t: &Table, rows: &dyn Rows, st: &mut ListState) -> (Vec<usize>, Vec<u8>) {
    if t.levels.is_empty() {
        return (st.sorted(t.ids, |id, col| rows.key(id, col)), Vec::new());
    }
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = vec![(None, Vec::new())];
    let mut of: HashMap<usize, usize> = HashMap::new();
    let mut items = Vec::new();
    for (i, &id) in t.ids.iter().enumerate() {
        if t.levels.get(i) == Some(&0) {
            groups.push((Some(id), Vec::new()));
        } else {
            of.insert(id, groups.len() - 1);
            items.push(id);
        }
    }
    for id in st.sorted(&items, |id, col| rows.key(id, col)) {
        groups[of[&id]].1.push(id);
    }
    let (mut ids, mut levels) = (Vec::new(), Vec::new());
    for (heading, members) in groups {
        if let Some(id) = heading {
            ids.push(id);
            levels.push(0);
        }
        levels.extend(members.iter().map(|_| 1));
        ids.extend(members);
    }
    (ids, levels)
}

/// A cell drawn cut, for its tip.
struct Cut {
    id: usize,
    at: Pos2,
    cell: Rect,
    whole: String,
}

/// Draws table `t` with `rows` and runs it; a copy asked for is done here.
pub fn show(ui: &mut Ui, t: &Table, rows: &dyn Rows, st: &mut State) -> Output {
    let c = theme::get();
    px_rect(ui, t.area, c.content_bg);
    let (ids, levels) = order(t, rows, &mut st.list);

    // The columns: their own widths once for the rows as they are, then as this frame has room.
    let now: For = (ui.ctx().pixels_per_point().to_bits(), t.ids.to_vec());
    if st.widths.as_ref().is_none_or(|(of, _)| *of != now) {
        let own = natural(ui, t, &ids, &levels, rows);
        st.widths = Some((now, own));
    }
    let own = st.widths.as_ref().map_or(&[][..], |w| &w.1);
    let (down, across, widths) = bars(t, own, ids.len());
    let total: f32 = widths.iter().sum();
    let right = t.area.right() - if down { BAR_W } else { 0.0 };
    let bottom = t.area.bottom() - if across { BAR_W } else { 0.0 };
    let view = Rect::from_min_max(t.area.min, pos2(right, bottom));
    if across {
        sideways(ui, t, view, &mut st.x);
        let band = Rect::from_min_max(pos2(view.left(), bottom), pos2(right, t.area.bottom()));
        let id = t.id.with("across");
        let bar = list::across(ui, id, band, total, view.width(), STEP, &mut st.x);
        if bar.pressed {
            list::take_keys(ui, t.id);
        }
        if bar.changed {
            ui.ctx().request_repaint();
        }
        if down {
            // Between the ends of the two bars.
            px_rect(ui, Rect::from_min_max(view.max, t.area.max), c.track);
        }
    }
    // On whole pixels, so the text stays sharp.
    let ppp = ui.ctx().pixels_per_point();
    let most = (total - view.width()).max(0.0);
    st.x = (st.x.clamp(0.0, most) * ppp).round() / ppp;
    let mut x = view.left() - st.x;
    let lanes: Vec<(f32, f32)> = widths
        .iter()
        .map(|w| {
            let lane = (x, x + w);
            x += w;
            lane
        })
        .collect();

    titles(ui, t, view, &lanes, &mut st.list);
    let boxes = rows.boxes();
    st.all_clicked = false;
    if let (Some(on), Some(lane), true) = (boxes, lanes.first(), rows.all_box()) {
        st.all_clicked = all_box(ui, t, view, lane.0, on);
    }
    let first = usize::from(boxes.is_some());

    let top = view.top() + t.head_h;
    let area = Rect::from_min_max(pos2(view.left(), top), pos2(t.area.right(), bottom));
    let name = |id: usize| rows.name(id);
    let box_lane = lanes.first().filter(|_| boxes.is_some()).copied();
    let check_box = |id: usize, r: Rect| {
        let (x0, x1) = box_lane.filter(|_| rows.has_box(id))?;
        Some(Rect::from_min_max(pos2(x0, r.top()), pos2(x1 - 1.0, r.bottom())).intersect(r))
    };
    let checked = |id: usize| (box_lane.is_some() && rows.has_box(id)).then(|| rows.ticked(id));
    let shared = List {
        id: t.id,
        label: t.label,
        geo: Geometry {
            area,
            rows: area,
            row_h: t.row_h,
            bar: Some((
                // Beside the titles too, as the reference's.
                Rect::from_min_max(
                    pos2(t.area.right() - BAR_W, t.area.top()),
                    pos2(t.area.right(), bottom),
                ),
                BarShow::WhenNeeded,
            )),
        },
        rows: &ids,
        levels: &levels,
        check_box: &check_box,
        checked: &checked,
        name: &name,
        menu: t.menu,
        take_keys: t.take_keys,
    };
    let place: HashMap<usize, usize> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let heading = |id: usize| place.get(&id).and_then(|i| levels.get(*i)) == Some(&0);
    let mut cut: Vec<Cut> = Vec::new();
    let mut seen: Vec<(usize, Rect)> = Vec::new();
    // The column a row is known by: right of its text there, a drag starts a selection box.
    let main = t.cols.iter().position(|c| c.icon).unwrap_or(first);
    let out = list::show(ui, &mut st.list, &shared, |ui, row| {
        seen.push((row.id, row.rect));
        // Every second row is tinted, by its place.
        let tinted = place[&row.id] % 2 == 1;
        let own = if tinted { c.row_tint } else { c.content_bg };
        if tinted {
            px_rect(ui, row.rect, own);
        }
        let ty = row.rect.top() + ((t.row_h - 14.0) / 2.0).floor();
        if heading(row.id) {
            let (fg, bg) = row.colors(c.group_text, own);
            row.fill(ui, row.rect, bg);
            let at = pos2(row.rect.left() + TITLE_X, ty);
            let name = text::draw(ui, at, &rows.cell(row.id, 0), UI_BOLD, fg, bg);
            row.ends_at(ui, name.right());
        } else {
            let ink = if rows.dim(row.id) {
                c.panel_dim
            } else {
                c.panel_text
            };
            let (fg, bg) = row.colors(ink, own);
            row.fill(ui, row.rect, bg);
            let clip = ui.clip_rect();
            row.ends_at(ui, lanes.get(main).map_or(row.rect.left(), |l| l.0));
            for (n, (col, &(x0, x1))) in t.cols.iter().zip(&lanes).enumerate() {
                let cell =
                    Rect::from_min_max(pos2(x0, row.rect.top()), pos2(x1 - 1.0, row.rect.bottom()));
                if !cell.intersects(row.rect) {
                    continue;
                }
                ui.set_clip_rect(cell.intersect(clip));
                if n < first {
                    let y = row.rect.top() + ((t.row_h - BOX) / 2.0).floor();
                    if rows.has_box(row.id) {
                        tick_box(ui, pos2(x0 + BOX_X, y), rows.ticked(row.id));
                    }
                    continue;
                }
                let mut left = x0 + text_x(n);
                if col.icon {
                    if let Some(k) = rows.icon(row.id) {
                        let y = row.rect.top() + ((t.row_h - LIST_ICON) / 2.0).floor();
                        let icon = Rect::from_min_size(pos2(left, y), vec2(LIST_ICON, LIST_ICON));
                        appicons::draw(ui, k, icon);
                    }
                    left += LIST_ICON + ICON_TEXT_GAP;
                }
                if let Some(share) = rows.share(row.id, n) {
                    let y = row.rect.top() + ((t.row_h - SHARE.y) / 2.0).floor();
                    share_bar(ui, pos2(left, y), share);
                    left += SHARE.x + SHARE_GAP;
                }
                let whole = rows.cell(row.id, n);
                let (shown, short) = fit(ui, &whole, x1 - left - 5.0);
                if shown.is_empty() {
                    continue;
                }
                let wide = measure(ui, &shown);
                let at = if col.right {
                    pos2(x1 - 1.0 - TEXT_X - wide, ty)
                } else {
                    pos2(left, ty)
                };
                text::draw(ui, at, &shown, UI, fg, bg);
                if n == main {
                    row.ends_at(ui, at.x + wide);
                }
                // Cut by its column, or by the table's own edge.
                if short || at.x < row.rect.left() || at.x + wide > row.rect.right() {
                    cut.push(Cut {
                        id: row.id,
                        at,
                        cell,
                        whole,
                    });
                }
            }
            ui.set_clip_rect(clip);
        }
        if row.caret {
            list::focus_mark(ui, row.rect, row.colors(c.panel_text, own).0);
        }
    });
    list::dev(ui, &mut st.list, t.dev, t.id);

    if let Some(message) = t.message {
        say(ui, t.id, pos2(view.left() + TITLE_X, top + 8.0), message);
    }
    if let Some(id) = out.tip {
        tips(ui, id, &cut, &seen, view, rows);
    }
    if let Some(copied) = &out.copy {
        let cells = |id: usize| -> Vec<String> {
            let n = if heading(id) { 1 } else { t.cols.len() };
            (first.min(n - 1)..n).map(|n| rows.cell(id, n)).collect()
        };
        ui.ctx().copy_text(list::copy_text(copied, cells));
    }
    out
}

/// From a column's left edge to its rows' text: the first column's starts a little further in.
fn text_x(col: usize) -> f32 {
    if col == 0 { TITLE_X } else { TEXT_X }
}

pub fn px_rect(ui: &Ui, r: Rect, c: Color32) {
    px(ui, r.left(), r.top(), r.width(), r.height(), c);
}

/// Each column as wide as its title or its longest text, up to its limit.
fn natural(ui: &Ui, t: &Table, ids: &[usize], levels: &[u8], rows: &dyn Rows) -> Vec<f32> {
    let column = |(n, col): (usize, &Col)| {
        if n == 0 && rows.boxes().is_some() {
            return BOX_COL;
        }
        if ids.is_empty()
            && let Some(measured) = rows.empty_width(n)
        {
            return measured;
        }
        let title = measure(ui, col.title) + TITLE_ROOM;
        if col.fill {
            return FILL_MIN.max(title);
        }
        let icon = if col.icon {
            LIST_ICON + ICON_TEXT_GAP
        } else {
            0.0
        };
        let bar = if ids.iter().any(|id| rows.share(*id, n).is_some()) {
            SHARE.x + SHARE_GAP
        } else {
            0.0
        };
        let text = ids
            .iter()
            .enumerate()
            .filter(|(i, _)| levels.get(*i) != Some(&0))
            .map(|(_, id)| measure_to(ui, &rows.cell(*id, n), col.max))
            .fold(0.0, f32::max);
        let text = text + icon + bar + TEXT_ROOM + text_x(n) - TEXT_X;
        title.max(text).ceil()
    };
    t.cols.iter().enumerate().map(column).collect()
}

/// The Left and Right keys while the table has the keys (with Ctrl, always; alone, where the rows
/// have no headings), and the wheel over it with Shift, or tilted: they move the columns.
fn sideways(ui: &Ui, t: &Table, view: Rect, x: &mut f32) {
    if ui.memory(|m| m.has_focus(t.id)) {
        // In a table with groups the keys alone go between a heading and its rows.
        let alone = t.levels.is_empty();
        let (left, right) = ui.input(|i| {
            let held = i.modifiers.command_only() || (alone && i.modifiers.is_none());
            let k = |key| held && i.key_pressed(key);
            (k(Key::ArrowLeft), k(Key::ArrowRight))
        });
        *x += STEP * (f32::from(u8::from(right)) - f32::from(u8::from(left)));
    }
    let over = ui
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| view.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id()));
    if over {
        *x += ui.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                        ..
                    } if !modifiers.ctrl && !modifiers.command => {
                        let by = delta.x + if modifiers.shift { delta.y } else { 0.0 };
                        match unit {
                            egui::MouseWheelUnit::Point => -by,
                            egui::MouseWheelUnit::Line => -by * 3.0 * STEP,
                            egui::MouseWheelUnit::Page => -by * view.width(),
                        }
                    }
                    _ => 0.0,
                })
                .sum::<f32>()
        });
    }
}

/// The titles, which sort, the lines between the columns and the one under them.
fn titles(ui: &mut Ui, t: &Table, view: Rect, lanes: &[(f32, f32)], st: &mut ListState) {
    let c = theme::get();
    let head = Rect::from_min_size(view.min, vec2(view.width(), t.head_h - 1.0));
    let columns: Vec<list::Column> = t
        .cols
        .iter()
        .zip(lanes)
        .map(|(col, &(x0, x1))| {
            // Only the boxes' column has no title: it doesn't sort.
            let titled = !col.title.is_empty();
            let whole = Rect::from_min_max(pos2(x0, head.top()), pos2(x1 - 1.0, head.bottom()));
            let rect = whole.intersect(head);
            // One scrolled out of view has no part to click.
            let there = rect.is_positive();
            list::Column {
                title: col.title,
                rect: if there {
                    rect
                } else {
                    Rect::from_min_size(head.min, vec2(0.0, 0.0))
                },
                sortable: there && titled,
            }
        })
        .collect();
    let cells = list::header_cells(ui, t.id, &columns, st);
    let shown: Vec<list::Cell> = cells
        .iter()
        .filter(|c| c.rect.is_positive())
        .copied()
        .collect();
    list::paint_header(ui, &shown);
    let clip = ui.clip_rect();
    let ty = head.top() + ((head.height() - 13.0) / 2.0).floor();
    for (n, (cell, (col, &(x0, x1)))) in cells.iter().zip(t.cols.iter().zip(lanes)).enumerate() {
        if x1 - 1.0 >= head.left() && x1 <= head.right() {
            px(ui, x1 - 1.0, head.top(), 1.0, head.height(), c.panel_border);
        }
        if !cell.rect.is_positive() {
            continue;
        }
        // The sort's chevron keeps its room.
        let room = if cell.sorted.is_some() {
            list::CHEVRON_ROOM
        } else {
            0.0
        };
        let end = pos2(cell.rect.right() - room, cell.rect.bottom());
        ui.set_clip_rect(Rect::from_min_max(cell.rect.min, end).intersect(clip));
        let x = x0 + TITLE_X + if n == 0 { 2.0 } else { 1.0 };
        let bg = cell.bg(c.content_bg);
        text::draw(ui, pos2(x, ty), col.title, UI, c.panel_text, bg);
        ui.set_clip_rect(clip);
    }
    let line = Rect::from_min_size(head.left_bottom(), vec2(view.width(), 1.0));
    px_rect(ui, line, c.panel_border);
}

/// The box beside the titles, in the first column (its left edge at `x`): whether it was clicked.
fn all_box(ui: &mut Ui, t: &Table, view: Rect, x: f32, on: bool) -> bool {
    let y = view.top() + ((t.head_h - 1.0 - BOX) / 2.0).floor() + 1.0;
    let r = Rect::from_min_size(pos2(x + BOX_X, y), vec2(BOX, BOX));
    let head = Rect::from_min_size(view.min, vec2(view.width(), t.head_h - 1.0));
    let shown = r.intersect(head);
    if !shown.is_positive() {
        return false;
    }
    let resp = ui.interact(shown, t.id.with("all"), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, on, "All"));
    let clip = ui.clip_rect();
    ui.set_clip_rect(head.intersect(clip));
    tick_box(ui, r.min, on);
    ui.set_clip_rect(clip);
    resp.clicked()
}

/// The message in place of the rows, for screen readers too.
fn say(ui: &mut Ui, id: Id, at: Pos2, message: &str) {
    let c = theme::get();
    let r = text::draw(ui, at, message, UI, c.panel_dim, c.content_bg);
    ui.interact(r, id.with("message"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, message));
}

/// Row `id` was rested on: the text of its cut cell (the one under the pointer; with the keys, the
/// first) whole, and the row's note under it.
fn tips(ui: &Ui, id: usize, cut: &[Cut], seen: &[(usize, Rect)], view: Rect, rows: &dyn Rows) {
    let Some(row) = seen.iter().find(|s| s.0 == id).map(|s| s.1) else {
        return;
    };
    let pointer = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|p| row.contains(*p));
    let of_row = cut
        .iter()
        .filter(|c| c.id == id)
        .find(|c| pointer.is_none_or(|p| c.cell.contains(p)));
    if let Some(c) = of_row {
        let window = ui.ctx().content_rect().width() - 24.0;
        let at = pos2(c.at.x.max(view.left() + 4.0), c.at.y);
        list::tip(ui, at, &fit(ui, &c.whole, window).0, UI);
    }
    if let Some(note) = rows.note(id) {
        list::note(ui, pos2(view.left() + TITLE_X, row.bottom() + 3.0), &note);
    }
}

#[cfg(test)]
mod tests;
