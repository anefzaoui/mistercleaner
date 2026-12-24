//! The ring by kind of file: each kind's part of the space on disk, in the kinds' fixed order and
//! colours. The table beside it has the same numbers and, in its bars, the same colours.

use std::f32::consts::TAU;

use egui::{Color32, Id, Pos2, Rect, Sense, Shape, Stroke, Ui, WidgetInfo, accesskit, vec2};
use mcl_disk::{Kind, Report};

use super::views::share_text;
use crate::list;
use crate::pages::custom::size_text;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

/// A kind's colour: the same in the ring and in the table, whatever else is there. The orders of
/// both sets keep neighbours apart for people who tell colours apart less well (checked with a
/// colour-vision simulation on each theme's background).
pub fn color(kind: Kind) -> Color32 {
    let dark = std::ptr::eq(theme::get(), &theme::DARK);
    let (light, night) = match kind {
        Kind::Pictures => (0x257DE0, 0x338CED),
        Kind::Music => (0xF47230, 0xE76624),
        Kind::Videos => (0x00B894, 0x00A888),
        Kind::Documents => (0xF2A600, 0xD28E05),
        Kind::Archives => (0xEE7FAC, 0xE24D8B),
        Kind::Email => (0x008A17, 0x0AAC23),
        Kind::Programs => (0x6A4CE2, 0x9887EF),
        // No kind of its own: grey.
        Kind::Other => (0x8A8A8A, 0x8A8A8A),
    };
    let c: u32 = if dark { night } else { light };
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// The kinds that take space, each with where its part starts and ends, from 0 to 1.
pub fn pieces(r: &Report) -> Vec<(Kind, f32, f32)> {
    let mut at = 0.0;
    Kind::ALL
        .into_iter()
        .filter_map(|k| {
            let share = r.kinds[k as usize].share(&r.total);
            let from = at;
            at += share;
            (share > 0.0).then_some((k, from, at.min(1.0)))
        })
        .collect()
}

/// The piece at `pos` of the ring around `middle`.
fn piece_at(
    pieces: &[(Kind, f32, f32)],
    middle: Pos2,
    (inner, outer): (f32, f32),
    pos: Pos2,
) -> Option<Kind> {
    let d = pos - middle;
    if d.length() < inner || d.length() > outer {
        return None;
    }
    // From the top, clockwise.
    let at = d.x.atan2(-d.y).rem_euclid(TAU) / TAU;
    pieces
        .iter()
        .find(|(_, from, to)| (*from..*to).contains(&at))
        .map(|p| p.0)
}

/// Draws the ring in `area`; the kind whose piece was clicked.
pub fn show(ui: &mut Ui, area: Rect, r: &Report) -> Option<Kind> {
    const THICK: f32 = 22.0;
    /// Between two pieces.
    const GAP: f32 = 2.0;
    let c = theme::get();
    let outer = (area.width().min(area.height()) / 2.0 - 12.0).floor();
    let (middle, along) = (area.center().round(), outer - THICK / 2.0);
    let all = pieces(r);

    let resp = ui.interact(area, Id::unique("analyzer-ring"), Sense::click());
    let words = |k: Kind| {
        let t = &r.kinds[k as usize];
        format!(
            "{}: {}, {}",
            k.label(),
            share_text(t, &r.total),
            size_text(t.on_disk)
        )
    };
    resp.widget_info(|| {
        let parts: Vec<String> = all.iter().map(|p| words(p.0)).collect();
        let said = format!("Space on disk by kind. {}", parts.join("; "));
        WidgetInfo::labeled(accesskit::Role::Image, true, said)
    });
    let ring = (outer - THICK, outer);
    let under = resp
        .hover_pos()
        .and_then(|pos| piece_at(&all, middle, ring, pos));

    let point = |at: f32| {
        let (sin, cos) = (at * TAU).sin_cos();
        middle + along * vec2(sin, -cos)
    };
    let gap = if all.len() > 1 {
        GAP / (TAU * along)
    } else {
        0.0
    };
    for &(kind, from, to) in &all {
        // A tiny part still shows as a thin line.
        let (from, to) = (from + gap / 2.0, (to - gap / 2.0).max(from + gap));
        let steps = (((to - from) * 180.0).ceil() as usize).max(1);
        let points = (0..=steps)
            .map(|i| point(from + (to - from) * i as f32 / steps as f32))
            .collect();
        let wide = THICK + if under == Some(kind) { 4.0 } else { 0.0 };
        ui.painter()
            .add(Shape::line(points, Stroke::new(wide, color(kind))));
    }
    if all.is_empty() {
        let track = Stroke::new(THICK, c.progress_track);
        ui.painter().circle_stroke(middle, along, track);
    }
    let bg = c.content_bg;
    let total = size_text(r.total.on_disk);
    text::draw_centered(
        ui,
        middle.x,
        middle.y - 14.0,
        &total,
        UI_BOLD,
        c.panel_text,
        bg,
    );
    text::draw_centered(ui, middle.x, middle.y + 1.0, "on disk", UI, c.panel_dim, bg);

    if let (Some(kind), Some(pos)) = (under, resp.hover_pos()) {
        list::note(ui, pos + vec2(12.0, 16.0), &words(kind));
    }
    under.filter(|_| resp.clicked())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::disk::{End, demo};
    use egui::pos2;
    use mcl_disk::Kinds;

    fn report() -> Box<Report> {
        let progress = mcl_disk::Progress::default();
        match demo::found("C:\\".as_ref(), Kinds::EVERY, Vec::new(), &progress) {
            End::Done(r) => r,
            other => panic!("{other:?}"),
        }
    }

    /// The pieces follow each other round the whole ring, and the pointer finds each.
    #[test]
    fn the_pieces_fill_the_ring_and_are_found_under_the_pointer() {
        let all = pieces(&report());
        assert_eq!(all.len(), Kind::COUNT);
        assert_eq!(all[0].1, 0.0);
        assert!((all.last().unwrap().2 - 1.0).abs() < 1e-4);
        let middle = pos2(100.0, 100.0);
        for w in all.windows(2) {
            assert_eq!(w[0].2, w[1].1);
        }
        for (kind, from, to) in &all {
            let (sin, cos) = ((from + to) / 2.0 * TAU).sin_cos();
            let at = |d: f32| middle + d * vec2(sin, -cos);
            let found = |d| piece_at(&all, middle, (40.0, 60.0), at(d));
            assert_eq!(found(50.0), Some(*kind));
            assert_eq!((found(30.0), found(70.0)), (None, None));
        }
    }
}
