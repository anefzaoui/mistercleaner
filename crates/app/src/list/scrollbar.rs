//! A list's scroll bar in the window's classic look: a 17 px band, an arrow box at each end and
//! a thumb sized as Win32 sizes it. The thumb drags, a click on the track pages, the arrows step,
//! and an arrow or the track held repeats. Its behaviour is adapted from Mister Download
//! Manager's `scrollbar.rs` (same owner, GPL-3.0); its look is Mister Cleaner's own.

use egui::{Pos2, Rect, Response, Sense, Ui, vec2};

use crate::theme;

/// The bar's width, and each arrow box's height (SM_CXVSCROLL at 96 DPI).
pub const THICK: f32 = 17.0;

/// Which way a bar runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Down,
    Across,
}

/// A part of the bar, for the one under the pointer or held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Up,
    Down,
    Thumb,
    Track,
}

/// The thumb's length and its top (from the band's top) for `pos` of `max`: Win32's sizing, the
/// arrows' span times one page of whole rows over all rows, never shorter than a grip.
fn thumb(len: f32, total: f32, page: f32, pos: f32) -> (f32, f32) {
    let span = (len - 2.0 * THICK).max(0.0);
    let length = (span * page / total.max(1.0))
        .floor()
        .clamp(8.0_f32.min(span), span);
    let max = (total - page).max(0.0);
    let start = THICK + ((span - length) * pos / max.max(1.0)).round();
    (length, start)
}

/// What the pointer did to the bar this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    /// The position moved.
    pub changed: bool,
    /// The bar was pressed (the list takes the keys, as a Windows list does).
    pub pressed: bool,
}

/// A vertical scroll bar over `track` (its whole 17 px band, arrows included), in rows: `total`
/// rows, `page` of them fully in view, `pos` the first one shown (a fraction while the thumb is
/// dragged). Painted in the theme's colours: the band, the arrows, the thumb, and the part under
/// the pointer or held down in its own shade.
pub fn bar(ui: &mut Ui, id: egui::Id, track: Rect, total: f32, page: f32, pos: &mut f32) -> Bar {
    run(ui, id, Axis::Down, track, total, page, 1.0, pos)
}

/// A horizontal scroll bar over `track`, its height [`THICK`], in points: `total` wide, `page` in
/// view from `pos`; an arrow moves it by `step`. In every other way as [`bar`].
pub fn across(
    ui: &mut Ui,
    id: egui::Id,
    track: Rect,
    total: f32,
    page: f32,
    step: f32,
    pos: &mut f32,
) -> Bar {
    run(ui, id, Axis::Across, track, total, page, step, pos)
}

#[expect(clippy::too_many_arguments, reason = "one bar, two ways to lie")]
fn run(
    ui: &mut Ui,
    id: egui::Id,
    axis: Axis,
    track: Rect,
    total: f32,
    page: f32,
    step: f32,
    pos: &mut f32,
) -> Bar {
    let len = match axis {
        Axis::Down => track.height(),
        Axis::Across => track.width(),
    };
    let max = (total - page).max(0.0);
    // For the pointer alone: the keys scroll the list itself, so Tab doesn't stop here.
    let resp = ui.interact(track, id, Sense::CLICK | Sense::DRAG);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::ScrollBar, true, "Scroll bar")
    });
    let along = |q: Pos2| match axis {
        Axis::Down => q.y - track.top(),
        Axis::Across => q.x - track.left(),
    };
    // The band's part from `from`, `length` long.
    let piece = |from: f32, length: f32| match axis {
        Axis::Down => Rect::from_min_size(track.min + vec2(0.0, from), vec2(THICK, length)),
        Axis::Across => Rect::from_min_size(track.min + vec2(from, 0.0), vec2(length, THICK)),
    };
    let part_at = |u: f32, pos: f32| {
        let (length, start) = thumb(len, total, page, pos);
        if u < THICK {
            Part::Up
        } else if u >= len - THICK {
            Part::Down
        } else if u >= start && u < start + length {
            Part::Thumb
        } else {
            Part::Track
        }
    };
    let before = *pos;
    let grab_id = id.with("grab");
    let pressed = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.any_pressed());
    // The thumb is grabbed where the button went down (egui calls it a drag only once the
    // pointer has moved on: taken then, the thumb would jump).
    if pressed && let Some(q) = ui.input(|i| i.pointer.press_origin()) {
        let u = along(q);
        let (_, start) = thumb(len, total, page, *pos);
        if part_at(u, *pos) == Part::Thumb {
            ui.ctx().data_mut(|d| d.insert_temp(grab_id, u - start));
        }
    }
    let grab = ui.ctx().data(|d| d.get_temp::<f32>(grab_id));
    if resp.is_pointer_button_down_on()
        && let Some(grab) = grab
        && let Some(q) = resp.interact_pointer_pos()
    {
        let (length, _) = thumb(len, total, page, *pos);
        let span = len - 2.0 * THICK;
        if span > length {
            *pos = (along(q) - grab - THICK) / (span - length) * max;
        }
    }
    if !resp.is_pointer_button_down_on() {
        ui.ctx().data_mut(|d| d.remove::<f32>(grab_id));
    }
    // An arrow or the track: on the press, then again while held (not while the thumb is
    // grabbed). The track pages toward the pointer and stops under it.
    if grab.is_none()
        && auto_repeat(ui, &resp)
        && let Some(q) = resp.interact_pointer_pos()
    {
        let u = along(q);
        let (_, start) = thumb(len, total, page, *pos);
        *pos += match part_at(u, *pos) {
            Part::Up => -step,
            Part::Down => step,
            Part::Track if u < start => -page,
            Part::Track => page,
            Part::Thumb => 0.0,
        };
    }
    *pos = pos.clamp(0.0, max);

    // ---- paint -------------------------------------------------------------------------------
    let t = theme::get();
    let held = (resp.is_pointer_button_down_on() || resp.dragged())
        .then(|| {
            if grab.is_some() {
                Some(Part::Thumb)
            } else {
                resp.interact_pointer_pos().map(|q| part_at(along(q), *pos))
            }
        })
        .flatten();
    let hot = held
        .is_none()
        .then(|| resp.hover_pos().map(|q| part_at(along(q), *pos)))
        .flatten();
    let fill = |r: Rect, c| crate::widgets::fill_px(ui, r, c);
    fill(track, t.track);
    for (part, from, tip) in [(Part::Up, 0.0, 5.0), (Part::Down, len - THICK, len - 7.0)] {
        let boxed = piece(from, THICK);
        let ink = if held == Some(part) {
            fill(boxed, t.arrow_press_bg);
            t.arrow_press
        } else if hot == Some(part) {
            fill(boxed, t.arrow_hot_bg);
            t.arrow
        } else {
            t.arrow
        };
        chevron(ui, axis, piece(tip, 1.0).min, part == Part::Up, ink);
    }
    let (length, start) = thumb(len, total, page, *pos);
    let ink = if held == Some(Part::Thumb) {
        t.thumb_press
    } else if hot == Some(Part::Thumb) {
        t.thumb_hot
    } else {
        t.thumb
    };
    fill(piece(start, length), ink);
    Bar {
        changed: *pos != before,
        pressed,
    }
}

/// A scroll bar arrow's pixel runs (dx, dy, length) from its point, pointing up.
const ARROW_RUNS: &[(f32, f32, f32)] = &[
    (0.0, 0.0, 1.0),
    (-1.0, 1.0, 3.0),
    (-2.0, 2.0, 5.0),
    (-3.0, 3.0, 3.0),
    (1.0, 3.0, 3.0),
    (-3.0, 4.0, 2.0),
    (2.0, 4.0, 2.0),
    (-3.0, 5.0, 1.0),
    (3.0, 5.0, 1.0),
];

/// A scroll bar arrow whose point's row (column) starts at `at`, across the bar's middle; `back`:
/// it points up (left), else down (right).
fn chevron(ui: &Ui, axis: Axis, at: Pos2, back: bool, ink: egui::Color32) {
    for &(across, along, len) in ARROW_RUNS {
        let along = if back { along } else { -along };
        let (min, size) = match axis {
            Axis::Down => (vec2(8.0 + across, along), vec2(len, 1.0)),
            Axis::Across => (vec2(along, 8.0 + across), vec2(1.0, len)),
        };
        crate::widgets::fill_px(ui, Rect::from_min_size(at + min, size), ink);
    }
}

/// A held arrow or track that repeats, as Windows' scroll-bar arrows do: true when it is
/// pressed, then after 0.4 s every 50 ms while it stays held (redraws are asked for to keep
/// time). Adapted from Mister Download Manager's `winui::auto_repeat`.
fn auto_repeat(ui: &Ui, resp: &Response) -> bool {
    let key = resp.id.with("repeat-at");
    if !resp.is_pointer_button_down_on() {
        ui.data_mut(|d| d.remove::<f64>(key));
        return false;
    }
    // Paused while the pointer is off it (Windows' arrows wait for it to come back).
    if !resp.contains_pointer() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(50));
        return false;
    }
    let now = ui.input(|i| i.time);
    let due = ui.data(|d| d.get_temp::<f64>(key));
    let (fire, next) = match due {
        None => (true, now + 0.4),
        Some(t) if now >= t => (true, t + 0.05),
        Some(t) => (false, t),
    };
    ui.data_mut(|d| d.insert_temp(key, next));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64((next - now).max(0.01)));
    fire
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Custom Clean's tree: 519 px of band, 28 whole rows in view.
    #[test]
    fn the_thumb_is_sized_and_placed_as_win32_does() {
        // 100 rows: the arrows' 485 px span times 28 / 100.
        assert_eq!(thumb(519.0, 100.0, 28.0, 0.0), (135.0, 17.0));
        // At the end, the thumb touches the lower arrow.
        let (length, start) = thumb(519.0, 100.0, 28.0, 72.0);
        assert_eq!(start + length, 519.0 - 17.0);
        // Fewer rows than a page: the thumb fills the span.
        assert_eq!(thumb(519.0, 10.0, 28.0, 0.0), (485.0, 17.0));
        // Very many: never shorter than 8 px.
        assert_eq!(thumb(519.0, 100_000.0, 28.0, 0.0).0, 8.0);
    }
}
