//! Controls drawn at exact pixel rectangles: the window is laid out by measured positions, not
//! by egui's flowing layout, so it can match its spec pixel for pixel.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

use crate::metrics as m;

pub fn font(px: f32) -> FontId {
    FontId::new(px, FontFamily::Proportional)
}

pub fn bold(px: f32) -> FontId {
    FontId::new(px, FontFamily::Name("bold".into()))
}

/// A rectangle from the client area's top-left, in pixels.
pub fn at(origin: egui::Pos2, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(origin + vec2(x, y), vec2(w, h))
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
        Sense::click(),
    );
    let (bg, fg, border) = match (primary, enabled) {
        (_, false) => (Color32::from_rgb(0xEE, 0xEE, 0xEE), m::TEXT_DIM, m::BORDER),
        (true, true) => (
            if resp.hovered() {
                Color32::from_rgb(0x2A, 0x66, 0xBE)
            } else {
                m::ACCENT
            },
            Color32::WHITE,
            m::ACCENT,
        ),
        (false, true) => (
            if resp.hovered() {
                Color32::from_rgb(0xE5, 0xF1, 0xFB)
            } else {
                m::BUTTON_BG
            },
            m::TEXT,
            if resp.hovered() {
                Color32::from_rgb(0x00, 0x78, 0xD7)
            } else {
                m::BUTTON_BORDER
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
    resp
}

/// A 13 px check box with its label; toggles `on` when clicked.
pub fn checkbox(ui: &mut Ui, x: f32, y: f32, label: &str, on: &mut bool) -> Response {
    let tw = ui
        .painter()
        .layout_no_wrap(label.into(), font(m::FONT_UI), m::TEXT)
        .size()
        .x;
    let hit = Rect::from_min_size(pos2(x, y), vec2(13.0 + 5.0 + tw, 15.0));
    let resp = ui.interact(
        hit,
        ui.scope_id().with(("cb", label, x as i32, y as i32)),
        Sense::click(),
    );
    if resp.clicked() {
        *on = !*on;
    }
    let bx = Rect::from_min_size(pos2(x, y + 1.0), vec2(13.0, 13.0));
    let p = ui.painter();
    p.rect_filled(bx, 0.0, Color32::WHITE);
    p.rect_stroke(
        bx,
        0.0,
        Stroke::new(
            1.0,
            if resp.hovered() {
                m::ACCENT
            } else {
                Color32::from_rgb(0x70, 0x70, 0x70)
            },
        ),
        StrokeKind::Inside,
    );
    if *on {
        let a = bx.min;
        p.line(
            vec![a + vec2(3.0, 6.5), a + vec2(5.5, 9.0), a + vec2(10.0, 4.0)],
            Stroke::new(1.6, Color32::from_rgb(0x20, 0x20, 0x20)),
        );
    }
    p.text(
        pos2(x + 18.0, y),
        Align2::LEFT_TOP,
        label,
        font(m::FONT_UI),
        m::TEXT,
    );
    resp
}

/// A list view's header row with columns `(title, width)`.
pub fn list_header(ui: &Ui, r: Rect, cols: &[(&str, f32)]) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, Color32::WHITE);
    p.line_segment(
        [
            r.left_bottom() - vec2(0.0, 0.5),
            r.right_bottom() - vec2(0.0, 0.5),
        ],
        Stroke::new(1.0, m::BORDER),
    );
    let mut x = r.min.x;
    for (title, w) in cols {
        p.text(
            pos2(x + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            *title,
            font(m::FONT_UI),
            m::TEXT,
        );
        x += w;
        p.line_segment(
            [pos2(x - 0.5, r.min.y + 3.0), pos2(x - 0.5, r.max.y - 3.0)],
            Stroke::new(1.0, m::BORDER),
        );
    }
}

/// An empty list body with a border, optionally with a grey hint in the middle.
pub fn list_body(ui: &Ui, r: Rect, hint: &str) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, Color32::WHITE);
    if !hint.is_empty() {
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            hint,
            font(m::FONT_UI),
            m::TEXT_DIM,
        );
    }
}

pub fn frame(ui: &Ui, r: Rect) {
    ui.painter()
        .rect_stroke(r, 0.0, Stroke::new(1.0, m::BORDER), StrokeKind::Inside);
}

/// A horizontal progress bar, `t` in 0..=1.
pub fn progress(ui: &Ui, r: Rect, t: f32, label: &str) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, Color32::from_rgb(0xE6, 0xE6, 0xE6));
    let mut f = r;
    f.set_width(r.width() * t.clamp(0.0, 1.0));
    p.rect_filled(f, 0.0, Color32::from_rgb(0x06, 0xB0, 0x25));
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        font(m::FONT_UI),
        m::TEXT,
    );
}

/// A solid rectangle with exact pixel edges: drawn as a plain mesh, which egui never feathers
/// (its anti-aliasing would turn a 1 px run into two half-tone pixels).
pub fn fill_px(ui: &Ui, r: Rect, c: Color32) {
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(r, c);
    ui.painter().add(egui::Shape::mesh(mesh));
}
