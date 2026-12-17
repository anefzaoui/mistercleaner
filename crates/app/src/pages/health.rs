//! Health Check: the guided check.

use egui::{Align2, Rect, Stroke, Ui, pos2, vec2};

use crate::theme;
use crate::widgets::{self as w, bold, font};

pub fn health(ui: &mut Ui, r: Rect) {
    let t = theme::get();
    let c = pos2(r.center().x, r.min.y + 170.0);
    let p = ui.painter();
    p.circle_stroke(c, 78.0, Stroke::new(2.0, t.health_ring));
    crate::icons::draw(
        ui,
        &crate::icons::HERO_HEART,
        Rect::from_center_size(c, vec2(96.0, 96.0)),
        t.icons.hero,
    );
    p.text(
        pos2(r.center().x, r.min.y + 290.0),
        Align2::CENTER_TOP,
        "Health Check",
        bold(22.0),
        t.text,
    );
    p.text(
        pos2(r.center().x, r.min.y + 322.0),
        Align2::CENTER_TOP,
        "Check your PC's privacy, space, speed and security in one go.",
        font(13.0),
        t.text_dim,
    );
    let b = Rect::from_center_size(pos2(r.center().x, r.min.y + 390.0), vec2(160.0, 40.0));
    w::button(ui, b, "Start", true, true);
}
