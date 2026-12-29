//! Text drawn exactly as Windows' classic controls draw it: each string is rendered by GDI
//! (ClearType) on its known, opaque background and shown as an image, 1 texel per pixel. egui's
//! own text can't make ClearType's colour fringes; this stopgap goes once the egui fork can
//! (notes/REQUESTS.md R2). Other systems fall back to egui's text.
//!
//! At every display scale GDI draws a string at its size in physical pixels: 11 px x the scale (17
//! at 150 %), a little more than the 16 Windows itself gives an 8 pt font there. The image is placed
//! one texel per physical pixel on the pixel grid: it is never stretched, so it stays sharp.
//! Positions, widths and cells stay in points, so the layout doesn't move.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, Pos2, Rect, Ui, pos2, vec2};

/// A font: face, height in pixels (the em, as GDI's negative lfHeight), weight, underline.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Style {
    pub face: &'static str,
    pub px: i32,
    pub bold: bool,
    pub underline: bool,
}

/// The interface font: Tahoma 8 pt (11 px at 96 DPI).
pub const UI: Style = Style {
    face: "Tahoma",
    px: 11,
    bold: false,
    underline: false,
};
pub const UI_BOLD: Style = Style { bold: true, ..UI };
pub const LINK: Style = Style {
    underline: true,
    ..UI
};
/// The product name in the header: Tahoma Bold 18 px.
pub const TITLE: Style = Style {
    face: "Tahoma",
    px: 18,
    bold: true,
    underline: false,
};

/// The font's height in physical pixels at `ppp` pixels per point, a half rounded up as MulDiv
/// does: 11 px is 14 at 125 %, 17 at 150 %, 22 at 200 %. The size in pixels is what grows: Windows'
/// own controls start from the 8 points again, and get 13, 16 and 21.
pub fn scaled_px(px: i32, ppp: f32) -> i32 {
    ((f64::from(px) * f64::from(ppp)).round() as i32).max(1)
}

/// The margin, in physical pixels, GDI draws a string with on each side of its text cell: 2 at
/// 100 % (ClearType's fringe and an overhanging letter), growing with the scale as the letters do.
fn scaled_pad(ppp: f32) -> i32 {
    (2.0 * f64::from(ppp)).ceil().max(2.0) as i32
}

/// `p` moved to the nearest corner of a physical pixel, still in points. At 100 % a point rounds
/// exactly as `f32::round` rounds it.
fn snap(p: Pos2, ppp: f32) -> Pos2 {
    pos2((p.x * ppp).round(), (p.y * ppp).round()) / ppp
}

/// Where a drawn string goes on the screen, in points: the image's rectangle, the part of the
/// texture shown in it, and the text cell (the pen's advance by the cell's height).
#[derive(Debug, PartialEq)]
struct Placed {
    image: Rect,
    uv: Rect,
    cell: Rect,
}

/// Places a texture of `w` x `h` texels whose pen is `pad` texels in from its left edge, with the
/// pen at `pos` snapped to the physical pixel grid: one texel on each physical pixel. `clipped`
/// cuts off the texels left of the pen, as a control sized to its text clips them.
fn place(pos: Pos2, ppp: f32, w: f32, h: f32, pad: f32, advance: f32, clipped: bool) -> Placed {
    let pen = snap(pos, ppp);
    let (image, uv) = if clipped {
        (
            Rect::from_min_size(pen, vec2(w - pad, h) / ppp),
            Rect::from_min_max(pos2(pad / w, 0.0), pos2(1.0, 1.0)),
        )
    } else {
        (
            Rect::from_min_size(pen - vec2(pad / ppp, 0.0), vec2(w, h) / ppp),
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        )
    };
    Placed {
        image,
        uv,
        cell: Rect::from_min_size(pen, vec2(advance, h) / ppp),
    }
}

/// One string as GDI drew it at one scale. Its sizes are in physical pixels (texels).
struct Drawn {
    tex: egui::TextureHandle,
    w: f32,
    h: f32,
    pad: f32,
    advance: f32,
}

/// A drawn string's cache key: the text, its font, its colours and the scale it was drawn for
/// (`ppp`'s bits), so a string is drawn anew at a new display scale.
type Key = (String, Style, [u8; 3], [u8; 3], u32);

fn key(s: &str, st: Style, fg: Color32, bg: Color32, ppp: f32) -> Key {
    (s.to_string(), st, rgb(fg), rgb(bg), ppp.to_bits())
}

/// The strings drawn so far, for one display scale: at a new scale (the window moved to a
/// monitor with another scale, or the display's scale changed) the old scale's textures go.
#[derive(Default)]
struct Cache {
    ppp: u32,
    drawn: HashMap<Key, Drawn>,
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::default());
}

fn rgb(c: Color32) -> [u8; 3] {
    [c.r(), c.g(), c.b()]
}

/// `s` drawn by GDI in `st` for `ppp` pixels per point: the font at its size in physical pixels.
#[cfg(windows)]
fn render(s: &str, st: Style, fg: [u8; 3], bg: [u8; 3], ppp: f32) -> crate::win32::GdiText {
    crate::win32::gdi_text(
        s,
        st.face,
        scaled_px(st.px, ppp),
        st.bold,
        st.underline,
        fg,
        bg,
        scaled_pad(ppp),
    )
}

/// Keeps the first `most` pixels of each row of a drawn string. The graphics card takes no wider
/// image, and egui stops the program at one: a path or a registry key of many hundred letters gets
/// there at a high scale. The end of the string goes. That is mostly beyond the window's edge, but
/// can be missed where text is set from the right or the middle. The layout keeps the whole width.
#[cfg(windows)]
fn cut(g: &mut crate::win32::GdiText, most: usize) {
    if g.w > most {
        let rows = g.rgba.chunks_exact(g.w * 4);
        g.rgba = rows.flat_map(|row| &row[..most * 4]).copied().collect();
        g.w = most;
    }
}

#[cfg(windows)]
fn with_drawn<R>(
    ctx: &egui::Context,
    s: &str,
    st: Style,
    fg: Color32,
    bg: Color32,
    f: impl FnOnce(&Drawn, f32) -> R,
) -> R {
    let ppp = ctx.pixels_per_point();
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.ppp != ppp.to_bits() {
            c.ppp = ppp.to_bits();
            c.drawn.clear();
        }
        let d = c.drawn.entry(key(s, st, fg, bg, ppp)).or_insert_with(|| {
            let mut g = render(s, st, rgb(fg), rgb(bg), ppp);
            cut(&mut g, ctx.input(|i| i.max_texture_side));
            let img = egui::ColorImage::from_rgba_unmultiplied([g.w, g.h], &g.rgba);
            let tex = ctx.load_texture(format!("text:{s}"), img, egui::TextureOptions::NEAREST);
            Drawn {
                tex,
                w: g.w as f32,
                h: g.h as f32,
                pad: g.pad as f32,
                advance: g.advance as f32,
            }
        });
        f(d, ppp)
    })
}

/// Paints `s` with its pen at `pos` (snapped to the physical pixel grid); returns the cell.
#[cfg(windows)]
fn paint(ui: &Ui, pos: Pos2, s: &str, st: Style, fg: Color32, bg: Color32, clipped: bool) -> Rect {
    with_drawn(ui.ctx(), s, st, fg, bg, |d, ppp| {
        let p = place(pos, ppp, d.w, d.h, d.pad, d.advance, clipped);
        ui.painter()
            .image(d.tex.id(), p.image, p.uv, Color32::WHITE);
        p.cell
    })
}

/// The pen's advance width of `s` in points: its width in physical pixels at the display's
/// scale, divided by that scale.
pub fn width(ui: &Ui, s: &str, st: Style) -> f32 {
    #[cfg(windows)]
    {
        with_drawn(ui.ctx(), s, st, Color32::BLACK, Color32::WHITE, |d, ppp| {
            d.advance / ppp
        })
    }
    #[cfg(not(windows))]
    {
        ui.painter()
            .layout_no_wrap(s.into(), fallback_font(st), Color32::BLACK)
            .size()
            .x
    }
}

/// A string a test saw drawn: its text, its pen, its style and colour.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub text: String,
    pub pos: Pos2,
    pub style: Style,
    pub fg: Color32,
    /// What can be seen of it: a view that scrolls cuts off the rest.
    pub clip: Rect,
}

#[cfg(test)]
thread_local! {
    /// Tests: the last frame drawn on this thread (its number) and every string drawn in it
    /// since the last [`take_drawn`]. The images GDI makes can't be read back as text, so a
    /// test checks what a frame shows by this list. A new frame starts it anew, so it doesn't
    /// grow in the tests that draw many frames and never read it.
    static DRAWN: RefCell<(u64, Vec<Seen>)> = const { RefCell::new((0, Vec::new())) };
}

/// Tests: the strings the last frame on this thread drew, since the last call, in the order
/// they were drawn.
#[cfg(test)]
pub fn take_drawn() -> Vec<Seen> {
    DRAWN.with(|d| std::mem::take(&mut d.borrow_mut().1))
}

/// Tests: notes a drawn string for [`take_drawn`].
#[cfg(test)]
fn record(ui: &Ui, pos: Pos2, s: &str, st: Style, fg: Color32) {
    let frame = ui.ctx().cumulative_frame_nr();
    DRAWN.with(|d| {
        let (last, drawn) = &mut *d.borrow_mut();
        if *last != frame {
            *last = frame;
            drawn.clear();
        }
        drawn.push(Seen {
            text: s.to_owned(),
            pos,
            style: st,
            fg,
            clip: ui.clip_rect(),
        })
    });
}

/// Draws `s` with its text cell's top-left at `pos` on background `bg`; returns the cell.
pub fn draw(ui: &Ui, pos: Pos2, s: &str, st: Style, fg: Color32, bg: Color32) -> Rect {
    #[cfg(test)]
    record(ui, pos, s, st, fg);
    #[cfg(windows)]
    {
        // Clipped at the pen on the left, as a control sized to its text clips it: the
        // ClearType fringe left of the first letter isn't shown.
        paint(ui, pos, s, st, fg, bg, true)
    }
    #[cfg(not(windows))]
    {
        let _ = bg;
        let pos = snap(pos, ui.ctx().pixels_per_point());
        ui.painter()
            .text(pos, egui::Align2::LEFT_TOP, s, fallback_font(st), fg)
    }
}

/// Draws `s` with its pen at `pos`, its ClearType fringe left of the first letter included (as a
/// tree or list draws its items, unclipped); returns the cell.
pub fn draw_unclipped(ui: &Ui, pos: Pos2, s: &str, st: Style, fg: Color32, bg: Color32) -> Rect {
    #[cfg(windows)]
    {
        #[cfg(test)]
        record(ui, pos, s, st, fg);
        paint(ui, pos, s, st, fg, bg, false)
    }
    #[cfg(not(windows))]
    {
        draw(ui, pos, s, st, fg, bg)
    }
}

/// Centred horizontally on `cx` (by the pen's advance, as DrawText's DT_CENTER), a half pixel
/// left over going left, on the physical pixel grid.
pub fn draw_centered(
    ui: &Ui,
    cx: f32,
    top: f32,
    s: &str,
    st: Style,
    fg: Color32,
    bg: Color32,
) -> Rect {
    let ppp = ui.ctx().pixels_per_point();
    let w = width(ui, s, st);
    let left = ((cx - w / 2.0) * ppp).floor() / ppp;
    draw(ui, pos2(left, top), s, st, fg, bg)
}

/// Right-aligned: the pen ends at `right`.
pub fn draw_right(
    ui: &Ui,
    right: f32,
    top: f32,
    s: &str,
    st: Style,
    fg: Color32,
    bg: Color32,
) -> Rect {
    let w = width(ui, s, st);
    draw(ui, pos2(right - w, top), s, st, fg, bg)
}

#[cfg(not(windows))]
fn fallback_font(st: Style) -> egui::FontId {
    if st.bold {
        crate::widgets::bold(st.px as f32)
    } else {
        crate::widgets::font(st.px as f32)
    }
}

/// `--measure <face> <px> <bold 0|1> <text>`: prints where GDI puts the ink of a string relative
/// to its text cell, to turn a measured ink position into a cell position (docs/spec/).
#[cfg(windows)]
pub fn measure(face: &str, px: i32, bold: bool, s: &str) {
    let g = crate::win32::gdi_text(
        s,
        face,
        px,
        bold,
        false,
        [0, 0, 0],
        [255, 255, 255],
        crate::win32::GDI_PAD,
    );
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..g.h {
        for x in 0..g.w {
            let i = (y * g.w + x) * 4;
            if g.rgba[i] < 250 || g.rgba[i + 1] < 250 || g.rgba[i + 2] < 250 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    let pad = g.pad as i64;
    println!(
        "advance {} height {} ascent {}; ink x {}..{} y {}..{} (relative to the pen at the cell's top-left)",
        g.advance,
        g.h,
        g.ascent,
        x0 as i64 - pad,
        x1 as i64 - pad,
        y0,
        y1
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_is_scaled_and_rounded_as_windows_rounds_it() {
        assert_eq!(scaled_px(11, 1.0), 11);
        assert_eq!(scaled_px(11, 1.25), 14); // 13.75
        assert_eq!(scaled_px(11, 1.5), 17); // 16.5: a half rounds up
        assert_eq!(scaled_px(11, 1.75), 19); // 19.25
        assert_eq!(scaled_px(11, 2.0), 22);
        assert_eq!(scaled_px(11, 2.5), 28); // 27.5
        assert_eq!(scaled_px(18, 1.25), 23); // 22.5
        assert_eq!(scaled_px(18, 1.5), 27);
        // Never nothing, however small the scale.
        assert_eq!(scaled_px(1, 0.25), 1);
    }

    #[test]
    fn the_margin_grows_with_the_scale_and_is_2_at_100() {
        assert_eq!(scaled_pad(1.0), 2);
        assert_eq!(scaled_pad(1.25), 3);
        assert_eq!(scaled_pad(1.5), 3);
        assert_eq!(scaled_pad(2.0), 4);
        assert_eq!(scaled_pad(2.5), 5);
        // Below 100 % it stays 2: a fringe is still a pixel wide.
        assert_eq!(scaled_pad(0.75), 2);
    }

    /// A test that draws many frames and never reads what they drew keeps one frame's strings.
    #[test]
    fn the_drawn_strings_kept_are_the_last_frames() {
        let ctx = egui::Context::default();
        take_drawn();
        for frame in 0..5 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for s in ["one", "two"] {
                    let s = format!("{s} {frame}");
                    draw(ui, Pos2::ZERO, &s, UI, Color32::BLACK, Color32::WHITE);
                }
            });
            out.textures_delta.clear();
        }
        let texts: Vec<String> = take_drawn().into_iter().map(|d| d.text).collect();
        assert_eq!(texts, ["one 4", "two 4"]);
    }

    /// The scales Windows offers, and two in between.
    const SCALES: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5];

    fn on_grid(v: f32, ppp: f32) -> bool {
        let px = v * ppp;
        (px - px.round()).abs() < 1e-3
    }

    #[test]
    fn snapping_puts_a_point_on_a_physical_pixel() {
        for ppp in SCALES {
            for x in [0.0, 3.2, 10.5, 33.7, 101.25, 640.9] {
                let p = snap(pos2(x, x + 0.4), ppp);
                assert!(on_grid(p.x, ppp) && on_grid(p.y, ppp), "{x} at {ppp}");
                // The nearest pixel: never more than half a pixel away.
                assert!((p.x - x).abs() * ppp <= 0.5 + 1e-3, "{x} at {ppp}");
            }
        }
        // At 100 %, exactly as main rounds a point (a half away from zero).
        assert_eq!(snap(pos2(10.5, 3.49), 1.0), pos2(11.0, 3.0));
        assert_eq!(snap(pos2(-0.5, 7.0), 1.0), pos2(-1.0, 7.0));
        // At 150 %, 10 pt is 15 px exactly; 10.5 pt is 15.75 px, so 16 px.
        assert_eq!(snap(pos2(10.0, 10.5), 1.5), pos2(10.0, 16.0 / 1.5));
    }

    #[test]
    fn a_texture_lands_one_texel_on_each_physical_pixel() {
        // A 51 px advance in a 57 x 17 texture with 3 px of margin.
        let (w, h, pad, advance) = (57.0, 17.0, 3.0, 51.0);
        for ppp in SCALES {
            for clipped in [true, false] {
                let p = place(pos2(20.3, 7.6), ppp, w, h, pad, advance, clipped);
                let shown = if clipped { w - pad } else { w };
                // Every edge on the grid, and as many pixels as texels shown.
                for v in [p.image.min.x, p.image.min.y, p.image.max.x, p.image.max.y] {
                    assert!(on_grid(v, ppp), "{v} at {ppp}");
                }
                assert!((p.image.width() * ppp - shown).abs() < 1e-3);
                assert!((p.image.height() * ppp - h).abs() < 1e-3);
                assert!(((p.uv.max.x - p.uv.min.x) * w - shown).abs() < 1e-3);
                // The pen is where the cell starts; the cell is the advance wide.
                let pen_x = if clipped {
                    p.image.min.x
                } else {
                    p.image.min.x + pad / ppp
                };
                assert!((pen_x - p.cell.min.x).abs() < 1e-4);
                assert!((p.cell.width() * ppp - advance).abs() < 1e-3);
                assert_eq!(p.cell.min, snap(pos2(20.3, 7.6), ppp));
            }
        }
        // At 100 %, the rectangles main drew: the pen rounded, the texture's own size.
        let p = place(pos2(20.3, 7.6), 1.0, 55.0, 13.0, 2.0, 51.0, true);
        assert_eq!(
            p.image,
            Rect::from_min_size(pos2(20.0, 8.0), vec2(53.0, 13.0))
        );
        assert_eq!(
            p.uv,
            Rect::from_min_max(pos2(2.0 / 55.0, 0.0), pos2(1.0, 1.0))
        );
        assert_eq!(
            p.cell,
            Rect::from_min_size(pos2(20.0, 8.0), vec2(51.0, 13.0))
        );
        let p = place(pos2(20.3, 7.6), 1.0, 55.0, 13.0, 2.0, 51.0, false);
        assert_eq!(
            p.image,
            Rect::from_min_size(pos2(18.0, 8.0), vec2(55.0, 13.0))
        );
    }

    #[test]
    fn the_cache_key_holds_the_scale() {
        let k = |ppp| key("Analyze", UI, Color32::BLACK, Color32::WHITE, ppp);
        assert_ne!(k(1.0), k(1.25));
        assert_ne!(k(1.5), k(2.0));
        assert_eq!(k(1.5), k(1.5));
        // And the rest still tells strings apart.
        let base = k(1.0);
        assert_ne!(
            base,
            key("Analyze", UI_BOLD, Color32::BLACK, Color32::WHITE, 1.0)
        );
        assert_ne!(
            base,
            key("Analyze", LINK, Color32::BLACK, Color32::WHITE, 1.0)
        );
        assert_ne!(base, key("Analyze", UI, Color32::RED, Color32::WHITE, 1.0));
        assert_ne!(base, key("Analyze", UI, Color32::BLACK, Color32::GRAY, 1.0));
        assert_ne!(
            base,
            key("Analyse", UI, Color32::BLACK, Color32::WHITE, 1.0)
        );
    }

    /// Every face and style the window draws with: Tahoma regular, bold, underlined (links),
    /// the header's title, and System Info's Verdana.
    #[cfg(windows)]
    const STYLES: [Style; 5] = [
        UI,
        UI_BOLD,
        LINK,
        TITLE,
        Style {
            face: "Verdana",
            ..UI
        },
    ];

    /// How dark each texel is (0 = background white, 255 = black ink), row by row.
    #[cfg(windows)]
    fn ink(g: &crate::win32::GdiText) -> Vec<Vec<u32>> {
        (0..g.h)
            .map(|y| {
                (0..g.w)
                    .map(|x| {
                        let i = (y * g.w + x) * 4;
                        255 - (u32::from(g.rgba[i])
                            + u32::from(g.rgba[i + 1])
                            + u32::from(g.rgba[i + 2]))
                            / 3
                    })
                    .collect()
            })
            .collect()
    }

    #[cfg(windows)]
    #[test]
    fn gdi_draws_each_style_at_its_physical_size() {
        for st in STYLES {
            let at = |ppp| render("Custom Clean", st, [0, 0, 0], [255, 255, 255], ppp);
            let one = at(1.0);
            assert_eq!(one.pad, 2);
            for ppp in [1.0, 1.25, 1.5, 2.0] {
                let g = at(ppp);
                let what = format!("{} {}px bold {} at {ppp}", st.face, st.px, st.bold);
                assert_eq!(g.pad, scaled_pad(ppp), "{what}");
                assert_eq!(g.w as i32, g.advance + 2 * g.pad, "{what}");
                assert_eq!(g.rgba.len(), g.w * g.h * 4, "{what}");
                // The cell and the advance grow with the scale; hinting moves them a little.
                let (h, adv) = (one.h as f32 * ppp, one.advance as f32 * ppp);
                assert!(
                    (g.h as f32 - h).abs() <= 2.0,
                    "{what}: height {} for {h}",
                    g.h
                );
                assert!(
                    (g.advance as f32 - adv).abs() <= 2.0 + adv * 0.06,
                    "{what}: advance {} for {adv}",
                    g.advance
                );
                // The ink is there, and as tall as the font at that size.
                let rows: Vec<usize> = ink(&g)
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.iter().any(|&v| v > 128))
                    .map(|(y, _)| y)
                    .collect();
                let tall = rows.last().unwrap() - rows.first().unwrap() + 1;
                let em = scaled_px(st.px, ppp) as usize;
                assert!(tall * 2 >= em && tall <= g.h, "{what}: ink {tall} px tall");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_interface_font_is_drawn_at_11_px_times_the_scale() {
        // Its cell at 100, 125, 150 and 200 %: fonts of 11, 14, 17 and 22 px.
        let h: Vec<usize> = [1.0, 1.25, 1.5, 2.0]
            .map(|ppp| render("Analyze", UI, [0, 0, 0], [255, 255, 255], ppp).h)
            .to_vec();
        assert_eq!(h[0], 13);
        assert!(h.windows(2).all(|p| p[0] < p[1]), "{h:?}");
    }

    /// A string wider than the largest image the graphics card takes is drawn cut, each row its
    /// own beginning, and still measures its whole width.
    #[cfg(windows)]
    #[test]
    fn a_very_long_string_is_cut_to_what_the_graphics_card_takes() {
        let whole = render("Analyze it", UI, [0, 0, 0], [255, 255, 255], 1.0);
        let mut part = render("Analyze it", UI, [0, 0, 0], [255, 255, 255], 1.0);
        cut(&mut part, 20);
        assert_eq!((part.w, part.h), (20, whole.h));
        assert_eq!(part.rgba.len(), 20 * whole.h * 4);
        for y in 0..whole.h {
            let (a, b) = (y * 20 * 4, y * whole.w * 4);
            assert_eq!(part.rgba[a..a + 80], whole.rgba[b..b + 80], "row {y}");
        }

        let ctx = egui::Context::default();
        let long = "a name ".repeat(400);
        let input = egui::RawInput {
            max_texture_side: Some(2048),
            ..Default::default()
        };
        let mut wide = 0.0;
        // egui refuses a wider image with a panic.
        let mut out = ctx.run_ui(input, |ui| {
            let black = Color32::BLACK;
            wide = draw(ui, pos2(0.0, 0.0), &long, UI, black, Color32::WHITE).width();
        });
        out.textures_delta.clear();
        assert!(wide > 2048.0, "the layout has its whole width: {wide}");
    }

    #[cfg(windows)]
    #[test]
    fn bold_and_underline_hold_at_every_scale() {
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            let total = |st| -> u32 {
                ink(&render("Analyze", st, [0, 0, 0], [255, 255, 255], ppp))
                    .iter()
                    .flatten()
                    .sum()
            };
            assert!(total(UI_BOLD) > total(UI), "bold at {ppp}");
            // An underline: one row below the baseline inked across most of the advance.
            let g = render("Analyze", LINK, [0, 0, 0], [255, 255, 255], ppp);
            let lined = ink(&g)[g.ascent as usize..]
                .iter()
                .any(|r| r.iter().filter(|&&v| v > 128).count() as i32 * 10 >= g.advance * 8);
            assert!(lined, "underline at {ppp}");
        }
    }

    /// What main did: the string drawn at 100 % and stretched by the scale, one texel to the
    /// physical pixels its centre falls on (egui's nearest sampling).
    #[cfg(windows)]
    fn stretched(g: &crate::win32::GdiText, ppp: f32) -> image::RgbaImage {
        let (w, h) = (
            (g.w as f32 * ppp).round() as u32,
            (g.h as f32 * ppp).round() as u32,
        );
        image::RgbaImage::from_fn(w, h, |x, y| {
            let sx = (((x as f32 + 0.5) / ppp) as usize).min(g.w - 1);
            let sy = (((y as f32 + 0.5) / ppp) as usize).min(g.h - 1);
            let i = (sy * g.w + sx) * 4;
            image::Rgba([g.rgba[i], g.rgba[i + 1], g.rgba[i + 2], 255])
        })
    }

    #[cfg(windows)]
    fn sharp(g: &crate::win32::GdiText) -> image::RgbaImage {
        image::RgbaImage::from_raw(g.w as u32, g.h as u32, g.rgba.clone()).unwrap()
    }

    /// A sheet of the window's kinds of text at `ppp`, light and dark, drawn as main drew it
    /// (`before`) or as this module draws it now.
    #[cfg(windows)]
    fn sheet(ppp: f32, before: bool) -> image::RgbaImage {
        let rows: [(&str, Style, [u8; 3], [u8; 3]); 7] = [
            ("Mister Cleaner", TITLE, [255, 255, 255], [64, 64, 64]),
            (
                "Health Check  Custom Clean  Registry",
                UI,
                [0, 0, 0],
                [255, 255, 255],
            ),
            ("Microsoft Edge", UI_BOLD, [255, 255, 255], [51, 153, 255]),
            ("Check for updates", LINK, [0, 102, 204], [255, 255, 255]),
            (
                "Internet Cache  Cookies  Download History",
                UI,
                [230, 230, 230],
                [43, 43, 43],
            ),
            ("Windows Explorer", UI_BOLD, [230, 230, 230], [43, 43, 43]),
            (
                "Operating System  CPU  RAM  Motherboard",
                STYLES[4],
                [30, 60, 140],
                [245, 245, 245],
            ),
        ];
        let pitch = (26.0 * ppp).round() as i64;
        let (w, h) = (
            (360.0 * ppp).round() as u32,
            (pitch * rows.len() as i64) as u32,
        );
        let mut out = image::RgbaImage::new(w, h);
        for (i, (s, st, fg, bg)) in rows.into_iter().enumerate() {
            let y0 = i as i64 * pitch;
            for y in 0..pitch {
                for x in 0..w {
                    out.put_pixel(x, (y0 + y) as u32, image::Rgba([bg[0], bg[1], bg[2], 255]));
                }
            }
            let img = if before {
                stretched(&render(s, st, fg, bg, 1.0), ppp)
            } else {
                sharp(&render(s, st, fg, bg, ppp))
            };
            image::imageops::overlay(
                &mut out,
                &img,
                (6.0 * ppp).round() as i64,
                y0 + (4.0 * ppp).round() as i64,
            );
        }
        out
    }

    /// Writes the sheets at 100, 125, 150, 200 and 250 %, before and after, and close-ups
    /// (before above after, 3 x), into the folder `MCL_TEXT_RENDERS` names. Run by hand:
    /// `MCL_TEXT_RENDERS=<folder> cargo test -p mcl-app renders -- --ignored`. No window opens.
    #[cfg(windows)]
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn renders() {
        let Some(dir) = std::env::var_os("MCL_TEXT_RENDERS") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ppp in [1.0f32, 1.25, 1.5, 2.0, 2.5] {
            let pct = (ppp * 100.0).round() as u32;
            let (b, a) = (sheet(ppp, true), sheet(ppp, false));
            b.save(dir.join(format!("text-{pct}-before.png"))).unwrap();
            a.save(dir.join(format!("text-{pct}-after.png"))).unwrap();
            // The close-up: the first 180 x 3 rows' points of each, 3 x, before above after.
            let (cw, ch) = ((180.0 * ppp).round() as u32, (78.0 * ppp).round() as u32);
            let crop = |im: &image::RgbaImage| {
                let c = image::imageops::crop_imm(im, 0, 0, cw, ch).to_image();
                image::imageops::resize(&c, cw * 3, ch * 3, image::imageops::FilterType::Nearest)
            };
            let mut close =
                image::RgbaImage::from_pixel(cw * 3, ch * 6 + 6, image::Rgba([255, 0, 128, 255]));
            image::imageops::overlay(&mut close, &crop(&b), 0, 0);
            image::imageops::overlay(&mut close, &crop(&a), 0, i64::from(ch * 3 + 6));
            close.save(dir.join(format!("closeup-{pct}.png"))).unwrap();
            if ppp == 1.0 {
                assert_eq!(a, b, "100 % draws exactly as before");
            }
        }
    }
}
