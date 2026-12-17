//! Mister Cleaner's own icons, drawn with egui shapes (clean room: no artwork from any other
//! product). Each draws into a square `r`, in one colour.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::f32::consts::{PI, TAU};

use crate::nav::Section;

/// `bg` is the colour under the icon (its cut-outs show it).
pub fn section(p: &Painter, s: Section, r: Rect, c: Color32, bg: Color32) {
    match s {
        Section::Health => heart(p, r, c, bg),
        Section::Custom => broom(p, r, c, bg),
        Section::Registry => blocks(p, r, c),
        Section::Tools => wrench(p, r, c, bg),
        Section::Defrag => defrag(p, r, c),
        Section::Recover => recover(p, r, c),
        Section::SysInfo => chip(p, r, c, bg),
        Section::Options => gear(p, r, c, bg, 8),
    }
}

/// A heart with a tick cut through it.
pub fn heart(p: &Painter, r: Rect, c: Color32, bg: Color32) {
    let ctr = r.center();
    let s = r.width() / 34.0;
    let pts: Vec<Pos2> = (0..64)
        .map(|i| {
            let t = i as f32 / 64.0 * TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            pos2(ctr.x + x * s, ctr.y - y * s + s)
        })
        .collect();
    p.add(Shape::convex_polygon(pts, c, Stroke::NONE));
    let tick = vec![
        ctr + vec2(-7.0, 0.0) * s,
        ctr + vec2(-2.0, 5.0) * s,
        ctr + vec2(8.0, -6.0) * s,
    ];
    p.add(Shape::line(tick, Stroke::new(3.0 * s, bg)));
}

/// A broom leaning right, with a small gear above.
pub fn broom(p: &Painter, r: Rect, c: Color32, bg: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let at = |x: f32, y: f32| o + vec2(x, y) * s;
    p.line_segment([at(24.0, 4.0), at(15.0, 17.0)], Stroke::new(2.5 * s, c));
    let head = vec![
        at(11.0, 15.0),
        at(19.0, 20.0),
        at(14.0, 30.0),
        at(3.0, 25.0),
    ];
    p.add(Shape::convex_polygon(head, c, Stroke::NONE));
    gear(
        p,
        Rect::from_center_size(at(8.0, 8.0), Vec2::splat(11.0 * s)),
        c,
        bg,
        6,
    );
}

/// Four rounded blocks, one lifted out.
pub fn blocks(p: &Painter, r: Rect, c: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let sq = 13.0 * s;
    for (x, y) in [(2.0, 2.0), (2.0, 17.0), (17.0, 17.0)] {
        p.rect_filled(
            Rect::from_min_size(o + vec2(x, y) * s, Vec2::splat(sq)),
            2.0 * s,
            c,
        );
    }
    p.rect_filled(
        Rect::from_min_size(o + vec2(18.0, 1.0) * s, Vec2::splat(sq)),
        2.0 * s,
        c,
    );
}

/// A spanner, diagonal.
pub fn wrench(p: &Painter, r: Rect, c: Color32, bg: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let at = |x: f32, y: f32| o + vec2(x, y) * s;
    p.line_segment([at(8.0, 8.0), at(27.0, 27.0)], Stroke::new(4.5 * s, c));
    p.circle_filled(at(27.0, 27.0), 2.3 * s, c);
    p.circle_filled(at(8.0, 8.0), 7.0 * s, c);
    // the jaw's opening
    p.add(Shape::convex_polygon(
        vec![at(1.0, 5.0), at(5.0, 1.0), at(9.0, 5.0), at(5.0, 9.0)],
        bg,
        Stroke::NONE,
    ));
}

/// A cog with `teeth` teeth and a hole.
pub fn gear(p: &Painter, r: Rect, c: Color32, bg: Color32, teeth: usize) {
    let ctr = r.center();
    let ro = r.width() / 2.0;
    let ri = ro * 0.74;
    let n = teeth * 4;
    let pts: Vec<Pos2> = (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU - PI / 2.0;
            let rad = if (i / 2) % 2 == 0 { ro } else { ri };
            ctr + Vec2::angled(a) * rad
        })
        .collect();
    p.add(Shape::Path(egui::epaint::PathShape::closed_line(
        pts.clone(),
        Stroke::new(0.5, c),
    )));
    // fill the outline with triangles from the centre (the outline isn't convex)
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        p.add(Shape::convex_polygon(vec![ctr, a, b], c, Stroke::NONE));
    }
    p.circle_filled(ctr, ri * 0.45, bg);
}

/// A disk map: rows of blocks of two shades.
pub fn defrag(p: &Painter, r: Rect, c: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let dim = c.gamma_multiply(0.45);
    for row in 0..4 {
        for col in 0..4 {
            let filled = (row * 4 + col) % 3 != 2;
            let rr = Rect::from_min_size(
                o + vec2(2.0 + col as f32 * 7.5, 3.0 + row as f32 * 7.5) * s,
                Vec2::splat(6.0 * s),
            );
            p.rect_filled(rr, 1.0 * s, if filled { c } else { dim });
        }
    }
}

/// A document with a circular arrow (getting a file back).
pub fn recover(p: &Painter, r: Rect, c: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let at = |x: f32, y: f32| o + vec2(x, y) * s;
    p.add(Shape::convex_polygon(
        vec![
            at(4.0, 2.0),
            at(16.0, 2.0),
            at(21.0, 7.0),
            at(21.0, 14.0),
            at(4.0, 28.0),
        ],
        c,
        Stroke::NONE,
    ));
    p.rect_filled(Rect::from_min_max(at(4.0, 2.0), at(12.0, 28.0)), 0.0, c);
    let ctr = at(21.0, 21.0);
    let arc: Vec<Pos2> = (0..=20)
        .map(|i| ctr + Vec2::angled(-PI * 0.1 + i as f32 / 20.0 * PI * 1.5) * 7.0 * s)
        .collect();
    p.add(Shape::line(arc, Stroke::new(2.5 * s, c)));
    p.add(Shape::convex_polygon(
        vec![at(26.0, 14.0), at(31.0, 19.0), at(24.0, 21.0)],
        c,
        Stroke::NONE,
    ));
}

/// A processor chip with pins.
pub fn chip(p: &Painter, r: Rect, c: Color32, bg: Color32) {
    let s = r.width() / 32.0;
    let o = r.min;
    let body = Rect::from_min_max(o + vec2(7.0, 7.0) * s, o + vec2(25.0, 25.0) * s);
    p.rect_filled(body, 2.0 * s, c);
    p.rect_filled(body.shrink(5.0 * s), 1.0 * s, bg);
    for i in 0..4 {
        let t = 9.5 + i as f32 * 4.3;
        for (a, b) in [
            (vec2(t, 2.0), vec2(t, 7.0)),
            (vec2(t, 25.0), vec2(t, 30.0)),
            (vec2(2.0, t), vec2(7.0, t)),
            (vec2(25.0, t), vec2(30.0, t)),
        ] {
            p.line_segment([o + a * s, o + b * s], Stroke::new(1.8 * s, c));
        }
    }
}

/// Mister Cleaner's logo: a round badge with a sweep and a sparkle.
pub fn logo(p: &Painter, r: Rect) {
    let ctr = r.center();
    let rad = r.width() / 2.0;
    p.circle_filled(ctr, rad, Color32::from_rgb(0x1F, 0x9E, 0xD8));
    p.circle_filled(ctr, rad * 0.86, Color32::from_rgb(0x15, 0x7F, 0xB8));
    let s = r.width() / 40.0;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * s;
    // a white "M" stroke
    p.add(Shape::line(
        vec![
            at(10.0, 28.0),
            at(10.0, 12.0),
            at(20.0, 22.0),
            at(30.0, 12.0),
            at(30.0, 28.0),
        ],
        Stroke::new(3.4 * s, Color32::WHITE),
    ));
    // sparkle
    let sp = at(31.5, 7.5);
    let k = 3.5 * s;
    p.add(Shape::convex_polygon(
        vec![
            sp + vec2(0.0, -k),
            sp + vec2(k * 0.3, -k * 0.3),
            sp + vec2(k, 0.0),
            sp + vec2(k * 0.3, k * 0.3),
            sp + vec2(0.0, k),
            sp + vec2(-k * 0.3, k * 0.3),
            sp + vec2(-k, 0.0),
            sp + vec2(-k * 0.3, -k * 0.3),
        ],
        Color32::from_rgb(0xFF, 0xD4, 0x4A),
        Stroke::NONE,
    ));
}

/// The size grip in a window's bottom-right corner (`corner` = the client's bottom-right): six
/// dots in a triangle, each a light dot with a darker one up and left of it.
pub fn size_grip(p: &Painter, corner: Pos2) {
    for (cx, cy) in [(1, 1), (2, 1), (3, 1), (2, 2), (3, 2), (3, 3)] {
        let x = corner.x - 4.0 * (4 - cx) as f32;
        let y = corner.y - 4.0 * (4 - cy) as f32;
        p.rect_filled(
            Rect::from_min_size(pos2(x, y), vec2(2.0, 2.0)),
            0.0,
            Color32::from_rgb(0x9A, 0x9A, 0x9A),
        );
        p.rect_filled(
            Rect::from_min_size(pos2(x - 1.0, y - 1.0), vec2(2.0, 2.0)),
            0.0,
            Color32::from_rgb(0x80, 0x80, 0x80),
        );
    }
}
