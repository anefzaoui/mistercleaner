//! Every measured size, position and colour of the main window, in one place, in physical
//! pixels at 100 % scale (1 point = 1 pixel at 96 DPI), from the client area's top-left. Values
//! come from our measured spec (docs/spec/); text positions are the text cell's top-left (the
//! pen), worked out from measured ink with `mistercleaner --measure`. A change here is checked
//! side by side (verify skill §3).

use egui::Color32;

/// The window's client area (inside the system frame). The reference is 1008 x 669 with five
/// sidebar items; Mister Cleaner's three extra sections (Defrag, Recover, System Info) add their
/// three items' height, so every item keeps its measured size.
pub const CLIENT_W: f32 = 1008.0;
pub const CLIENT_H: f32 = 669.0 + 3.0 * SIDEBAR_PITCH;

// Header band across the top.
pub const HEADER_H: f32 = 60.0;
pub const HEADER_BG: Color32 = Color32::from_rgb(0x4D, 0x4D, 0x4D);
pub const HEADER_TITLE: Color32 = Color32::WHITE;
pub const HEADER_SUB: Color32 = Color32::from_rgb(0xB6, 0xB6, 0xB6);
/// Our logo's square: x, y, side (the reference's logo ink spans x 28-76, y 7-52).
pub const LOGO: (f32, f32, f32) = (29.0, 7.0, 46.0);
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
pub const LINK_RIGHT_MARGIN: f32 = 25.0;

// Left sidebar.
pub const SIDEBAR_W: f32 = 106.0;
pub const SIDEBAR_BG: Color32 = Color32::from_rgb(0x67, 0x67, 0x67);
pub const SIDEBAR_SEL: Color32 = Color32::from_rgb(0x34, 0x74, 0xD0);
pub const SIDEBAR_HOVER: Color32 = Color32::from_rgb(0x74, 0x74, 0x74);
pub const SIDEBAR_SEP: Color32 = Color32::from_rgb(0x72, 0x72, 0x72);
pub const SIDEBAR_LABEL: Color32 = Color32::WHITE;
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

// Content area.
pub const CONTENT_BG: Color32 = Color32::WHITE;
pub const TEXT: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
pub const BORDER: Color32 = Color32::from_rgb(0xD5, 0xD5, 0xD5);
pub const ACCENT: Color32 = Color32::from_rgb(0x34, 0x74, 0xD0);
pub const BUTTON_BG: Color32 = Color32::from_rgb(0xE1, 0xE1, 0xE1);
pub const BUTTON_BORDER: Color32 = Color32::from_rgb(0xAD, 0xAD, 0xAD);
pub const SUBNAV_BG: Color32 = Color32::from_rgb(0xF2, 0xF2, 0xF2);
pub const SUBNAV_SEL: Color32 = Color32::from_rgb(0xD9, 0xE6, 0xF7);

// Fonts (sizes in pixels), for egui-drawn text not yet moved to GDI (text.rs).
pub const FONT_UI: f32 = 12.0;
pub const FONT_HEADING: f32 = 16.0;
