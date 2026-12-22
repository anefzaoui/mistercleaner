//! Every measured size and position of the main window, in one place, in physical
//! pixels at 100 % scale (1 point = 1 pixel at 96 DPI), from the client area's top-left. Values
//! come from our measured spec (docs/spec/); text positions are the text cell's top-left (the
//! pen), worked out from measured ink with `mistercleaner --measure`. A change here is checked
//! side by side (verify skill §3). Colours are in theme.rs, one table per theme.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// The window's client area (inside the system frame). The reference is 1008 x 669 with five
/// sidebar items; Mister Cleaner's extra section (System Info) adds its item's height, so every
/// item keeps its measured size.
pub const CLIENT_W: f32 = 1008.0;
pub const CLIENT_H: f32 = 669.0 + SIDEBAR_PITCH;

// Header band across the top.
pub const HEADER_H: f32 = 60.0;
/// The logo's square (header-50.png drawn 1:1): x, y, side. The reference's logo spans x 28-76,
/// y 7-52.
pub const LOGO: (f32, f32, f32) = (27.0, 5.0, 50.0);
/// Product name, Tahoma Bold 18 px (cap top at y 14).
pub const TITLE_POS: (f32, f32) = (101.0, 9.0);
/// Version line, Tahoma 11 px.
pub const VERSION_POS: (f32, f32) = (100.0, 35.0);
/// The two right-aligned system lines: their tops, and the pen's end from the right edge.
pub const SYS_TOP: (f32, f32) = (17.0, 30.0);
pub const SYS_RIGHT_MARGIN: f32 = 21.0;

// Bottom bar under the content (not under the sidebar).
pub const BOTTOM_H: f32 = 42.0;
pub const LINK_TOP: f32 = 13.0;
/// The link's text cell, Tahoma 11 px.
pub const LINK_H: f32 = 14.0;
pub const LINK_RIGHT_MARGIN: f32 = 25.0;

// Left sidebar.
pub const SIDEBAR_W: f32 = 106.0;
/// Items repeat every 82 px: 81 px and a 1 px separator.
pub const SIDEBAR_PITCH: f32 = 82.0;
/// Labels and icons are centred on this x (DT_CENTER over x 1-105, rounded down).
pub const SIDEBAR_CX: f32 = 53.5;

/// Item `i`'s top row. Items repeat every 82 px from the header down; an item's top row is its
/// separator (x 1-105), and one more separator closes the list under the last item. A selected
/// item fills its 82 rows and the next item's separator row.
pub fn sidebar_item(i: usize) -> f32 {
    HEADER_H + SIDEBAR_PITCH * i as f32
}

/// Item `i`'s icon centre and label top, from its top row, unselected. The first two items' are
/// measured apart; every later one (Registry, Tools, Options in the reference) shares one set.
pub fn sidebar_glyphs(i: usize) -> (f32, f32) {
    match i {
        0 => (27.5, 50.0),
        1 => (31.0, 53.0),
        _ => (33.0, 55.0),
    }
}

/// Icons are centred on this x.
pub const SIDEBAR_ICON_CX: f32 = 53.0;

/// The selected item draws its icon and label 1 px right and 1 px down (pressed).
pub const SIDEBAR_SEL_SHIFT: f32 = 1.0;

// Fonts (sizes in pixels), for egui-drawn text not yet moved to GDI (text.rs).
pub const FONT_UI: f32 = 12.0;
pub const FONT_HEADING: f32 = 16.0;

// The reference screen's window, whose measured positions the pages use.

/// The reference screen's client area: 1008 x 669. The pages' positions were measured on it.
pub const REF_CLIENT_W: f32 = 1008.0;
pub const REF_CLIENT_H: f32 = 669.0;

/// Its content area's size: right of the sidebar, between the header and the bottom bar
/// (902 x 567).
pub const REF_CONTENT_W: f32 = REF_CLIENT_W - SIDEBAR_W;
pub const REF_CONTENT_H: f32 = REF_CLIENT_H - HEADER_H - BOTTOM_H;

/// Where a page's measured positions go in the content area as it is now, as the reference app
/// lays out a resized window: what was measured from the top or the left stays where it was;
/// what sits at the bottom or the right keeps its distance from the content area's bottom or
/// right edge. A list between the two stretches. At the reference size nothing moves.
///
/// Positions are the reference screen's client pixels (the content area starts at x 106, y 60).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Where the reference screen's client origin falls.
    origin: Pos2,
    /// How much larger the content area is than the reference's (never less than nothing).
    grow: Vec2,
}

impl Place {
    /// The place of the measured positions in content area `r`.
    pub fn new(r: Rect) -> Place {
        Place {
            origin: r.min - vec2(SIDEBAR_W, HEADER_H),
            grow: vec2(
                (r.width() - REF_CONTENT_W).max(0.0),
                (r.height() - REF_CONTENT_H).max(0.0),
            ),
        }
    }

    /// The reference screen's client origin, for code that adds its measured positions to it.
    pub fn origin(self) -> Pos2 {
        self.origin
    }

    /// `x` measured from the left: it stays.
    pub fn x(self, x: f32) -> f32 {
        self.origin.x + x
    }

    /// `y` measured from the top: it stays.
    pub fn y(self, y: f32) -> f32 {
        self.origin.y + y
    }

    /// A point measured from the top-left: it stays.
    pub fn at(self, x: f32, y: f32) -> Pos2 {
        pos2(self.x(x), self.y(y))
    }

    /// `x` kept at its measured distance from the content area's right edge.
    pub fn right(self, x: f32) -> f32 {
        self.x(x) + self.grow.x
    }

    /// `y` kept at its measured distance from the content area's bottom edge.
    pub fn bottom(self, y: f32) -> f32 {
        self.y(y) + self.grow.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The content area of a window whose client area is `w` x `h`, its origin at `o`.
    fn content(o: Pos2, w: f32, h: f32) -> Rect {
        Rect::from_min_max(o + vec2(SIDEBAR_W, HEADER_H), o + vec2(w, h - BOTTOM_H))
    }

    #[test]
    fn at_the_reference_size_nothing_moves() {
        let p = Place::new(content(Pos2::ZERO, REF_CLIENT_W, REF_CLIENT_H));
        assert_eq!(p.at(330.0, 103.0), pos2(330.0, 103.0));
        assert_eq!(p.right(998.0), 998.0, "a right edge");
        assert_eq!(p.bottom(572.0), 572.0, "a bottom edge");
    }

    #[test]
    fn a_larger_window_keeps_the_distance_from_the_bottom_and_the_right() {
        for (w, h) in [(CLIENT_W, CLIENT_H), (1400.0, 900.0), (1920.0, 1040.0)] {
            let r = content(Pos2::ZERO, w, h);
            let p = Place::new(r);
            // From the top and the left: where it was measured.
            assert_eq!(p.at(330.0, 103.0), pos2(330.0, 103.0), "{w}x{h}");
            // From the bottom and the right: as far from the edge as on the reference.
            let ref_bottom = REF_CLIENT_H - BOTTOM_H;
            assert_eq!(r.max.y - p.bottom(572.0), ref_bottom - 572.0, "{w}x{h}");
            assert_eq!(r.max.x - p.right(998.0), REF_CLIENT_W - 998.0, "{w}x{h}");
        }
    }

    #[test]
    fn positions_follow_the_content_areas_origin() {
        let o = pos2(-1900.0, -1060.0);
        let p = Place::new(content(o, 1400.0, 900.0));
        assert_eq!(p.origin(), o);
        assert_eq!(p.at(330.0, 103.0), o + vec2(330.0, 103.0));
        assert_eq!(p.bottom(572.0), o.y + 572.0 + (900.0 - REF_CLIENT_H));
    }

    #[test]
    fn a_smaller_window_never_pulls_edges_over_what_is_above_them() {
        let p = Place::new(content(Pos2::ZERO, 900.0, 600.0));
        assert_eq!(p.right(998.0), 998.0);
        assert_eq!(p.bottom(572.0), 572.0);
    }
}
