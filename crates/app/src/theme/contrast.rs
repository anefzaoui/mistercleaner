//! The window's colours while one of Windows' contrast themes ("high contrast") is on: the person
//! chose eight colours, and Mister Cleaner uses those in place of its own tables, whatever theme
//! is picked in Options. Every pair drawn together is a pair Windows keeps readable (text on the
//! window, highlighted text on the highlight, a link or disabled text on the window); a few faint
//! fills are mixes that keep the text on them as readable as [`READABLE`] asks, or nearly as
//! readable as it was in a theme weaker than that.

use std::sync::Mutex;

use egui::Color32;

use super::{Icons, Theme, contrast};

/// The contrast a mixed fill leaves the text on it, at least.
const READABLE: f32 = 7.0;

/// A contrast theme's colours, as Windows gives them (win32/contrast.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    pub window: Color32,
    pub text: Color32,
    pub highlight: Color32,
    pub highlight_text: Color32,
    /// Disabled text.
    pub off: Color32,
    pub link: Color32,
}

/// The whole table made of `c`.
pub fn theme(c: Colours) -> Theme {
    // As much of the highlight in the window's colour as leaves the text and the links readable: at
    // most a third. A person's own theme may be weaker than that to begin with: there the text
    // keeps four fifths of the contrast it has. Never none: what is selected has to show.
    let mix = |n: u8| c.window.lerp_to_gamma(c.highlight, f32::from(n) / 18.0);
    let keeps = |ink, on, least: f32| contrast(ink, on) >= least.min(0.8 * contrast(ink, c.window));
    let faint = (1..=6)
        .rev()
        .map(mix)
        .find(|m| keeps(c.text, *m, READABLE) && keeps(c.link, *m, 4.5))
        .unwrap_or_else(|| mix(1));
    let [r, g, b, _] = c.highlight.to_array();
    Theme {
        dark: contrast(Color32::WHITE, c.window) > contrast(Color32::BLACK, c.window),
        contrast: true,
        header_bg: c.window,
        header_title: c.text,
        header_sub: c.text,
        link: c.link,
        link_hover: c.text,
        link_press: c.highlight_text,
        link_press_bg: c.highlight,
        link_busy: c.off,
        bar_note: c.text,
        close: c.highlight,
        close_hover: c.highlight,
        close_text: c.highlight_text,
        grip_light: c.text,
        grip_dark: c.window,
        sidebar_bg: c.window,
        sidebar_sel: c.highlight,
        sidebar_hover: faint,
        sidebar_sep: c.text,
        sidebar_label: c.text,
        sidebar_sel_label: c.highlight_text,
        content_bg: c.window,
        text: c.text,
        // Hints are read too: only what is switched off is drawn in the colour for that.
        text_dim: c.text,
        border: c.text,
        accent: c.highlight,
        accent_hover: c.highlight,
        button_bg: c.window,
        button_border: c.text,
        button_hover_bg: faint,
        button_hover_border: c.highlight,
        button_off_bg: c.window,
        button_off_text: c.off,
        left_bg: c.window,
        tab_off: c.window,
        tab_line: c.highlight,
        tab_text: c.text,
        group_text: c.link,
        item_on: c.text,
        item_off: c.text,
        box_border: c.text,
        box_fill: c.window,
        tick: c.text,
        select: c.highlight,
        select_text: c.highlight_text,
        track: c.window,
        thumb: c.text,
        arrow: c.text,
        thumb_hot: c.highlight,
        thumb_press: c.highlight,
        arrow_hot_bg: faint,
        arrow_press_bg: c.highlight,
        arrow_press: c.highlight_text,
        select_off: c.highlight,
        select_off_text: c.highlight_text,
        row_hover: faint,
        row_hover_border: c.highlight,
        marquee: Color32::from_rgba_unmultiplied(r, g, b, 0x40),
        marquee_border: c.highlight,
        subnav_sel: faint,
        subnav_hover: faint,
        subnav_text: c.text,
        panel_border: c.text,
        panel_text: c.text,
        panel_dim: c.text,
        page_bg: c.window,
        row_tint: c.window,
        header_box_border: c.text,
        header_box_bottom: c.text,
        header_hot: faint,
        header_press: faint,
        header_sorted: c.window,
        sort_arrow: c.text,
        action: c.highlight,
        action_hover: c.highlight,
        action_text: c.highlight_text,
        action_off_bg: c.window,
        action_off_text: c.off,
        progress: c.highlight,
        progress_track: c.window,
        health_ring: c.highlight,
        tint: faint,
        text_select: faint,
        table_rule: c.off,
        veil: Color32::from_black_alpha(150),
        shadow: Color32::TRANSPARENT,
        icons: Icons {
            sidebar: c.text,
            hero: c.text,
            bulb: c.text,
        },
    }
}

/// The table made of `c`, kept for the rest of the run: a new one only when the colours differ
/// from the last ones (a person changes them a few times at most).
pub fn table(c: Colours) -> &'static Theme {
    static LAST: Mutex<Option<(Colours, &'static Theme)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((of, t)) if of == c => t,
        _ => {
            let t: &'static Theme = Box::leak(Box::new(theme(c)));
            *last = Some((c, t));
            t
        }
    }
}

/// The colours of the four contrast themes Windows 11 comes with, and of the two classic ones,
/// black and white, of Windows 7 to 10; for tests and shots (`MCL_CONTRAST=<name>`).
#[cfg(any(test, debug_assertions, feature = "dev"))]
pub const KNOWN: [(&str, Colours); 6] = {
    use super::rgb;
    const fn of(v: [u32; 6]) -> Colours {
        Colours {
            window: rgb(v[0]),
            text: rgb(v[1]),
            highlight: rgb(v[2]),
            highlight_text: rgb(v[3]),
            off: rgb(v[4]),
            link: rgb(v[5]),
        }
    }
    [
        (
            "black",
            of([0x000000, 0xFFFFFF, 0x1AEBFF, 0x000000, 0x3FF23F, 0xFFFF00]),
        ),
        (
            "white",
            of([0xFFFFFF, 0x000000, 0x37006E, 0xFFFFFF, 0x600000, 0x00009F]),
        ),
        (
            "aquatic",
            of([0x202020, 0xFFFFFF, 0x8EE3F0, 0x263B50, 0xA6A6A6, 0x75E9FC]),
        ),
        (
            "desert",
            of([0xFFFAEF, 0x3D3D3D, 0x903909, 0xFFF5E3, 0x676767, 0x1C5E75]),
        ),
        (
            "dusk",
            of([0x2D3236, 0xFFFFFF, 0xA1BFDE, 0x212D3B, 0xA6A6A6, 0x70EBDE]),
        ),
        (
            "night",
            of([0x000000, 0xFFFFFF, 0xD6B4FD, 0x2B2B2B, 0xA6A6A6, 0x8080FF]),
        ),
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dark_window_is_told_from_a_light_one() {
        for (name, c) in KNOWN {
            let light = matches!(name, "white" | "desert");
            assert_eq!(theme(c).dark, !light, "{name}");
        }
    }

    /// The same colours give the same table: a frame doesn't make a new one.
    #[test]
    fn the_table_is_kept_until_the_colours_change() {
        let (a, b) = (KNOWN[0].1, KNOWN[1].1);
        let first = table(a);
        assert!(std::ptr::eq(first, table(a)));
        assert_eq!(table(b).content_bg, b.window);
    }

    /// A person's own theme with little contrast: what is selected still shows, and its text loses
    /// a fifth of its contrast at most.
    #[test]
    fn a_weak_theme_still_shows_what_is_selected() {
        let grey = Color32::from_rgb(0x80, 0x80, 0x80);
        let c = Colours {
            window: grey,
            text: Color32::BLACK,
            link: Color32::BLACK,
            ..KNOWN[1].1
        };
        assert!(contrast(c.text, c.window) < READABLE);
        let t = theme(c);
        assert_ne!(t.text_select, t.content_bg);
        assert!(contrast(t.text, t.text_select) >= 0.8 * contrast(t.text, t.content_bg));
    }

    /// What is selected, hovered or switched off looks unlike what isn't.
    #[test]
    fn states_can_be_told_apart() {
        for (name, c) in KNOWN {
            let t = theme(c);
            assert_ne!(t.select, t.content_bg, "{name}: a selected row");
            assert_ne!(t.sidebar_sel, t.sidebar_bg, "{name}: the open section");
            assert_ne!(t.row_hover_border, t.content_bg, "{name}: a hovered row");
            assert_ne!(t.action_off_text, t.text, "{name}: a button that is off");
            assert_ne!(t.row_hover, t.content_bg, "{name}: a hovered row's fill");
            let (on, off) = ((t.text, t.button_bg), (t.button_off_text, t.button_off_bg));
            assert_ne!(off, on, "{name}: a plain button that is off");
        }
    }
}
