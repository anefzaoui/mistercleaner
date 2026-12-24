//! Controls drawn at exact pixel rectangles: the window is laid out by measured positions, not
//! by egui's flowing layout, so it can match its spec pixel for pixel.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, WidgetInfo, pos2, vec2,
};

use crate::metrics as m;
use crate::theme;

pub fn font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Proportional)
}

pub fn bold(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("bold".into()))
}

pub fn text(ui: &Ui, pos: egui::Pos2, s: &str, f: FontId, c: Color32) -> Rect {
    ui.painter().text(pos, Align2::LEFT_TOP, s, f, c)
}

/// A flat push button. `primary` draws it in the accent colour.
pub fn button(ui: &mut Ui, r: Rect, label: &str, primary: bool, enabled: bool) -> Response {
    let resp = ui.interact(
        r,
        ui.scope_id()
            .with(("btn", label, r.min.x as i32, r.min.y as i32)),
        // One that is off takes no click, and the Tab key passes it.
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label));
    let t = theme::get();
    let (bg, fg, border) = match (primary, enabled) {
        (_, false) => (t.button_off_bg, t.text_dim, t.border),
        (true, true) => (
            if resp.hovered() {
                t.accent_hover
            } else {
                t.accent
            },
            t.action_text,
            t.accent,
        ),
        (false, true) => (
            if resp.hovered() {
                t.button_hover_bg
            } else {
                t.button_bg
            },
            t.text,
            if resp.hovered() {
                t.button_hover_border
            } else {
                t.button_border
            },
        ),
    };
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::ZERO, bg);
    p.rect_stroke(
        r,
        CornerRadius::ZERO,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        font(m::FONT_UI),
        fg,
    );
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.shrink(3.0), fg);
    }
    resp
}

/// A list view's header row: its background and the line below it, drawn first; its cells may
/// then be lit or sorted ([`crate::list::header`]) before [`list_header_titles`] draws on them.
pub fn list_header_back(ui: &Ui, r: Rect) {
    let t = theme::get();
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.content_bg);
    p.line_segment(
        [
            r.left_bottom() - vec2(0.0, 0.5),
            r.right_bottom() - vec2(0.0, 0.5),
        ],
        Stroke::new(1.0, t.border),
    );
}

/// A list header's titles, columns `(title, width)`, and the divider after each column.
pub fn list_header_titles(ui: &Ui, r: Rect, cols: &[(&str, f32)]) {
    let t = theme::get();
    let p = ui.painter();
    let mut x = r.min.x;
    for (title, w) in cols {
        p.text(
            pos2(x + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            *title,
            font(m::FONT_UI),
            t.text,
        );
        x += w;
        p.line_segment(
            [pos2(x - 0.5, r.min.y + 3.0), pos2(x - 0.5, r.max.y - 3.0)],
            Stroke::new(1.0, t.border),
        );
    }
}

/// The cells of a list header drawn by [`list_header_titles`]: each column from its left edge
/// to its divider, above the line below.
pub fn list_header_cells(r: Rect, cols: &[(&str, f32)]) -> Vec<Rect> {
    let mut x = r.min.x;
    cols.iter()
        .map(|(_, w)| {
            let cell = Rect::from_min_max(pos2(x, r.min.y), pos2(x + w - 1.0, r.max.y - 1.0));
            x += w;
            cell
        })
        .collect()
}

/// An empty list body with a border, optionally with a grey hint in the middle.
pub fn list_body(ui: &Ui, r: Rect, hint: &str) {
    let t = theme::get();
    let p = ui.painter();
    p.rect_filled(r, 0.0, t.content_bg);
    if !hint.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            hint,
            font(m::FONT_UI),
            t.text_dim,
        );
    }
}

pub fn frame(ui: &Ui, r: Rect) {
    ui.painter().rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, theme::get().border),
        StrokeKind::Inside,
    );
}

/// A solid rectangle with exact pixel edges: drawn as a plain mesh, which egui never feathers
/// (its anti-aliasing would turn a 1 px run into two half-tone pixels).
pub fn fill_px(ui: &Ui, r: Rect, c: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(r, c);
    ui.painter().add(egui::Shape::mesh(mesh));
}
