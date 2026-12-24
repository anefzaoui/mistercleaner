//! The drive's map: blocks in rows, each the colour of the worst in it, with a mark of its own
//! besides, and the legend under them.

use egui::{Color32, Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_defrag::{Cell, State};

use super::words;
use crate::list;
use crate::pages::custom::size_text;
use crate::text::{self, UI};
use crate::theme;

/// A block, and from one to the next.
const BLOCK: f32 = 10.0;
const PITCH: f32 = 11.0;

/// How many blocks fit in `room`: across, and down.
pub fn grid(room: Rect) -> (usize, usize) {
    let n = |length: f32| ((length + PITCH - BLOCK) / PITCH).floor().max(1.0) as usize;
    (n(room.width()), n(room.height()))
}

fn colour(state: State) -> Color32 {
    let m = &theme::get().map;
    match state {
        State::Fragmented => m.fragmented,
        State::Still => m.still,
        State::Table => m.table,
        State::Whole => m.whole,
        State::Free => m.free,
    }
}

/// A block of `state` at `r`. The marks: a cut down the middle (in pieces), a hole (held in
/// place), a line across (a table).
fn block(mesh: &mut egui::Mesh, r: Rect, state: State, under: Color32) {
    mesh.add_colored_rect(r, colour(state));
    let mark = match state {
        State::Fragmented => Rect::from_min_size(r.min + vec2(4.0, 0.0), vec2(2.0, BLOCK)),
        State::Still => Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(4.0, 4.0)),
        State::Table => Rect::from_min_size(r.min + vec2(0.0, 4.0), vec2(BLOCK, 2.0)),
        State::Whole | State::Free => return,
    };
    mesh.add_colored_rect(mark, under);
}

/// What a block holds: "Block 12 of 700, 1.3 GB: fragmented 300 MB, whole 1.0 GB".
pub fn says(cells: &[Cell], i: usize, cluster: u64) -> String {
    let c = &cells[i];
    let parts: Vec<String> = State::ALL
        .into_iter()
        .filter(|s| c.clusters(*s) > 0)
        .map(|s| {
            let size = size_text(c.clusters(s) * cluster);
            format!("{} {size}", words::state(s).to_lowercase())
        })
        .collect();
    format!(
        "Block {} of {}, {}: {}",
        i + 1,
        cells.len(),
        size_text((c.at.end - c.at.start) * cluster),
        parts.join(", ")
    )
}

/// Draws the map in `room` and takes its clicks and keys: `picked` is the block whose files are
/// listed.
pub fn show(
    ui: &mut Ui,
    room: Rect,
    name: &str,
    cells: &[Cell],
    cluster: u64,
    picked: &mut Option<usize>,
) {
    let t = theme::get();
    let (across, _) = grid(room);
    let at = |i: usize| {
        let place = vec2((i % across) as f32, (i / across) as f32) * PITCH;
        Rect::from_min_size(room.min + place, vec2(BLOCK, BLOCK))
    };
    let mut mesh = egui::Mesh::default();
    for (i, c) in cells.iter().enumerate() {
        block(&mut mesh, at(i), c.shows(), t.content_bg);
    }
    ui.painter().add(egui::Shape::mesh(mesh));

    let id = Id::unique("defrag-map");
    let resp = ui.interact(room, id, Sense::click());
    let under = |p: egui::Pos2| {
        let d = (p - room.min) / PITCH;
        let (x, y) = (d.x.max(0.0) as usize, d.y.max(0.0) as usize);
        let i = y * across + x;
        (x < across && i < cells.len()).then_some(i)
    };
    if resp.clicked()
        && let Some(i) = resp.interact_pointer_pos().and_then(under)
    {
        list::take_keys(ui, id);
        // A second click on the same block lists all files again.
        *picked = (*picked != Some(i)).then_some(i);
    }
    if resp.has_focus() && !cells.is_empty() {
        list::keep_keys(ui, id);
        let pressed = |k| ui.input(|i| i.key_pressed(k));
        let last = cells.len() - 1;
        let steps = [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -(across as isize)),
            (Key::ArrowDown, across as isize),
        ];
        for (_, by) in steps.into_iter().filter(|s| pressed(s.0)) {
            *picked = Some(match *picked {
                None => 0,
                Some(i) => i.checked_add_signed(by).filter(|n| *n <= last).unwrap_or(i),
            });
        }
        if pressed(Key::Home) {
            *picked = Some(0);
        }
        if pressed(Key::End) {
            *picked = Some(last);
        }
        if pressed(Key::Escape) {
            *picked = None;
        }
    }
    let label = format!("Map of {name}");
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Group, true, &label));
    let value = match *picked {
        Some(i) if i < cells.len() => says(cells, i, cluster),
        _ => "The arrow keys go from block to block".into(),
    };
    ui.ctx().accesskit_node_builder(id, |b| b.set_value(value));
    if let Some(i) = picked.filter(|i| *i < cells.len()) {
        ring(ui, at(i), t.text);
    }
    if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
        list::focus_mark(ui, room.expand(3.0), t.text);
    }
    if let Some(i) = resp.hover_pos().and_then(under) {
        list::note(
            ui,
            at(i).left_bottom() + vec2(0.0, 4.0),
            &says(cells, i, cluster),
        );
    }
}

/// A frame of one pixel around a block, in the gap between the blocks.
fn ring(ui: &Ui, r: Rect, c: Color32) {
    let o = r.expand(1.0);
    let mut mesh = egui::Mesh::default();
    for side in [
        Rect::from_min_size(o.min, vec2(o.width(), 1.0)),
        Rect::from_min_size(pos2(o.left(), o.bottom() - 1.0), vec2(o.width(), 1.0)),
        Rect::from_min_size(o.min, vec2(1.0, o.height())),
        Rect::from_min_size(pos2(o.right() - 1.0, o.top()), vec2(1.0, o.height())),
    ] {
        mesh.add_colored_rect(side, c);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// The legend: a block of each kind, its name and how much of the drive it is.
pub fn legend(ui: &mut Ui, from: egui::Pos2, cells: &[Cell], cluster: u64) {
    let t = theme::get();
    let mut at = from;
    let mut all = Vec::new();
    for state in State::ALL {
        let sum: u64 = cells.iter().map(|c| c.clusters(state)).sum();
        let words = format!("{} {}", words::state(state), size_text(sum * cluster));
        let r = Rect::from_min_size(at + vec2(0.0, 2.0), vec2(BLOCK, BLOCK));
        let mut mesh = egui::Mesh::default();
        block(&mut mesh, r, state, t.content_bg);
        ui.painter().add(egui::Shape::mesh(mesh));
        let pen = pos2(r.right() + 6.0, at.y);
        let drawn = text::draw(ui, pen, &words, UI, t.text, t.content_bg);
        at.x = (drawn.right() + 22.0).round();
        all.push(words);
    }
    let r = Rect::from_min_max(from, pos2(at.x, from.y + 14.0));
    let all = all.join(", ");
    ui.interact(r, Id::unique("defrag-legend"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, &all));
}
